// SPDX-License-Identifier: GPL-2.0-only
//! Niveau du signal et diagnostic de qualité de la prise de son.
//!
//! tg n'a pas d'équivalent : il analyse tout ce que la carte lui donne. Ce
//! module mesure les échantillons mono (ceux de
//! [`Capture::drain`](crate::Capture::drain)) pour dire à l'utilisateur si le
//! micro est trop loin, saturé ou noyé dans le bruit.
//!
//! ```
//! use tg_audio::level::{assess, LevelMeter, SignalQuality};
//! let mut m = LevelMeter::for_channels(1);
//! m.push(&[0.0; 4410]);
//! assert_eq!(assess(&m.stats()), SignalQuality::TooWeak);
//! ```

/// Seuil d'écrêtage, relatif à la pleine échelle : |x| ≥ 0,99.
pub const CLIP_LEVEL: f64 = 0.99;
/// Proportion maximale d'échantillons écrêtés : au-delà de 0,1 %, le
/// signal est jugé saturé.
pub const MAX_CLIP_RATIO: f64 = 0.001;
/// Crête minimale, en dBFS : sous −40 dBFS (1 % de la pleine échelle) le
/// signal est trop faible pour l'analyse.
pub const MIN_PEAK_DBFS: f64 = -40.0;
/// Facteur de crête (crête / RMS) minimal. Un tic de montre est impulsionnel
/// (facteur de crête de 10 à 30), un bruit large bande ne l'est pas. Le
/// seuil de 4 suggéré à l'origine est trop bas : un bruit blanc gaussien
/// atteint 4,5 à 5,5 sur quelques secondes (le maximum de N tirages vaut
/// environ √(2 ln 2N) écarts-types) ; 6 n'est dépassé par un tel bruit
/// qu'avec une probabilité de 2·10⁻⁹ par échantillon.
pub const MIN_CREST_FACTOR: f64 = 6.0;

/// Statistiques de niveau sur les échantillons mesurés.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelStats {
    /// Nombre d'échantillons valides mesurés.
    pub samples: u64,
    /// Nombre d'échantillons NaN ou infinis ignorés.
    pub invalid: u64,
    /// Niveau efficace, en dBFS (−∞ pour un silence parfait ou sans mesure).
    pub rms_dbfs: f64,
    /// Niveau crête, en dBFS (−∞ pour un silence parfait ou sans mesure).
    pub peak_dbfs: f64,
    /// Proportion (0 à 1) d'échantillons à |x| ≥ [`CLIP_LEVEL`] de la pleine échelle.
    pub clip_ratio: f64,
    /// Rapport crête / RMS (linéaire, sans unité) ; 0 sans signal.
    pub crest_factor: f64,
}

/// Diagnostic de la prise de son.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalQuality {
    /// Signal exploitable.
    Ok,
    /// Crête sous [`MIN_PEAK_DBFS`] (ou aucune mesure) : rapprocher le micro,
    /// monter le gain.
    TooWeak,
    /// Plus de [`MAX_CLIP_RATIO`] d'échantillons écrêtés : baisser le gain.
    Clipping,
    /// Facteur de crête sous [`MIN_CREST_FACTOR`] : bruit ou ronflement
    /// dominant, pas de tic net.
    TooNoisy,
}

/// Mesureur de niveau cumulatif (à remettre à zéro à chaque fenêtre,
/// typiquement 1 à 2 s, assez pour contenir plusieurs tics).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelMeter {
    full_scale: f64,
    sum_sq: f64,
    peak: f64,
    clipped: u64,
    samples: u64,
    invalid: u64,
}

impl Default for LevelMeter {
    fn default() -> Self {
        LevelMeter::for_channels(1)
    }
}

impl LevelMeter {
    /// Mesureur pour un signal mono obtenu en sommant `channels` canaux
    /// comme tg (au plus 2) : la pleine échelle vaut 1 pour un canal, 2 pour
    /// la somme de deux (voir [`Capture::channels`](crate::Capture::channels)).
    pub fn for_channels(channels: u16) -> Self {
        LevelMeter {
            full_scale: f64::from(channels.clamp(1, 2)),
            sum_sq: 0.0,
            peak: 0.0,
            clipped: 0,
            samples: 0,
            invalid: 0,
        }
    }

    /// Ajoute des échantillons mono ; les NaN et infinis sont comptés à part
    /// et ignorés.
    pub fn push(&mut self, samples: &[f32]) {
        let clip = CLIP_LEVEL * self.full_scale;
        for &x in samples {
            if !x.is_finite() {
                self.invalid += 1;
                continue;
            }
            let a = f64::from(x).abs();
            self.sum_sq += a * a;
            self.peak = self.peak.max(a);
            self.clipped += u64::from(a >= clip);
            self.samples += 1;
        }
    }

    /// Statistiques depuis la création ou le dernier [`LevelMeter::reset`].
    pub fn stats(&self) -> LevelStats {
        let n = self.samples.max(1) as f64;
        let rms = (self.sum_sq / n).sqrt();
        let dbfs = |v: f64| 20.0 * (v / self.full_scale).log10();
        LevelStats {
            samples: self.samples,
            invalid: self.invalid,
            rms_dbfs: dbfs(rms),
            peak_dbfs: dbfs(self.peak),
            clip_ratio: self.clipped as f64 / n,
            crest_factor: if rms > 0.0 { self.peak / rms } else { 0.0 },
        }
    }

    /// Remet les compteurs à zéro (garde la pleine échelle).
    pub fn reset(&mut self) {
        *self = LevelMeter {
            full_scale: self.full_scale,
            ..LevelMeter::default()
        };
    }
}

/// Diagnostic à partir des statistiques, dans l'ordre : écrêtage, signal
/// trop faible (ou aucune mesure), bruit, sinon correct.
pub fn assess(s: &LevelStats) -> SignalQuality {
    if s.samples == 0 {
        SignalQuality::TooWeak
    } else if s.clip_ratio > MAX_CLIP_RATIO {
        SignalQuality::Clipping
    } else if s.peak_dbfs.is_nan() || s.peak_dbfs < MIN_PEAK_DBFS {
        SignalQuality::TooWeak
    } else if s.crest_factor.is_nan() || s.crest_factor < MIN_CREST_FACTOR {
        SignalQuality::TooNoisy
    } else {
        SignalQuality::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::synth::{generate, Rng, SynthParams};

    fn measure(channels: u16, samples: &[f32]) -> LevelStats {
        let mut m = LevelMeter::for_channels(channels);
        m.push(samples);
        m.stats()
    }

    fn gaussian(n: usize, sigma: f64, seed: u64) -> Vec<f32> {
        let mut rng = Rng::new(seed);
        (0..n).map(|_| (rng.normal() * sigma) as f32).collect()
    }

    #[test]
    fn silence_trop_faible() {
        // préparation / action
        let s = measure(1, &[0.0; 44100]);
        // assertion
        assert_eq!(s.samples, 44100);
        assert_eq!(s.peak_dbfs, f64::NEG_INFINITY);
        assert_eq!(s.crest_factor, 0.0);
        assert_eq!(assess(&s), SignalQuality::TooWeak);
    }

    #[test]
    fn entree_vide() {
        // préparation / action
        let s = LevelMeter::default().stats();
        // assertion
        assert_eq!(s.samples, 0);
        assert_eq!(s.clip_ratio, 0.0);
        assert_eq!(assess(&s), SignalQuality::TooWeak);
    }

    #[test]
    fn signal_ecrete() {
        // préparation : tics synthétiques saturés (gain ×20 puis bornés à ±1)
        let p = SynthParams {
            duration_s: 2.0,
            ..SynthParams::default()
        };
        let x: Vec<f32> = generate(&p)
            .unwrap()
            .iter()
            .map(|v| (v * 20.0).clamp(-1.0, 1.0))
            .collect();
        // action
        let s = measure(1, &x);
        // assertion
        assert!(s.clip_ratio > MAX_CLIP_RATIO, "{s:?}");
        assert_eq!(assess(&s), SignalQuality::Clipping);
    }

    #[test]
    fn pleine_echelle_stereo() {
        // préparation : 0,9 par canal, sommé sur deux canaux = 1,8
        let x = vec![1.8f32; 100];
        // action
        let stereo = measure(2, &x);
        let mono = measure(1, &x);
        // assertion : pas d'écrêtage en stéréo, écrêtage en mono
        assert_eq!(stereo.clip_ratio, 0.0);
        assert!((stereo.peak_dbfs - 20.0 * 0.9f64.log10()).abs() < 1e-6);
        assert_eq!(mono.clip_ratio, 1.0);
        assert_eq!(LevelMeter::for_channels(0), LevelMeter::for_channels(1));
        assert_eq!(LevelMeter::for_channels(8), LevelMeter::for_channels(2));
    }

    #[test]
    fn signal_faible() {
        // préparation : tics à −46 dBFS
        let p = SynthParams {
            duration_s: 2.0,
            gain: 0.005,
            ..SynthParams::default()
        };
        // action
        let s = measure(1, &generate(&p).unwrap());
        // assertion
        assert!(s.peak_dbfs < MIN_PEAK_DBFS, "{s:?}");
        assert_eq!(assess(&s), SignalQuality::TooWeak);
    }

    #[test]
    fn bruit_blanc_trop_bruite() {
        for seed in 1..=5 {
            // préparation : 10 s de bruit gaussien à −20 dBFS RMS
            let x = gaussian(441_000, 0.1, seed);
            // action
            let s = measure(1, &x);
            // assertion
            assert!(
                s.crest_factor > 4.0 && s.crest_factor < MIN_CREST_FACTOR,
                "{s:?}"
            );
            assert_eq!(assess(&s), SignalQuality::TooNoisy);
        }
    }

    #[test]
    fn tics_impulsionnels_corrects() {
        for bph in [12_000, 21_600, 28_800, 36_000] {
            // préparation
            let p = SynthParams {
                duration_s: 2.0,
                bph,
                noise_rms: 0.02,
                ..SynthParams::default()
            };
            // action
            let s = measure(1, &generate(&p).unwrap());
            // assertion
            assert!(s.crest_factor > 2.0 * MIN_CREST_FACTOR, "{bph} : {s:?}");
            assert_eq!(assess(&s), SignalQuality::Ok, "{bph} : {s:?}");
        }
    }

    #[test]
    fn nan_et_infinis_ignores() {
        // préparation
        let mut m = LevelMeter::default();
        // action
        m.push(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.5, -0.5]);
        let s = m.stats();
        // assertion
        assert_eq!(s.samples, 2);
        assert_eq!(s.invalid, 3);
        assert!((s.peak_dbfs - 20.0 * 0.5f64.log10()).abs() < 1e-9);
        assert!((s.crest_factor - 1.0).abs() < 1e-9);
        let que_des_nan = measure(1, &[f32::NAN; 10]);
        assert_eq!(assess(&que_des_nan), SignalQuality::TooWeak);
    }

    #[test]
    fn statistiques_nan_non_ok() {
        // préparation : statistiques corrompues fournies par l'appelant
        let s = LevelStats {
            samples: 10,
            invalid: 0,
            rms_dbfs: f64::NAN,
            peak_dbfs: f64::NAN,
            clip_ratio: 0.0,
            crest_factor: f64::NAN,
        };
        let crete_nan = LevelStats {
            peak_dbfs: -6.0,
            ..s
        };
        // action / assertion
        assert_eq!(assess(&s), SignalQuality::TooWeak);
        assert_eq!(assess(&crete_nan), SignalQuality::TooNoisy);
    }

    #[test]
    fn reset_remet_a_zero() {
        // préparation
        let mut m = LevelMeter::for_channels(2);
        m.push(&[1.0, f32::NAN]);
        // action
        m.reset();
        // assertion
        assert_eq!(m, LevelMeter::for_channels(2));
    }
}
