// SPDX-License-Identifier: GPL-2.0-only
//! # tg-calib
//!
//! Calibration de l'erreur du quartz de la carte son, en ppm
//! (1 ppm = 0,0864 s/j) :
//! - **sans montre**, par NTP : on compte les trames reçues pendant ~1 h
//!   et on les compare au temps de référence ([`NtpCalibration`],
//!   [`SntpClient`], repli [`SystemClockSource`] si l'OS est synchronisé) ;
//! - **avec une montre à quartz**, méthode de tg ([`quartz`]).
//!
//! Les résultats sont conservés par périphérique et fréquence
//! ([`CalibrationStore`]).
//!
//! ```
//! use tg_calib::{best_of_burst, AudioStamp, CalibError, NtpCalibConfig, NtpCalibration,
//!                NtpSample, TimeSource};
//!
//! /// Fausse référence : l'horloge monotone est exacte.
//! struct Reference { mono: f64 }
//! impl TimeSource for Reference {
//!     fn query(&mut self) -> Result<NtpSample, CalibError> {
//!         Ok(NtpSample { server: "réf".into(), mono_s: self.mono, offset_s: 0.0, delay_s: 0.005 })
//!     }
//!     fn label(&self) -> String { "réf".into() }
//! }
//!
//! let mut cal = NtpCalibration::new(NtpCalibConfig { nominal_rate: 48000, ..Default::default() });
//! let mut src = Reference { mono: 0.0 };
//! for k in 0..=2400u64 {
//!     let t = k as f64; // carte à −50 ppm
//!     cal.on_audio(&[AudioStamp { frames_total: (48000.0 * (1.0 - 50e-6) * t) as u64, mono_s: t }]);
//!     if cal.needs_burst(t) {
//!         src.mono = t;
//!         cal.on_ntp(best_of_burst(&mut src, cal.config().burst_size).unwrap());
//!     }
//! }
//! let e = cal.estimate().unwrap();
//! assert!((e.ppm + 50.0).abs() <= e.uncertainty_ppm);
//! ```

mod error;
pub mod os_sync;
pub mod quartz;
pub mod regression;
pub mod session;
pub mod sntp;
pub mod store;

pub use error::CalibError;
pub use os_sync::{os_clock_sync, parse_timedatectl, parse_w32tm, OsSync};
pub use session::{AudioStamp, Estimate, NtpCalibConfig, NtpCalibration, SessionState};
pub use sntp::{best_of_burst, NtpSample, SntpClient, SystemClockSource, TimeSource};
pub use store::{CalibMethod, CalibrationRecord, CalibrationStore};
