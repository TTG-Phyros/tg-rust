// SPDX-License-Identifier: GPL-2.0-only
//! Résultats affichés : marche, beat error, amplitude, BPH.
//!
//! Port de `compute_results()` (`legacy/src/computer.c`) et de
//! `amplitude_to_time()` (`legacy/src/output_panel.c`). La calibration de la
//! carte son est exprimée en ppm (cf. `docs/DECISIONS.md`, D-03).
//!
//! ```
//! use tg_core::results::{ppm_to_s_per_day, s_per_day_to_ppm};
//! assert!((ppm_to_s_per_day(1.0) - 0.0864).abs() < 1e-12);
//! assert!((s_per_day_to_ppm(0.864) - 10.0).abs() < 1e-9);
//! ```

use crate::bph::{guess_bph, DEFAULT_BPH};
use crate::dsp::StepResult;

/// Angle de levée par défaut, en degrés (`DEFAULT_LA`).
pub const DEFAULT_LIFT_ANGLE: f64 = 52.0;
/// Angle de levée minimal, en degrés (`MIN_LA`).
pub const MIN_LIFT_ANGLE: f64 = 10.0;
/// Angle de levée maximal, en degrés (`MAX_LA`).
pub const MAX_LIFT_ANGLE: f64 = 90.0;
/// Amplitude minimale considérée comme valide, en degrés.
pub const MIN_AMPLITUDE: f64 = 135.0;
/// Amplitude maximale considérée comme valide, en degrés.
pub const MAX_AMPLITUDE: f64 = 360.0;
/// Correction de calibration maximale, en ppm (±100 s/j comme tg).
pub const MAX_CAL_PPM: f64 = 100.0 / 0.0864;

/// Réglages de la mesure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// BPH imposé, ou `None` pour la détection automatique.
    pub bph: Option<u32>,
    /// Angle de levée, en degrés.
    pub lift_angle_deg: f64,
    /// Erreur de la carte son, en ppm (positive si elle échantillonne trop
    /// vite).
    pub cal_ppm: f64,
    /// Mode « light » de tg (fréquence divisée par 2, sans suppresseur de
    /// bruit).
    pub light: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            bph: None,
            lift_angle_deg: DEFAULT_LIFT_ANGLE,
            cal_ppm: 0.0,
            light: false,
        }
    }
}

/// Mesure affichable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measurement {
    /// Marche, en secondes par jour (positive si la montre avance).
    pub rate_s_per_day: f64,
    /// Beat error, en millisecondes.
    pub beat_error_ms: f64,
    /// Amplitude, en degrés, ou `None` si indisponible (hors [135°, 360°]).
    pub amplitude_deg: Option<f64>,
    /// Cadence utilisée (imposée ou devinée), en bph.
    pub bph: u32,
    /// Vrai si la cadence a été devinée.
    pub bph_guessed: bool,
    /// Période mesurée (deux battements), en secondes.
    pub period_s: f64,
    /// Écart-type de la période, en secondes.
    pub sigma_s: f64,
    /// Fréquence d'échantillonnage effective (corrigée), en Hz.
    pub effective_sample_rate: f64,
}

/// Convertit des ppm en s/j (1 ppm = 0,0864 s/j).
pub fn ppm_to_s_per_day(ppm: f64) -> f64 {
    ppm * 0.0864
}

/// Convertit des s/j en ppm.
pub fn s_per_day_to_ppm(s_per_day: f64) -> f64 {
    s_per_day / 0.0864
}

/// Fréquence effective (Hz) d'une carte de fréquence nominale `nominal`
/// (Hz) dont l'erreur est `cal_ppm`. cf. `compute_results()`.
pub fn effective_sample_rate(nominal: f64, cal_ppm: f64) -> f64 {
    nominal * (1.0 + cal_ppm * 1e-6)
}

/// Calcule la mesure affichable d'un résultat de fenêtre.
/// cf. `compute_results()` de `legacy/src/computer.c`.
pub fn compute(step: &StepResult, settings: &Settings) -> Measurement {
    let sr = effective_sample_rate(step.sample_rate as f64, settings.cal_ppm);
    let period_s = step.period / sr;
    let (bph, bph_guessed) = match settings.bph {
        Some(b) if b > 0 => (b, false),
        _ => (guess_bph(period_s), true),
    };
    let rate = (7200.0 / (bph as f64 * period_s) - 1.0) * 86400.0;
    let amp = settings.lift_angle_deg * step.amp;
    let amplitude_deg = if (MIN_AMPLITUDE..=MAX_AMPLITUDE).contains(&amp) {
        Some(amp)
    } else {
        None
    };
    Measurement {
        rate_s_per_day: rate,
        beat_error_ms: step.be.abs() * 1000.0 / sr,
        amplitude_deg,
        bph,
        bph_guessed,
        period_s,
        sigma_s: step.sigma / sr,
        effective_sample_rate: sr,
    }
}

/// Cadence affichée sans résultat : celle imposée, sinon `DEFAULT_BPH`.
pub fn bph_without_signal(settings: &Settings) -> u32 {
    settings.bph.filter(|&b| b > 0).unwrap_or(DEFAULT_BPH)
}

/// Durée de l'impulsion (s) correspondant à une amplitude `amp_deg` pour un
/// angle de levée `la_deg` et une période `period_s` (deux battements).
/// cf. `amplitude_to_time()` : `t = P·asin(LA/(2A))/π`. `None` si `2A < LA`
/// ou si une entrée n'est pas finie et positive.
pub fn amplitude_to_time(period_s: f64, la_deg: f64, amp_deg: f64) -> Option<f64> {
    if !(period_s > 0.0 && la_deg > 0.0 && amp_deg > 0.0) || 2.0 * amp_deg < la_deg {
        return None;
    }
    let t = period_s * (la_deg / (2.0 * amp_deg)).asin() / std::f64::consts::PI;
    t.is_finite().then_some(t)
}

/// Amplitude (degrés) correspondant à une impulsion de `pulse_s` secondes :
/// inverse de [`amplitude_to_time`]. `None` si les entrées ne sont pas
/// finies et positives ou si l'impulsion dépasse la demi-période.
pub fn time_to_amplitude(period_s: f64, la_deg: f64, pulse_s: f64) -> Option<f64> {
    if !(period_s > 0.0 && la_deg > 0.0 && pulse_s > 0.0) || pulse_s >= period_s / 2.0 {
        return None;
    }
    let a = la_deg / (2.0 * (std::f64::consts::PI * pulse_s / period_s).sin());
    a.is_finite().then_some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(period: f64, be: f64, amp: f64) -> StepResult {
        StepResult {
            sample_rate: 48000,
            sample_count: 96000,
            period,
            sigma: 1.0,
            be,
            waveform: vec![],
            waveform_max: 1.0,
            tic: 0,
            toc: 0,
            tic_pulse: 1.0,
            toc_pulse: 1.0,
            amp,
            timestamp: 0,
            events: vec![],
        }
    }

    #[test]
    fn marche_nulle_a_la_periode_nominale() {
        let m = compute(&step(16000.0, 0.0, 5.0), &Settings::default());
        assert_eq!(m.bph, 21600);
        assert!(m.bph_guessed);
        assert!(m.rate_s_per_day.abs() < 1e-9);
        assert!((m.amplitude_deg.unwrap() - 260.0).abs() < 1e-9);
    }

    #[test]
    fn marche_et_beat_error() {
        // période 1e-4 plus courte : la montre avance de 8,64 s/j
        let m = compute(
            &step(16000.0 / (1.0 + 1e-4), 48.0, 5.0),
            &Settings::default(),
        );
        assert!((m.rate_s_per_day - 8.64).abs() < 1e-6);
        assert!((m.beat_error_ms - 1.0).abs() < 1e-9);
        let m = compute(&step(16000.0, -48.0, 5.0), &Settings::default());
        assert!((m.beat_error_ms - 1.0).abs() < 1e-9);
    }

    #[test]
    fn calibration_corrige_la_marche() {
        // carte à +37 ppm : la période en échantillons est 37 ppm trop longue
        let p = 16000.0 * (1.0 + 37e-6);
        let brut = compute(&step(p, 0.0, 5.0), &Settings::default());
        assert!((brut.rate_s_per_day + 37.0 * 0.0864).abs() < 0.01);
        let s = Settings {
            cal_ppm: 37.0,
            ..Settings::default()
        };
        assert!(compute(&step(p, 0.0, 5.0), &s).rate_s_per_day.abs() < 1e-6);
    }

    #[test]
    fn amplitude_hors_plage_indisponible() {
        let s = Settings::default();
        assert_eq!(compute(&step(16000.0, 0.0, -1.0), &s).amplitude_deg, None);
        assert_eq!(compute(&step(16000.0, 0.0, 2.0), &s).amplitude_deg, None);
        assert_eq!(compute(&step(16000.0, 0.0, 7.0), &s).amplitude_deg, None);
        assert_eq!(
            compute(&step(16000.0, 0.0, f64::NAN), &s).amplitude_deg,
            None
        );
    }

    #[test]
    fn bph_impose() {
        let s = Settings {
            bph: Some(28800),
            ..Settings::default()
        };
        let m = compute(&step(16000.0, 0.0, 5.0), &s);
        assert_eq!(m.bph, 28800);
        assert!(!m.bph_guessed);
        assert_eq!(bph_without_signal(&s), 28800);
        assert_eq!(bph_without_signal(&Settings::default()), 21600);
        let zero = Settings {
            bph: Some(0),
            ..Settings::default()
        };
        assert_eq!(bph_without_signal(&zero), 21600);
        assert!(compute(&step(16000.0, 0.0, 5.0), &zero).bph_guessed);
    }

    #[test]
    fn conversions_et_impulsions() {
        assert!((s_per_day_to_ppm(ppm_to_s_per_day(12.5)) - 12.5).abs() < 1e-12);
        assert!((effective_sample_rate(48000.0, 100.0) - 48004.8).abs() < 1e-9);
        let t = amplitude_to_time(1.0 / 3.0, 52.0, 270.0).unwrap();
        let a = time_to_amplitude(1.0 / 3.0, 52.0, t).unwrap();
        assert!((a - 270.0).abs() < 1e-9);
        assert_eq!(amplitude_to_time(1.0, 52.0, 20.0), None);
        assert_eq!(amplitude_to_time(0.0, 52.0, 200.0), None);
        assert_eq!(amplitude_to_time(f64::NAN, 52.0, 200.0), None);
        assert_eq!(time_to_amplitude(1.0, 52.0, 0.6), None);
        assert_eq!(time_to_amplitude(1.0, 52.0, -0.1), None);
    }
}
