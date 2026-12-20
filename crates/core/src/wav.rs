// SPDX-License-Identifier: GPL-2.0-only
//! Lecture et écriture de fichiers WAV (sessions enregistrées, tests de
//! non-régression).
//!
//! La lecture mélange les canaux comme la capture (somme des deux premiers,
//! cf. [`crate::stream::mix_to_mono`]) et ramène tout en `f32` dans
//! [−1, 1] (ou [−2, 2] en stéréo sommée).
//!
//! ```
//! use tg_core::wav::{read_wav_bytes, write_wav_bytes, WavFormat};
//! let bytes = write_wav_bytes(44100, &[0.0, 0.5, -0.5], WavFormat::Pcm16).unwrap();
//! let w = read_wav_bytes(&bytes).unwrap();
//! assert_eq!(w.sample_rate, 44100);
//! assert!((w.samples[1] - 0.5).abs() < 1e-4);
//! ```

use crate::stream::mix_to_mono;
use std::fmt;
use std::io::Cursor;
use std::path::Path;

/// Contenu audio d'un fichier WAV, en mono.
#[derive(Debug, Clone, PartialEq)]
pub struct WavAudio {
    /// Fréquence d'échantillonnage, en Hz.
    pub sample_rate: u32,
    /// Nombre de canaux du fichier.
    pub channels: u16,
    /// Échantillons mono.
    pub samples: Vec<f32>,
}

impl WavAudio {
    /// Durée, en secondes.
    pub fn duration_s(&self) -> f64 {
        self.samples.len() as f64 / self.sample_rate.max(1) as f64
    }
}

/// Format d'écriture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WavFormat {
    /// Entiers 16 bits (compact, valeurs écrêtées à ±1).
    Pcm16,
    /// Flottants 32 bits (sans perte).
    Float32,
}

/// Erreurs de lecture ou d'écriture WAV.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WavError {
    /// Fichier illisible ou impossible à écrire (message du système).
    Io(String),
    /// Fichier corrompu ou format non pris en charge.
    Format(String),
    /// Fichier sans aucun échantillon.
    Empty,
}

impl fmt::Display for WavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WavError::Io(m) => write!(f, "erreur d'accès au fichier : {m}"),
            WavError::Format(m) => write!(f, "fichier WAV invalide : {m}"),
            WavError::Empty => write!(f, "fichier WAV vide"),
        }
    }
}

impl std::error::Error for WavError {}

fn map_err(e: hound::Error) -> WavError {
    match e {
        hound::Error::IoError(io) => match io.kind() {
            std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::InvalidData => {
                WavError::Format(io.to_string())
            }
            _ => WavError::Io(io.to_string()),
        },
        other => WavError::Format(other.to_string()),
    }
}

fn decode<R: std::io::Read>(reader: hound::WavReader<R>) -> Result<WavAudio, WavError> {
    let spec = reader.spec();
    if spec.sample_rate == 0 || spec.channels == 0 {
        return Err(WavError::Format("en-tête incohérent".into()));
    }
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .into_samples::<f32>()
            .collect::<Result<_, _>>()
            .map_err(map_err)?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            reader
                .into_samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()
                .map_err(map_err)?
        }
    };
    let samples = mix_to_mono(&interleaved, spec.channels as usize);
    if samples.is_empty() {
        return Err(WavError::Empty);
    }
    Ok(WavAudio {
        sample_rate: spec.sample_rate,
        channels: spec.channels,
        samples,
    })
}

/// Lit un fichier WAV.
///
/// # Erreurs
/// [`WavError::Io`] si le fichier est illisible, [`WavError::Format`] s'il
/// est corrompu, [`WavError::Empty`] s'il ne contient aucun échantillon.
pub fn read_wav(path: &Path) -> Result<WavAudio, WavError> {
    let reader = hound::WavReader::open(path).map_err(map_err)?;
    decode(reader)
}

/// Lit un WAV depuis la mémoire (mêmes erreurs que [`read_wav`]).
pub fn read_wav_bytes(bytes: &[u8]) -> Result<WavAudio, WavError> {
    let reader = hound::WavReader::new(Cursor::new(bytes)).map_err(map_err)?;
    decode(reader)
}

fn spec(sample_rate: u32, format: WavFormat) -> hound::WavSpec {
    match format {
        WavFormat::Pcm16 => hound::WavSpec {
            channels: 1,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
        WavFormat::Float32 => hound::WavSpec {
            channels: 1,
            sample_rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    }
}

fn write_all<W: std::io::Write + std::io::Seek>(
    w: &mut hound::WavWriter<W>,
    samples: &[f32],
    format: WavFormat,
) -> Result<(), WavError> {
    for &s in samples {
        match format {
            WavFormat::Pcm16 => {
                let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                w.write_sample(v).map_err(map_err)?
            }
            WavFormat::Float32 => w.write_sample(s).map_err(map_err)?,
        }
    }
    Ok(())
}

/// Écrit un WAV mono.
///
/// # Erreurs
/// [`WavError::Io`] si le fichier ne peut pas être créé,
/// [`WavError::Format`] si la fréquence est nulle.
pub fn write_wav(
    path: &Path,
    sample_rate: u32,
    samples: &[f32],
    format: WavFormat,
) -> Result<(), WavError> {
    if sample_rate == 0 {
        return Err(WavError::Format("fréquence nulle".into()));
    }
    let mut w = hound::WavWriter::create(path, spec(sample_rate, format)).map_err(map_err)?;
    write_all(&mut w, samples, format)?;
    w.finalize().map_err(map_err)
}

/// Écrit un WAV mono en mémoire (mêmes erreurs que [`write_wav`]).
pub fn write_wav_bytes(
    sample_rate: u32,
    samples: &[f32],
    format: WavFormat,
) -> Result<Vec<u8>, WavError> {
    if sample_rate == 0 {
        return Err(WavError::Format("fréquence nulle".into()));
    }
    let mut cur = Cursor::new(Vec::new());
    {
        let mut w = hound::WavWriter::new(&mut cur, spec(sample_rate, format)).map_err(map_err)?;
        write_all(&mut w, samples, format)?;
        w.finalize().map_err(map_err)?;
    }
    Ok(cur.into_inner())
}

/// Écrivain WAV incrémental, pour enregistrer une session au fil de l'eau
/// (fonction E).
pub struct WavRecorder {
    writer: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    written: u64,
}

impl fmt::Debug for WavRecorder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WavRecorder")
            .field("written", &self.written)
            .finish()
    }
}

impl WavRecorder {
    /// Crée le fichier (flottants 32 bits, mono).
    ///
    /// # Erreurs
    /// [`WavError::Io`] si le fichier ne peut pas être créé.
    pub fn create(path: &Path, sample_rate: u32) -> Result<Self, WavError> {
        if sample_rate == 0 {
            return Err(WavError::Format("fréquence nulle".into()));
        }
        let writer = hound::WavWriter::create(path, spec(sample_rate, WavFormat::Float32))
            .map_err(map_err)?;
        Ok(WavRecorder { writer, written: 0 })
    }

    /// Ajoute un bloc d'échantillons.
    ///
    /// # Erreurs
    /// [`WavError::Io`] en cas d'erreur d'écriture.
    pub fn write(&mut self, block: &[f32]) -> Result<(), WavError> {
        write_all(&mut self.writer, block, WavFormat::Float32)?;
        self.written += block.len() as u64;
        Ok(())
    }

    /// Nombre d'échantillons écrits.
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Termine le fichier (met à jour l'en-tête).
    ///
    /// # Erreurs
    /// [`WavError::Io`] en cas d'erreur d'écriture.
    pub fn finish(self) -> Result<(), WavError> {
        self.writer.finalize().map_err(map_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(nom: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("tg-core-test-{}-{nom}", std::process::id()))
    }

    #[test]
    fn aller_retour_16_bits_et_flottant() {
        let x = [0.0f32, 0.25, -0.25, 1.5, -1.5];
        let w = read_wav_bytes(&write_wav_bytes(48000, &x, WavFormat::Pcm16).unwrap()).unwrap();
        assert_eq!(w.channels, 1);
        assert!((w.samples[1] - 0.25).abs() < 1e-4);
        assert!((w.samples[3] - 1.0).abs() < 1e-4, "écrêtage");
        let f = read_wav_bytes(&write_wav_bytes(48000, &x, WavFormat::Float32).unwrap()).unwrap();
        assert_eq!(f.samples, x.to_vec());
        assert!((f.duration_s() - 5.0 / 48000.0).abs() < 1e-12);
    }

    #[test]
    fn fichier_sur_disque_et_enregistreur() {
        let p = tmp("disque.wav");
        write_wav(&p, 8000, &[0.1, 0.2], WavFormat::Float32).unwrap();
        assert_eq!(read_wav(&p).unwrap().samples, vec![0.1, 0.2]);
        let mut r = WavRecorder::create(&p, 8000).unwrap();
        r.write(&[0.5; 10]).unwrap();
        r.write(&[0.25; 5]).unwrap();
        assert_eq!(r.written(), 15);
        assert!(format!("{r:?}").contains("15"));
        r.finish().unwrap();
        let w = read_wav(&p).unwrap();
        assert_eq!(w.samples.len(), 15);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn stereo_sommee() {
        let mut cur = Cursor::new(Vec::new());
        {
            let spec = hound::WavSpec {
                channels: 2,
                sample_rate: 44100,
                bits_per_sample: 24,
                sample_format: hound::SampleFormat::Int,
            };
            let mut w = hound::WavWriter::new(&mut cur, spec).unwrap();
            for v in [1 << 22, 1 << 21, 0, -(1 << 22)] {
                w.write_sample(v).unwrap();
            }
            w.finalize().unwrap();
        }
        let a = read_wav_bytes(&cur.into_inner()).unwrap();
        assert_eq!(a.channels, 2);
        assert_eq!(a.samples, vec![0.75, -0.5]);
    }

    #[test]
    fn erreurs() {
        assert!(matches!(
            read_wav(Path::new("/n/existe/pas.wav")),
            Err(WavError::Io(_))
        ));
        assert!(matches!(
            read_wav_bytes(b"RIFF\x00\x00garbage"),
            Err(WavError::Format(_))
        ));
        assert!(read_wav_bytes(&[]).is_err());
        // WAV tronqué au milieu des données
        let ok = write_wav_bytes(8000, &[0.5; 100], WavFormat::Pcm16).unwrap();
        let tronque = &ok[..ok.len() - 51];
        assert!(read_wav_bytes(tronque).is_err());
        let vide = write_wav_bytes(8000, &[], WavFormat::Pcm16).unwrap();
        assert_eq!(read_wav_bytes(&vide), Err(WavError::Empty));
        assert!(write_wav_bytes(0, &[0.0], WavFormat::Pcm16).is_err());
        assert!(write_wav(&tmp("x.wav"), 0, &[0.0], WavFormat::Pcm16).is_err());
        assert!(WavRecorder::create(&tmp("y.wav"), 0).is_err());
        assert!(WavRecorder::create(Path::new("/n/existe/pas/z.wav"), 8000).is_err());
        assert!(write_wav(
            Path::new("/n/existe/pas/z.wav"),
            8000,
            &[0.0],
            WavFormat::Pcm16
        )
        .is_err());
        for e in [
            WavError::Io("a".into()),
            WavError::Format("b".into()),
            WavError::Empty,
        ] {
            assert!(!e.to_string().is_empty());
        }
    }
}
