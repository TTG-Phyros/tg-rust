// SPDX-License-Identifier: GPL-2.0-only
//! Filtres biquad Butterworth d'ordre 2 (passe-haut et passe-bas).
//!
//! Port de `make_hp()`, `make_lp()` et `run_filter()` de `legacy/src/algo.c`.
//! Les coefficients sont calculés par transformation bilinéaire, et le filtre
//! est appliqué en forme directe II transposée, en `f64`, avec un état remis à
//! zéro à chaque appel (comme tg).
//!
//! ```
//! use tg_core::filter::Biquad;
//! // passe-haut à 3000 Hz pour un signal échantillonné à 44 100 Hz
//! let hp = Biquad::high_pass(3000.0 / 44100.0);
//! let mut x = vec![1.0_f32; 64];
//! hp.run(&mut x);
//! assert!(x[63].abs() < 1e-3); // la composante continue est éliminée
//! ```

/// Coefficients d'un filtre biquad (notation de tg : `a` au numérateur,
/// `b` au dénominateur).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Biquad {
    /// Coefficient a0 du numérateur.
    pub a0: f64,
    /// Coefficient a1 du numérateur.
    pub a1: f64,
    /// Coefficient a2 du numérateur.
    pub a2: f64,
    /// Coefficient b1 du dénominateur.
    pub b1: f64,
    /// Coefficient b2 du dénominateur.
    pub b2: f64,
}

impl Biquad {
    /// Passe-haut Butterworth d'ordre 2.
    ///
    /// `freq` est la fréquence de coupure **normalisée** (coupure en Hz divisée
    /// par la fréquence d'échantillonnage en Hz), dans ]0 ; 0,5[.
    /// cf. `legacy/src/algo.c`, `make_hp()`.
    pub fn high_pass(freq: f64) -> Self {
        let k = (std::f64::consts::PI * freq).tan();
        let norm = 1.0 / (1.0 + k * std::f64::consts::SQRT_2 + k * k);
        let a0 = norm;
        Biquad {
            a0,
            a1: -2.0 * a0,
            a2: a0,
            b1: 2.0 * (k * k - 1.0) * norm,
            b2: (1.0 - k * std::f64::consts::SQRT_2 + k * k) * norm,
        }
    }

    /// Passe-bas Butterworth d'ordre 2 (même convention que
    /// [`Biquad::high_pass`]). cf. `legacy/src/algo.c`, `make_lp()`.
    pub fn low_pass(freq: f64) -> Self {
        let k = (std::f64::consts::PI * freq).tan();
        let norm = 1.0 / (1.0 + k * std::f64::consts::SQRT_2 + k * k);
        let a0 = k * k * norm;
        Biquad {
            a0,
            a1: 2.0 * a0,
            a2: a0,
            b1: 2.0 * (k * k - 1.0) * norm,
            b2: (1.0 - k * std::f64::consts::SQRT_2 + k * k) * norm,
        }
    }

    /// Filtre `buf` sur place, état initial nul. cf. `run_filter()`.
    pub fn run(&self, buf: &mut [f32]) {
        let (mut z1, mut z2) = (0.0f64, 0.0f64);
        for v in buf.iter_mut() {
            let input = *v as f64;
            let out = input * self.a0 + z1;
            z1 = input * self.a1 + z2 - self.b1 * out;
            z2 = input * self.a2 - self.b2 * out;
            *v = out as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f64, sr: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / sr).sin() as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    #[test]
    fn passe_haut_coupe_les_basses() {
        // Préparation
        let hp = Biquad::high_pass(3000.0 / 44100.0);
        let mut bas = sine(200.0, 44100.0, 44100);
        let mut haut = sine(10000.0, 44100.0, 44100);
        // Action
        hp.run(&mut bas);
        hp.run(&mut haut);
        // Assertion
        assert!(rms(&bas[4410..]) < 0.01);
        assert!(rms(&haut[4410..]) > 0.65);
    }

    #[test]
    fn passe_bas_coupe_les_aigus() {
        let lp = Biquad::low_pass(3000.0 / 44100.0);
        let mut bas = sine(200.0, 44100.0, 44100);
        let mut haut = sine(15000.0, 44100.0, 44100);
        lp.run(&mut bas);
        lp.run(&mut haut);
        assert!(rms(&bas[4410..]) > 0.69);
        assert!(rms(&haut[4410..]) < 0.02);
    }

    #[test]
    fn gain_a_la_coupure_est_moins_3_db() {
        let lp = Biquad::low_pass(3000.0 / 48000.0);
        let mut x = sine(3000.0, 48000.0, 48000);
        lp.run(&mut x);
        let g = rms(&x[4800..]) / (0.5f64).sqrt();
        assert!(
            (g - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.01,
            "gain {g}"
        );
    }

    #[test]
    fn tampon_vide_ne_fait_rien() {
        let mut x: Vec<f32> = vec![];
        Biquad::low_pass(0.1).run(&mut x);
        assert!(x.is_empty());
    }

    #[test]
    fn coefficients_identiques_a_tg() {
        // valeurs de référence calculées avec les formules C de make_hp()
        let hp = Biquad::high_pass(0.25);
        // K = tan(pi/4) = 1 ; norm = 1/(2+sqrt2)
        let norm = 1.0 / (2.0 + 2f64.sqrt());
        assert!((hp.a0 - norm).abs() < 1e-12);
        assert!((hp.a1 + 2.0 * norm).abs() < 1e-12);
        assert!(hp.b1.abs() < 1e-12);
        assert!((hp.b2 - (2.0 - 2f64.sqrt()) * norm).abs() < 1e-12);
    }

    #[test]
    fn nan_se_propage_sans_panique() {
        let mut x = vec![f32::NAN, 1.0, 2.0];
        Biquad::high_pass(0.1).run(&mut x);
        assert!(x[0].is_nan());
    }
}
