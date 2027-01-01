// SPDX-License-Identifier: GPL-2.0-only
//! Capture audio en continu (cpal) : flux d'entrée, mélange mono et
//! horodatage des blocs.
//!
//! Port de `start_portaudio()` et `paudio_callback()`
//! (`legacy/src/audio.c`) : comme tg, on ouvre l'entrée en 1 ou 2 canaux et
//! on somme les deux premiers ([`tg_core::stream::mix_to_mono`]). En plus,
//! chaque bloc est horodaté dans la base monotone commune
//! ([`tg_core::clock::mono_now_s`]) et contrôlé par un
//! [`GapDetector`]. Le callback ajoute ses données sous un `Mutex` que le
//! thread appelant vide avec [`Capture::drain`].
//!
//! ```no_run
//! use tg_audio::{Capture, CaptureConfig};
//! # fn main() -> Result<(), tg_audio::AudioError> {
//! let cap = Capture::start(&CaptureConfig::default())?;
//! std::thread::sleep(std::time::Duration::from_millis(500));
//! let data = cap.drain();
//! println!("{} échantillons à {} Hz", data.samples.len(), cap.sample_rate());
//! # Ok(())
//! # }
//! ```

use crate::devices::find_input_device;
use crate::timing::{BlockStamp, GapDetector, IntegrityEvent};
use crate::AudioError;
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, StreamInstant};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tg_core::clock::mono_now_s;
use tg_core::stream::mix_to_mono;

/// Fréquence préférée, en Hz (`PA_SAMPLE_RATE` de tg).
pub const PREFERRED_SAMPLE_RATE: u32 = 44100;

/// Taille de tampon demandée à cpal pour une fréquence en Hz. Par défaut,
/// WASAPI ne garde que quelques dizaines de ms : un ordinateur occupé perd du
/// son. Une seconde absorbe ces blocages sans changer la latence (les blocs
/// arrivent toujours toutes les 10 ms). Ailleurs, la taille fixe allongerait
/// les blocs eux-mêmes : on garde le défaut.
fn buffer_size(sample_rate: u32) -> cpal::BufferSize {
    if cfg!(windows) {
        cpal::BufferSize::Fixed(sample_rate)
    } else {
        cpal::BufferSize::Default
    }
}

/// Paramètres de démarrage de la capture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaptureConfig {
    /// Nom exact du périphérique ; `None` = entrée par défaut.
    pub device: Option<String>,
    /// Fréquence en Hz ; `None` = 44 100 Hz si possible, sinon la fréquence
    /// par défaut du périphérique.
    pub sample_rate: Option<u32>,
}

/// Données reçues entre deux appels de [`Capture::drain`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaptureData {
    /// Échantillons mono (somme des 2 premiers canaux, comme tg).
    pub samples: Vec<f32>,
    /// Un repère par bloc reçu.
    pub stamps: Vec<BlockStamp>,
    /// Incidents (trous, erreurs du flux).
    pub events: Vec<IntegrityEvent>,
}

/// État partagé entre le callback audio et le thread appelant.
#[derive(Debug, Default)]
struct Shared {
    data: CaptureData,
    frames_total: u64,
}

/// Verrouille en récupérant un `Mutex` empoisonné : les données restent
/// cohérentes (simples ajouts), il est inutile de perdre la capture.
fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Convertit des échantillons entiers (i16, u16…) en f32 dans `out`
/// (pleine échelle ±1), en réutilisant sa capacité.
fn convert_into<T: Copy>(input: &[T], out: &mut Vec<f32>)
where
    f32: FromSample<T>,
{
    out.clear();
    out.extend(input.iter().map(|&x| f32::from_sample_(x)));
}

/// Logique du callback, indépendante de cpal (équivalent de
/// `paudio_callback()`).
#[derive(Debug)]
struct BlockAssembler {
    channels: usize,
    detector: GapDetector,
    scratch: Vec<f32>,
}

impl BlockAssembler {
    fn new(channels: u16, sample_rate: u32) -> Self {
        BlockAssembler {
            channels: usize::from(channels),
            detector: GapDetector::new(sample_rate),
            scratch: Vec::new(),
        }
    }

    /// Mélange un bloc entrelacé, l'horodate et l'ajoute à `shared`.
    fn push(
        &mut self,
        interleaved: &[f32],
        mono_s: f64,
        capture_s: Option<f64>,
        shared: &Mutex<Shared>,
    ) {
        let mono = mix_to_mono(interleaved, self.channels);
        let event = self.detector.push(mono.len(), mono_s, capture_s);
        let mut g = lock(shared);
        g.data.samples.extend_from_slice(&mono);
        g.frames_total += mono.len() as u64;
        let frames_total = g.frames_total;
        g.data.stamps.push(BlockStamp {
            frames_total,
            mono_s,
        });
        g.data.events.extend(event);
    }

    /// Variante pour les formats entiers : conversion dans un tampon réutilisé.
    fn push_converted<T: Copy>(
        &mut self,
        input: &[T],
        mono_s: f64,
        capture_s: Option<f64>,
        shared: &Mutex<Shared>,
    ) where
        f32: FromSample<T>,
    {
        let mut buf = std::mem::take(&mut self.scratch);
        convert_into(input, &mut buf);
        self.push(&buf, mono_s, capture_s, shared);
        self.scratch = buf;
    }
}

/// Plage de configurations proposée par un périphérique.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    channels: u16,
    min_rate: u32,
    max_rate: u32,
    format: SampleFormat,
}

/// Choisit fréquence (Hz), canaux et format : fréquence demandée, sinon
/// 44 100 Hz si possible, sinon `default_rate` ; format f32, puis i16, puis
/// u16 ; 2 canaux, puis 1, puis davantage (tg plafonne à 2).
fn choose_config(
    cands: &[Candidate],
    requested: Option<u32>,
    default_rate: Option<u32>,
) -> Result<(Candidate, u32), AudioError> {
    let format_rank = |f: SampleFormat| match f {
        SampleFormat::F32 => Some(0),
        SampleFormat::I16 => Some(1),
        SampleFormat::U16 => Some(2),
        _ => None,
    };
    let usable = || {
        cands
            .iter()
            .filter(|c| c.channels > 0 && format_rank(c.format).is_some())
    };
    let supports = |r: u32| usable().any(|c| (c.min_rate..=c.max_rate).contains(&r));
    let rate = match requested {
        Some(r) => r,
        None if supports(PREFERRED_SAMPLE_RATE) => PREFERRED_SAMPLE_RATE,
        None => default_rate
            .ok_or_else(|| AudioError::UnsupportedConfig("aucune fréquence par défaut".into()))?,
    };
    let channel_rank = |c: u16| match c {
        2 => 0,
        1 => 1,
        _ => 2,
    };
    usable()
        .filter(|c| (c.min_rate..=c.max_rate).contains(&rate))
        .min_by_key(|c| (format_rank(c.format), channel_rank(c.channels)))
        .map(|c| (*c, rate))
        .ok_or_else(|| {
            AudioError::UnsupportedConfig(format!(
                "{rate} Hz en f32, i16 ou u16 indisponible sur ce périphérique"
            ))
        })
}

/// Écart `t − origin` en s (négatif si `t` précède `origin`).
fn stream_secs(t: &StreamInstant, origin: &StreamInstant) -> f64 {
    signed_secs(t.duration_since(origin), origin.duration_since(t))
}

/// Écart signé à partir des deux durées possibles (une seule est définie).
fn signed_secs(forward: Option<std::time::Duration>, backward: Option<std::time::Duration>) -> f64 {
    match forward {
        Some(d) => d.as_secs_f64(),
        None => backward.map_or(0.0, |d| -d.as_secs_f64()),
    }
}

/// Flux de capture démarré ; il s'arrête quand la valeur est détruite.
pub struct Capture {
    _stream: cpal::Stream,
    shared: Arc<Mutex<Shared>>,
    device_name: String,
    sample_rate: u32,
    channels: u16,
}

impl Capture {
    /// Ouvre et démarre le flux d'entrée décrit par `cfg`.
    ///
    /// # Erreurs
    /// [`AudioError::NoDevice`] sans entrée par défaut,
    /// [`AudioError::DeviceNotFound`] si le nom ne correspond à aucune entrée,
    /// [`AudioError::UnsupportedConfig`] si la fréquence ou le format ne sont
    /// pas disponibles, [`AudioError::Backend`] si cpal refuse d'ouvrir ou de
    /// démarrer le flux.
    pub fn start(cfg: &CaptureConfig) -> Result<Capture, AudioError> {
        let device = find_input_device(cfg.device.as_deref())?;
        let device_name = device
            .name()
            .map_err(|e| AudioError::Backend(e.to_string()))?;
        let cands: Vec<Candidate> = device
            .supported_input_configs()
            .map_err(|e| AudioError::Backend(e.to_string()))?
            .map(|c| Candidate {
                channels: c.channels(),
                min_rate: c.min_sample_rate().0,
                max_rate: c.max_sample_rate().0,
                format: c.sample_format(),
            })
            .collect();
        let default_rate = device
            .default_input_config()
            .ok()
            .map(|c| c.sample_rate().0);
        let (cand, sample_rate) = choose_config(&cands, cfg.sample_rate, default_rate)?;
        let config = cpal::StreamConfig {
            channels: cand.channels,
            sample_rate: cpal::SampleRate(sample_rate),
            buffer_size: buffer_size(sample_rate),
        };

        let shared = Arc::new(Mutex::new(Shared::default()));
        let on_error = {
            let shared = Arc::clone(&shared);
            move |e: cpal::StreamError| {
                lock(&shared)
                    .data
                    .events
                    .push(IntegrityEvent::StreamError(e.to_string()));
            }
        };
        let stream = match cand.format {
            SampleFormat::F32 => build(
                &device,
                &config,
                &shared,
                on_error,
                |a, d: &[f32], m, c, s| a.push(d, m, c, s),
            ),
            SampleFormat::I16 => build(
                &device,
                &config,
                &shared,
                on_error,
                |a, d: &[i16], m, c, s| a.push_converted(d, m, c, s),
            ),
            _ => build(
                &device,
                &config,
                &shared,
                on_error,
                |a, d: &[u16], m, c, s| a.push_converted(d, m, c, s),
            ),
        }?;
        stream
            .play()
            .map_err(|e| AudioError::Backend(e.to_string()))?;
        Ok(Capture {
            _stream: stream,
            shared,
            device_name,
            sample_rate,
            channels: cand.channels,
        })
    }

    /// Nom du périphérique ouvert.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// Fréquence d'échantillonnage nominale, en Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Nombre de canaux ouverts (les 2 premiers sont sommés).
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Rend les échantillons MONO (somme des 2 premiers canaux, comme tg),
    /// les repères et les incidents reçus depuis l'appel précédent.
    pub fn drain(&self) -> CaptureData {
        // tampon préparé hors verrou pour ne pas allouer pendant que le
        // callback attend
        let mut fresh = CaptureData {
            samples: Vec::with_capacity(self.sample_rate as usize),
            stamps: Vec::with_capacity(256),
            events: Vec::new(),
        };
        std::mem::swap(&mut lock(&self.shared).data, &mut fresh);
        fresh
    }

    /// Trames reçues depuis le démarrage.
    pub fn frames_total(&self) -> u64 {
        lock(&self.shared).frames_total
    }
}

/// Construit le flux pour un format d'échantillon `T` ; `push` reçoit
/// l'assembleur, le bloc, l'instant monotone et l'instant de capture (s).
fn build<T, P, E>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: &Arc<Mutex<Shared>>,
    on_error: E,
    push: P,
) -> Result<cpal::Stream, AudioError>
where
    T: cpal::SizedSample,
    P: Fn(&mut BlockAssembler, &[T], f64, Option<f64>, &Mutex<Shared>) + Send + 'static,
    E: FnMut(cpal::StreamError) + Send + 'static,
{
    let shared = Arc::clone(shared);
    let mut asm = BlockAssembler::new(config.channels, config.sample_rate.0);
    let mut origin: Option<StreamInstant> = None;
    device
        .build_input_stream(
            config,
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let mono_s = mono_now_s();
                let capture = info.timestamp().capture;
                let origin = *origin.get_or_insert(capture);
                push(
                    &mut asm,
                    data,
                    mono_s,
                    Some(stream_secs(&capture, &origin)),
                    &shared,
                );
            },
            on_error,
            None,
        )
        .map_err(|e| AudioError::Backend(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(channels: u16, min_rate: u32, max_rate: u32, format: SampleFormat) -> Candidate {
        Candidate {
            channels,
            min_rate,
            max_rate,
            format,
        }
    }

    #[test]
    fn conversion_entiers_vers_f32() {
        // préparation
        let mut out = vec![9.0; 10];
        // action / assertion i16
        convert_into(&[i16::MIN, 0, 16384], &mut out);
        assert_eq!(out, vec![-1.0, 0.0, 0.5]);
        // action / assertion u16 (origine à 32768)
        convert_into(&[0u16, 32768, 49152], &mut out);
        assert_eq!(out, vec![-1.0, 0.0, 0.5]);
        // entrée vide
        convert_into::<i16>(&[], &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn assemblage_d_un_bloc_stereo() {
        // préparation
        let shared = Mutex::new(Shared::default());
        let mut a = BlockAssembler::new(2, 48000);
        // action
        a.push(&[0.1, 0.2, 0.3, 0.4], 1.0, Some(0.0), &shared);
        a.push_converted(&[16384i16, 16384, 0, 0, 1], 1.5, Some(0.5), &shared);
        // assertion
        let g = lock(&shared);
        assert_eq!(g.frames_total, 4);
        let attendu = [0.3f32, 0.7, 1.0, 0.0];
        assert!(g
            .data
            .samples
            .iter()
            .zip(attendu)
            .all(|(x, y)| (x - y).abs() < 1e-6));
        assert_eq!(
            g.data.stamps,
            vec![
                BlockStamp {
                    frames_total: 2,
                    mono_s: 1.0
                },
                BlockStamp {
                    frames_total: 4,
                    mono_s: 1.5
                }
            ]
        );
        // 0,5 s pour 2 trames à 48 kHz : trou signalé à la trame 2
        assert!(matches!(
            g.data.events.as_slice(),
            [IntegrityEvent::Gap { at_frames: 2, .. }]
        ));
    }

    #[test]
    fn assemblage_mono_et_bloc_vide() {
        // préparation
        let shared = Mutex::new(Shared::default());
        let mut a = BlockAssembler::new(1, 44100);
        // action
        a.push_converted::<u16>(&[], 0.0, None, &shared);
        a.push(&[0.25, f32::NAN], 0.0, None, &shared);
        // assertion : NaN transmis tel quel (le diagnostic est fait par level)
        let g = lock(&shared);
        assert_eq!(g.frames_total, 2);
        assert_eq!(g.data.samples[0], 0.25);
        assert!(g.data.samples[1].is_nan());
        assert_eq!(g.data.stamps.len(), 2);
        assert!(g.data.events.is_empty());
    }

    #[test]
    fn mutex_empoisonne_recupere() {
        // préparation : un thread panique en tenant le verrou
        let shared = Arc::new(Mutex::new(Shared::default()));
        let s2 = Arc::clone(&shared);
        let _ = std::thread::spawn(move || {
            let _g = s2.lock();
            panic!("panique volontaire");
        })
        .join();
        assert!(shared.is_poisoned());
        // action
        let mut a = BlockAssembler::new(1, 44100);
        a.push(&[0.5], 0.0, None, &shared);
        // assertion
        assert_eq!(lock(&shared).data.samples, vec![0.5]);
    }

    #[test]
    fn choix_44100_et_f32_stereo_par_defaut() {
        // préparation
        let c = [
            cand(1, 8000, 96000, SampleFormat::F32),
            cand(2, 8000, 96000, SampleFormat::I16),
            cand(2, 8000, 96000, SampleFormat::F32),
            cand(4, 8000, 96000, SampleFormat::F32),
        ];
        // action
        let r = choose_config(&c, None, Some(48000));
        // assertion
        assert_eq!(r, Ok((c[2], 44100)));
    }

    #[test]
    fn repli_sur_la_frequence_par_defaut() {
        // préparation : 48 kHz seulement
        let c = [cand(2, 48000, 48000, SampleFormat::I16)];
        // action
        let r = choose_config(&c, None, Some(48000));
        let sans_defaut = choose_config(&c, None, None);
        // assertion
        assert_eq!(r, Ok((c[0], 48000)));
        assert!(matches!(sans_defaut, Err(AudioError::UnsupportedConfig(_))));
    }

    #[test]
    fn frequence_demandee_absente_ou_aberrante() {
        // préparation
        let c = [cand(1, 44100, 48000, SampleFormat::U16)];
        // action / assertion
        assert_eq!(choose_config(&c, Some(48000), None), Ok((c[0], 48000)));
        for r in [0, 96000, u32::MAX] {
            assert!(matches!(
                choose_config(&c, Some(r), Some(44100)),
                Err(AudioError::UnsupportedConfig(_))
            ));
        }
    }

    #[test]
    fn formats_ou_canaux_inutilisables() {
        // préparation
        let c = [
            cand(2, 8000, 96000, SampleFormat::I32),
            cand(0, 8000, 96000, SampleFormat::F32),
        ];
        // action
        let r = choose_config(&c, None, Some(44100));
        // assertion
        assert!(matches!(r, Err(AudioError::UnsupportedConfig(_))));
        assert!(choose_config(&[], None, None).is_err());
    }

    #[test]
    #[ignore = "nécessite une entrée audio ; lancer avec --ignored"]
    fn capture_une_seconde() {
        // préparation
        let cap = match Capture::start(&CaptureConfig::default()) {
            Ok(c) => c,
            Err(AudioError::NoDevice) => {
                eprintln!("aucune entrée audio : test sans objet");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        eprintln!(
            "« {} » : {} Hz, {} canal(aux)",
            cap.device_name(),
            cap.sample_rate(),
            cap.channels()
        );
        // action
        std::thread::sleep(std::time::Duration::from_secs(1));
        let data = cap.drain();
        // assertion
        let mut m = crate::level::LevelMeter::for_channels(cap.channels());
        m.push(&data.samples);
        let stats = m.stats();
        eprintln!(
            "{} échantillons, {} blocs, événements {:?}, niveau {:?} → {:?}",
            data.samples.len(),
            data.stamps.len(),
            data.events,
            stats,
            crate::level::assess(&stats)
        );
        let attendu = f64::from(cap.sample_rate());
        let n = data.samples.len() as f64;
        assert!(n > 0.5 * attendu && n < 1.5 * attendu, "{n}");
        assert!(cap.frames_total() >= data.samples.len() as u64);
        assert!(data
            .stamps
            .windows(2)
            .all(|w| w[0].frames_total <= w[1].frames_total));
        assert!(cap.drain().samples.len() < data.samples.len());

        // action : callback bloqué 300 ms sur le verrou (ordinateur occupé)
        let g = lock(&cap.shared);
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(g);
        std::thread::sleep(std::time::Duration::from_millis(700));
        let data = cap.drain();
        // assertion : le tampon de WASAPI a tout gardé
        let recu_s = data.samples.len() as f64 / attendu;
        eprintln!(
            "après blocage : {recu_s:.3} s, événements {:?}",
            data.events
        );
        if cfg!(windows) {
            assert!(data.events.is_empty() && recu_s > 0.95, "{recu_s}");
        }
    }

    #[test]
    fn ecart_signe_dans_les_deux_sens() {
        // Arrange
        use std::time::Duration;
        let d = Duration::from_millis(2500);
        // Act / Assert
        assert!((signed_secs(Some(d), None) - 2.5).abs() < 1e-9);
        assert!((signed_secs(None, Some(d)) + 2.5).abs() < 1e-9);
        assert_eq!(signed_secs(None, None), 0.0);
    }
}
