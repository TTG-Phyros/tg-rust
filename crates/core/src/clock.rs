// SPDX-License-Identifier: GPL-2.0-only
//! Horloge monotone commune à la capture audio et à la calibration NTP.
//!
//! Les deux crates doivent horodater dans la même base de temps : le nombre
//! de secondes écoulées depuis la première utilisation de cette horloge dans
//! le processus (`std::time::Instant`, qui ne recule jamais et ne suit pas
//! les réglages de l'heure système).
//!
//! ```
//! let a = tg_core::clock::mono_now_s();
//! let b = tg_core::clock::mono_now_s();
//! assert!(b >= a);
//! ```

use std::sync::OnceLock;
use std::time::Instant;

static EPOCH: OnceLock<Instant> = OnceLock::new();

/// Secondes écoulées (horloge monotone) depuis l'origine commune.
pub fn mono_now_s() -> f64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Convertit un `Instant` dans la base de temps commune, en secondes
/// (négatif s'il précède l'origine).
pub fn instant_to_mono_s(t: Instant) -> f64 {
    let epoch = *EPOCH.get_or_init(Instant::now);
    if t >= epoch {
        (t - epoch).as_secs_f64()
    } else {
        -(epoch - t).as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotone_et_coherente() {
        let a = mono_now_s();
        let i = Instant::now();
        let b = instant_to_mono_s(i);
        assert!(b >= a);
        assert!(mono_now_s() >= b);
        let avant = instant_to_mono_s(*EPOCH.get().unwrap() - std::time::Duration::from_secs(1));
        assert!((avant + 1.0).abs() < 1e-9);
    }
}
