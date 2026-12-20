// SPDX-License-Identifier: GPL-2.0-only
//! # tg-cli
//!
//! Fonctions de la ligne de commande, séparées de `main.rs` pour être
//! testées : analyse d'un enregistrement WAV (rejoué comme un flux, à la
//! manière du thread de calcul de tg), synthèse d'un signal de montre,
//! calibration par montre à quartz sur un enregistrement, et mise en forme
//! des résultats en français ou en JSON.
//!
//! ```
//! use tg_cli::{analyze_samples, AnalyzeOptions};
//! use tg_core::synth::{generate, SynthParams};
//! let p = SynthParams { duration_s: 18.0, ..SynthParams::default() };
//! let sig = generate(&p).unwrap();
//! let rapport = analyze_samples(&sig, p.sample_rate, &AnalyzeOptions::default()).unwrap();
//! assert_eq!(rapport.measurement.unwrap().bph, 21600);
//! ```

pub mod format;

use std::fmt;
use tg_core::analyzer::Analyzer;
use tg_core::dsp::DspError;
use tg_core::quartz::{QuartzCalibrator, QuartzStatus};
use tg_core::results::{Measurement, Settings};
use tg_core::stream::{Decimator, SampleHistory};

/// Erreurs de la ligne de commande.
#[derive(Debug)]
pub enum CliError {
    /// Fichier WAV illisible ou invalide.
    Wav(tg_core::wav::WavError),
    /// Fréquence d'échantillonnage inutilisable.
    Dsp(DspError),
    /// Paramètre de synthèse invalide.
    Synth(tg_core::synth::SynthError),
    /// Option invalide (message en français).
    Option(String),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliError::Wav(e) => write!(f, "{e}"),
            CliError::Dsp(e) => write!(f, "{e}"),
            CliError::Synth(e) => write!(f, "{e}"),
            CliError::Option(m) => write!(f, "option invalide : {m}"),
        }
    }
}

impl std::error::Error for CliError {}

impl From<tg_core::wav::WavError> for CliError {
    fn from(e: tg_core::wav::WavError) -> Self {
        CliError::Wav(e)
    }
}
impl From<DspError> for CliError {
    fn from(e: DspError) -> Self {
        CliError::Dsp(e)
    }
}
impl From<tg_core::synth::SynthError> for CliError {
    fn from(e: tg_core::synth::SynthError) -> Self {
        CliError::Synth(e)
    }
}

/// Options d'analyse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyzeOptions {
    /// Réglages de mesure (BPH imposé, angle de levée, calibration, light).
    pub settings: Settings,
    /// Pas de rejeu, en secondes (cadence des analyses ; tg : 0,1 s).
    pub step_s: f64,
}

impl Default for AnalyzeOptions {
    fn default() -> Self {
        AnalyzeOptions {
            settings: Settings::default(),
            step_s: 0.5,
        }
    }
}

/// Une mesure intermédiaire du rejeu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeriesPoint {
    /// Temps écoulé dans l'enregistrement, en secondes.
    pub t_s: f64,
    /// Niveau de signal (0 à 4, négatif si périmé).
    pub signal: i32,
    /// Mesure à cet instant, si disponible et à jour.
    pub measurement: Option<Measurement>,
}

/// Rapport d'analyse d'un enregistrement.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalyzeReport {
    /// Fréquence d'échantillonnage du fichier, en Hz.
    pub sample_rate: u32,
    /// Durée analysée, en secondes.
    pub duration_s: f64,
    /// Niveau de signal final (0 à 4, négatif si périmé).
    pub signal: i32,
    /// Mesure finale.
    pub measurement: Option<Measurement>,
    /// Mesures intermédiaires (une par pas).
    pub series: Vec<SeriesPoint>,
    /// Nombre de battements localisés (bande papier).
    pub events: usize,
}

impl AnalyzeReport {
    /// Écart-type de la marche (s/j) sur les `last_n` dernières mesures à
    /// jour : indicateur de stabilité. `None` s'il y en a moins de 2.
    pub fn rate_spread(&self, last_n: usize) -> Option<f64> {
        let rates: Vec<f64> = self
            .series
            .iter()
            .rev()
            .filter(|p| p.signal > 0)
            .filter_map(|p| p.measurement.map(|m| m.rate_s_per_day))
            .take(last_n)
            .collect();
        if rates.len() < 2 {
            return None;
        }
        let mean = rates.iter().sum::<f64>() / rates.len() as f64;
        let var = rates.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (rates.len() - 1) as f64;
        Some(var.sqrt())
    }
}

/// Analyse des échantillons mono à `sample_rate` Hz, rejoués par pas de
/// `options.step_s` secondes comme un flux en direct.
///
/// # Erreurs
/// [`CliError::Dsp`] si la fréquence est inutilisable,
/// [`CliError::Option`] si le pas n'est pas un nombre positif.
pub fn analyze_samples(
    samples: &[f32],
    sample_rate: u32,
    options: &AnalyzeOptions,
) -> Result<AnalyzeReport, CliError> {
    if !(options.step_s > 0.0 && options.step_s.is_finite()) {
        return Err(CliError::Option(format!("pas de {} s", options.step_s)));
    }
    let st = &options.settings;
    if let Some(b) = st.bph.filter(|&b| !tg_core::bph::is_valid_bph(b)) {
        return Err(CliError::Option(format!(
            "cadence de {b} bph hors plage ({} à {})",
            tg_core::bph::MIN_BPH,
            tg_core::bph::MAX_BPH
        )));
    }
    let (la_min, la_max) = (
        tg_core::results::MIN_LIFT_ANGLE,
        tg_core::results::MAX_LIFT_ANGLE,
    );
    if !(st.lift_angle_deg >= la_min && st.lift_angle_deg <= la_max) {
        return Err(CliError::Option(format!(
            "angle de levée de {}° hors plage ({la_min} à {la_max}°)",
            st.lift_angle_deg
        )));
    }
    let cal_max = tg_core::results::MAX_CAL_PPM;
    if st.cal_ppm.is_nan() || st.cal_ppm.abs() > cal_max {
        return Err(CliError::Option(format!(
            "correction de {} ppm hors plage (±{cal_max} ppm)",
            st.cal_ppm
        )));
    }
    let light = options.settings.light;
    let rate = if light { sample_rate / 2 } else { sample_rate };
    let mut analyzer = Analyzer::new(rate, light)?;
    let mut history = SampleHistory::new(analyzer.max_window());
    let mut decimator = Decimator::default();
    let block = ((options.step_s * sample_rate as f64).round() as usize).max(1);
    let mut series = Vec::new();
    let mut last = None;
    for chunk in samples.chunks(block) {
        if light {
            history.push(&decimator.process(chunk));
        } else {
            history.push(chunk);
        }
        if history.total() < 2 * rate as u64 {
            continue;
        }
        let ts = history.total();
        let a = analyzer.analyze(history.contiguous(), ts, &options.settings);
        series.push(SeriesPoint {
            t_s: ts as f64 / rate as f64,
            signal: a.signal,
            measurement: if a.is_old {
                None
            } else {
                a.measurement(&options.settings)
            },
        });
        last = Some(a);
    }
    let (signal, measurement) = match &last {
        Some(a) => (a.signal, a.measurement(&options.settings)),
        None => (0, None),
    };
    Ok(AnalyzeReport {
        sample_rate,
        duration_s: samples.len() as f64 / sample_rate.max(1) as f64,
        signal,
        measurement,
        series,
        events: analyzer.events().len(),
    })
}

/// Calibration par montre à quartz sur un enregistrement (un cycle par
/// seconde, comme tg). `points` = nombre de points de phase (900 dans tg).
///
/// # Erreurs
/// [`CliError::Dsp`] si la fréquence est inutilisable.
pub fn quartz_samples(
    samples: &[f32],
    sample_rate: u32,
    points: usize,
) -> Result<QuartzStatus, CliError> {
    let mut cal = QuartzCalibrator::with_size(sample_rate, false, points)?;
    let sr = sample_rate as usize;
    let mut status = cal.status();
    let mut end = 2 * sr;
    while end <= samples.len() {
        let start = end.saturating_sub(cal.max_window());
        status = cal.analyze(&samples[start..end], end as u64);
        if status.state != tg_core::quartz::QuartzState::Acquiring {
            break;
        }
        end += sr;
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::synth::{generate, generate_quartz, SynthParams};

    #[test]
    fn analyse_complete() {
        // Préparation
        let p = SynthParams {
            rate_s_per_day: 7.0,
            beat_error_ms: 0.4,
            duration_s: 20.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        // Action
        let r = analyze_samples(&sig, p.sample_rate, &AnalyzeOptions::default()).unwrap();
        // Assertion
        let m = r.measurement.unwrap();
        assert!((m.rate_s_per_day - 7.0).abs() < 0.5);
        assert!((m.beat_error_ms - 0.4).abs() < 0.1);
        assert_eq!(r.signal, 4);
        assert!(r.events > 50);
        assert!(r.series.len() > 30);
        assert!(r.rate_spread(10).unwrap() < 1.0);
        assert!((r.duration_s - 20.0).abs() < 1e-9);
    }

    #[test]
    fn analyse_light() {
        let p = SynthParams {
            duration_s: 12.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        let o = AnalyzeOptions {
            settings: Settings {
                light: true,
                ..Settings::default()
            },
            step_s: 1.0,
        };
        let r = analyze_samples(&sig, p.sample_rate, &o).unwrap();
        assert!(r.measurement.unwrap().rate_s_per_day.abs() < 1.0);
    }

    #[test]
    fn cas_limites() {
        let o = AnalyzeOptions::default();
        let vide = analyze_samples(&[], 44100, &o).unwrap();
        assert!(vide.measurement.is_none());
        assert_eq!(vide.signal, 0);
        assert_eq!(vide.rate_spread(5), None);
        assert!(matches!(
            analyze_samples(&[0.0; 10], 10, &o),
            Err(CliError::Dsp(_))
        ));
        for pas in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let o = AnalyzeOptions {
                step_s: pas,
                ..AnalyzeOptions::default()
            };
            assert!(matches!(
                analyze_samples(&[0.0; 10], 44100, &o),
                Err(CliError::Option(_))
            ));
        }
        let silence = analyze_samples(&vec![0.0; 44100 * 3], 44100, &o).unwrap();
        assert!(silence.measurement.is_none());
        assert!(quartz_samples(&[], 1, 10).is_err());
    }

    #[test]
    fn quartz() {
        let sig = generate_quartz(16000, 70.0, -20.0, 0.0, 1).unwrap();
        let st = quartz_samples(&sig, 16000, 45).unwrap();
        let ppm = st.result_ppm().unwrap();
        assert!((ppm + 20.0).abs() < 3.0, "{ppm}");
        let court = quartz_samples(&sig[..16000], 16000, 20).unwrap();
        assert_eq!(court.percent, 0);
    }

    #[test]
    fn messages_erreur() {
        let e = CliError::Option("x".into());
        assert!(e.to_string().contains("option invalide"));
        let e: CliError = DspError::InvalidSampleRate(3).into();
        assert!(e.to_string().contains("3 Hz"));
        let e: CliError = tg_core::wav::WavError::Empty.into();
        assert!(e.to_string().contains("vide"));
        let e: CliError = tg_core::synth::SynthError("bph").into();
        assert!(e.to_string().contains("bph"));
    }

    #[test]
    fn options_hors_plage_refusees() {
        let sig = vec![0.0f32; 44100];
        for st in [
            Settings {
                bph: Some(5),
                ..Settings::default()
            },
            Settings {
                lift_angle_deg: 0.0,
                ..Settings::default()
            },
            Settings {
                lift_angle_deg: f64::NAN,
                ..Settings::default()
            },
            Settings {
                cal_ppm: 1e9,
                ..Settings::default()
            },
        ] {
            let o = AnalyzeOptions {
                settings: st,
                step_s: 0.5,
            };
            assert!(
                matches!(analyze_samples(&sig, 44100, &o), Err(CliError::Option(_))),
                "{st:?}"
            );
        }
    }
}
