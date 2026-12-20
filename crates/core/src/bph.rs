// SPDX-License-Identifier: GPL-2.0-only
//! Cadences (BPH) : préréglages de tg, bornes et détection du plus proche.
//!
//! cf. `legacy/src/tg.h` (`PRESET_BPH`, `MIN_BPH`, `MAX_BPH`, `DEFAULT_BPH`)
//! et `legacy/src/computer.c`, `guess_bph()`.
//!
//! ```
//! use tg_core::bph::{guess_bph, nominal_period_s};
//! assert_eq!(guess_bph(1.0 / 3.0), 21600);
//! assert!((nominal_period_s(28800) - 0.25).abs() < 1e-12);
//! ```

/// Cadences proposées par tg, en battements par heure.
pub const PRESET_BPH: [u32; 11] = [
    12000, 14400, 17280, 18000, 19800, 21600, 25200, 28800, 36000, 43200, 72000,
];
/// Cadence minimale acceptée (bph).
pub const MIN_BPH: u32 = 12000;
/// Cadence maximale acceptée (bph).
pub const MAX_BPH: u32 = 72000;
/// Cadence affichée par défaut sans signal (bph).
pub const DEFAULT_BPH: u32 = 21600;

/// Vrai si `bph` est dans [`MIN_BPH`, `MAX_BPH`].
pub fn is_valid_bph(bph: u32) -> bool {
    (MIN_BPH..=MAX_BPH).contains(&bph)
}

/// Durée nominale de deux battements, en secondes (`7200/bph`).
/// Renvoie l'infini si `bph` vaut 0.
pub fn nominal_period_s(bph: u32) -> f64 {
    7200.0 / bph as f64
}

/// Préréglage le plus proche de la cadence correspondant à une période
/// (deux battements) de `period_s` secondes. cf. `guess_bph()`.
///
/// Comme dans tg, l'écart initial est la cadence elle-même : une période
/// nulle, négative ou non finie donne le premier préréglage (12 000 bph).
pub fn guess_bph(period_s: f64) -> u32 {
    let bph = 7200.0 / period_s;
    let mut min = bph;
    let mut ret = 0;
    for (i, &p) in PRESET_BPH.iter().enumerate() {
        let diff = (bph - p as f64).abs();
        if diff < min {
            min = diff;
            ret = i;
        }
    }
    PRESET_BPH[ret]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devine_chaque_preset() {
        for &b in &PRESET_BPH {
            assert_eq!(guess_bph(7200.0 / b as f64), b);
            assert_eq!(guess_bph(7200.0 / (b as f64 * 1.005)), b);
        }
    }

    #[test]
    fn devine_cas_limites() {
        assert_eq!(guess_bph(f64::NAN), 12000);
        assert_eq!(guess_bph(0.0), 12000);
        assert_eq!(guess_bph(-1.0), 12000);
        assert_eq!(guess_bph(1000.0), 12000);
        assert_eq!(guess_bph(1e-6), 72000);
    }

    #[test]
    fn bornes() {
        assert!(is_valid_bph(12000));
        assert!(is_valid_bph(72000));
        assert!(!is_valid_bph(11999));
        assert!(!is_valid_bph(72001));
        assert!(nominal_period_s(0).is_infinite());
    }
}
