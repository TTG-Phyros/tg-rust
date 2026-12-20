// SPDX-License-Identifier: GPL-2.0-only
//! # tg-audio
//!
//! Capture audio du timegrapher (cpal), portée de `legacy/src/audio.c`
//! (`start_portaudio()`, `paudio_callback()`), avec en plus :
//! - le choix du périphérique d'entrée par son nom ([`devices`]) ;
//! - l'horodatage de chaque bloc dans la base monotone commune
//!   (`tg_core::clock`) et la détection des pertes ([`timing`]) ;
//! - la mesure du niveau et le diagnostic de la prise de son ([`level`]).
//!
//! Unités : fréquences en Hz, durées et instants en s, niveaux en dBFS,
//! positions en trames (une trame = un échantillon par canal).
//!
//! ```
//! use tg_audio::level::{assess, LevelMeter, SignalQuality};
//! use tg_core::synth::{generate, SynthParams};
//!
//! // 2 s de tics synthétiques, comme le rendrait Capture::drain()
//! let p = SynthParams { duration_s: 2.0, ..SynthParams::default() };
//! let mut m = LevelMeter::for_channels(1);
//! m.push(&generate(&p).unwrap());
//! assert_eq!(assess(&m.stats()), SignalQuality::Ok);
//! ```

pub mod capture;
pub mod devices;
pub mod error;
pub mod level;
pub mod timing;

/// Verrou des tests qui interrogent le vrai pilote audio, pour qu'ils ne
/// l'énumèrent pas depuis plusieurs threads à la fois : un plantage
/// (violation d'accès) a été observé ainsi sur une machine de CI Windows
/// sans carte son.
#[cfg(test)]
pub(crate) fn verrou_pilote() -> std::sync::MutexGuard<'static, ()> {
    static VERROU: std::sync::Mutex<()> = std::sync::Mutex::new(());
    VERROU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub use capture::{Capture, CaptureConfig, CaptureData};
pub use devices::{default_input_device_name, list_input_devices, DeviceInfo};
pub use error::AudioError;
pub use level::{assess, LevelMeter, LevelStats, SignalQuality};
pub use timing::{BlockStamp, GapDetector, IntegrityEvent};
