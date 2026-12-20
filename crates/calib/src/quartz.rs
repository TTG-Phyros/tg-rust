// SPDX-License-Identifier: GPL-2.0-only
//! Calibration par montre à quartz : ré-exporte [`tg_core::quartz`] et
//! convertit son résultat en [`CalibrationRecord`].
//!
//! ```
//! use tg_calib::quartz::{record_from_quartz, QuartzState, QuartzStatus};
//! let st = QuartzStatus {
//!     signal: 4, percent: 100, state: QuartzState::Done,
//!     result_s_per_day: Some(0.864), uncertainty_s_per_day: Some(0.0432),
//! };
//! let rec = record_from_quartz(&st, "Micro USB", 44100, 1_800_000_000).unwrap();
//! assert!((rec.ppm - 10.0).abs() < 1e-9);
//! assert!((rec.uncertainty_ppm - 1.0).abs() < 1e-9); // 2 × 0,5 ppm
//! ```

pub use tg_core::quartz::*;

use tg_core::results::s_per_day_to_ppm;

use crate::store::{CalibMethod, CalibrationRecord};

/// Enregistrement d'une calibration à quartz réussie (`None` sinon).
///
/// L'incertitude de tg est une erreur-type (1σ) ; elle est doublée pour
/// suivre la convention du stockage (95 %, 2σ). `sample_rate` en Hz,
/// `now_unix` en secondes Unix.
pub fn record_from_quartz(
    status: &QuartzStatus,
    device: &str,
    sample_rate: u32,
    now_unix: i64,
) -> Option<CalibrationRecord> {
    let ppm = status.result_ppm()?;
    let uncertainty_ppm = 2.0 * s_per_day_to_ppm(status.uncertainty_s_per_day?);
    (ppm.is_finite() && uncertainty_ppm.is_finite() && sample_rate > 0).then(|| CalibrationRecord {
        device: device.to_string(),
        sample_rate,
        ppm,
        uncertainty_ppm,
        date_unix: now_unix,
        method: CalibMethod::Quartz,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn statut(state: QuartzState, res: Option<f64>, inc: Option<f64>) -> QuartzStatus {
        QuartzStatus {
            signal: 4,
            percent: 100,
            state,
            result_s_per_day: res,
            uncertainty_s_per_day: inc,
        }
    }

    #[test]
    fn calibration_reussie() {
        let st = statut(QuartzState::Done, Some(-1.728), Some(0.0864));
        let r = record_from_quartz(&st, "carte", 48000, 42).unwrap();
        assert!((r.ppm + 20.0).abs() < 1e-9);
        assert!((r.uncertainty_ppm - 2.0).abs() < 1e-9);
        assert_eq!(r.method, CalibMethod::Quartz);
        assert_eq!(
            (r.device.as_str(), r.sample_rate, r.date_unix),
            ("carte", 48000, 42)
        );
    }

    #[test]
    fn pas_d_enregistrement_sinon() {
        let cas = [
            statut(QuartzState::Acquiring, None, None),
            statut(QuartzState::Failed, Some(1.0), Some(0.5)),
            statut(QuartzState::Done, Some(1.0), None),
            statut(QuartzState::Done, Some(f64::NAN), Some(0.01)),
            statut(QuartzState::Done, Some(1.0), Some(f64::INFINITY)),
        ];
        for st in cas {
            assert_eq!(record_from_quartz(&st, "c", 44100, 0), None, "{st:?}");
        }
        let ok = statut(QuartzState::Done, Some(1.0), Some(0.01));
        assert_eq!(record_from_quartz(&ok, "c", 0, 0), None);
        assert_eq!(CAL_DATA_SIZE, 900);
    }
}
