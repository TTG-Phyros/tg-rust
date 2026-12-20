// SPDX-License-Identifier: GPL-2.0-only
//! Régressions linéaires `y = ordonnée + pente · x` (moindres carrés
//! ordinaires et pondérés), calculées sur des écarts à la moyenne pour
//! rester précises avec de grandes valeurs (trames cumulées, secondes).
//!
//! ```
//! use tg_calib::regression::{linear_fit, weighted_fit};
//! let x = [0.0, 1.0, 2.0, 3.0];
//! let y = [1.0, 3.0, 5.0, 7.0];
//! let fit = linear_fit(&x, &y).unwrap();
//! assert!((fit.slope - 2.0).abs() < 1e-12);
//! assert!((fit.predict(10.0) - 21.0).abs() < 1e-9);
//! let w = weighted_fit(&x, &y, &[0.1; 4]).unwrap();
//! assert!((w.slope_se - 0.1 / 5f64.sqrt()).abs() < 1e-12);
//! ```

/// Résultat d'un ajustement linéaire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    /// Pente (unité de y par unité de x).
    pub slope: f64,
    /// Ordonnée à l'origine (unité de y).
    pub intercept: f64,
    /// Erreur-type (1σ) de la pente (unité de y par unité de x).
    pub slope_se: f64,
    /// Nombre de points.
    pub n: usize,
    /// Moyenne quadratique des résidus, non pondérée (unité de y).
    pub rms_residual: f64,
}

impl Fit {
    /// Valeur ajustée en `x`.
    pub fn predict(&self, x: f64) -> f64 {
        self.intercept + self.slope * x
    }
}

/// Moindres carrés ordinaires. L'erreur-type de la pente vient des résidus
/// (`√(Σr² / (n − 2) / Σ(x − x̄)²)`).
///
/// Rend `None` si les longueurs diffèrent, s'il y a moins de 3 points, si
/// une valeur n'est pas finie ou si tous les `x` sont égaux.
pub fn linear_fit(x: &[f64], y: &[f64]) -> Option<Fit> {
    fit(x, y, &vec![1.0; x.len()], false)
}

/// Moindres carrés pondérés par `1/σ²`, où `sigma` est l'incertitude (1σ,
/// unité de y) de chaque point.
///
/// L'erreur-type de la pente vaut `√(1 / Σw(x − x̄)²)` multipliée par le
/// facteur de Birge `max(1, √(χ² / (n − 2)))` : si les points s'écartent plus
/// que leurs incertitudes ne le prévoient, l'incertitude est agrandie
/// d'autant ; jamais réduite.
///
/// Rend `None` dans les mêmes cas que [`linear_fit`], ou si un `σ` n'est pas
/// fini et strictement positif.
pub fn weighted_fit(x: &[f64], y: &[f64], sigma: &[f64]) -> Option<Fit> {
    if sigma.len() != x.len() || sigma.iter().any(|s| !(s.is_finite() && *s > 0.0)) {
        return None;
    }
    fit(x, y, sigma, true)
}

fn fit(x: &[f64], y: &[f64], sigma: &[f64], a_priori: bool) -> Option<Fit> {
    let n = x.len();
    if n < 3 || y.len() != n || x.iter().chain(y).any(|v| !v.is_finite()) {
        return None;
    }
    if x.iter().all(|&v| v == x[0]) {
        return None;
    }
    let w: Vec<f64> = sigma.iter().map(|s| 1.0 / (s * s)).collect();
    let sw: f64 = w.iter().sum();
    let xm = x.iter().zip(&w).map(|(x, w)| x * w).sum::<f64>() / sw;
    let ym = y.iter().zip(&w).map(|(y, w)| y * w).sum::<f64>() / sw;
    let (mut sxx, mut sxy) = (0.0, 0.0);
    for i in 0..n {
        let dx = x[i] - xm;
        sxx += w[i] * dx * dx;
        sxy += w[i] * dx * (y[i] - ym);
    }
    if sxx <= 0.0 || !sxx.is_finite() {
        return None;
    }
    let slope = sxy / sxx;
    let intercept = ym - slope * xm;
    let (mut chi2, mut rss) = (0.0, 0.0);
    for i in 0..n {
        let r = y[i] - intercept - slope * x[i];
        rss += r * r;
        chi2 += w[i] * r * r;
    }
    let dof = (n - 2) as f64;
    let slope_se = if a_priori {
        (1.0 / sxx).sqrt() * (chi2 / dof).sqrt().max(1.0)
    } else {
        (chi2 / dof / sxx).sqrt()
    };
    let out = Fit {
        slope,
        intercept,
        slope_se,
        n,
        rms_residual: (rss / n as f64).sqrt(),
    };
    [out.slope, out.intercept, out.slope_se, out.rms_residual]
        .iter()
        .all(|v| v.is_finite())
        .then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::synth::Rng;

    #[test]
    fn droite_exacte() {
        // Préparation
        let x: Vec<f64> = (0..10).map(|i| 1e6 + i as f64).collect();
        let y: Vec<f64> = x.iter().map(|x| 3.0 * x - 2.0).collect();
        // Action
        let f = linear_fit(&x, &y).unwrap();
        // Assertion
        assert!((f.slope - 3.0).abs() < 1e-9);
        assert!((f.intercept + 2.0).abs() < 1e-3);
        assert!(f.slope_se < 1e-9);
        assert!(f.rms_residual < 1e-6);
        assert_eq!(f.n, 10);
    }

    #[test]
    fn bruit_couvert_par_l_erreur_type() {
        // Préparation : pente 0,5, bruit σ = 1
        let mut rng = Rng::new(7);
        let x: Vec<f64> = (0..200).map(|i| i as f64).collect();
        let y: Vec<f64> = x.iter().map(|x| 0.5 * x + rng.normal()).collect();
        // Action
        let f = linear_fit(&x, &y).unwrap();
        let w = weighted_fit(&x, &y, &vec![1.0; 200]).unwrap();
        // Assertion : erreur-type théorique 1/√Σdx² = 1/√666 650 ≈ 1,22e-3
        assert!((f.slope - 0.5).abs() < 3.0 * f.slope_se, "{f:?}");
        assert!((f.slope_se - 1.225e-3).abs() < 2e-4, "{f:?}");
        assert!((f.rms_residual - 1.0).abs() < 0.15);
        assert!((w.slope - f.slope).abs() < 1e-12);
        assert!(w.slope_se >= (1.0f64 / 666_650.0).sqrt() - 1e-15);
    }

    #[test]
    fn birge_agrandit_l_incertitude() {
        // Préparation : σ annoncés 10 fois trop petits
        let mut rng = Rng::new(3);
        let x: Vec<f64> = (0..50).map(|i| i as f64).collect();
        let y: Vec<f64> = x.iter().map(|x| x + rng.normal()).collect();
        // Action
        let a_priori = (1.0
            / x.iter()
                .map(|x| (x - 24.5) * (x - 24.5) / 0.01)
                .sum::<f64>())
        .sqrt();
        let w = weighted_fit(&x, &y, &[0.1; 50]).unwrap();
        // Assertion
        assert!(w.slope_se > 5.0 * a_priori);
    }

    #[test]
    fn ponderation_privilegie_les_points_precis() {
        // Préparation : un point aberrant très incertain
        let x = [0.0, 1.0, 2.0, 3.0];
        let y = [0.0, 1.0, 2.0, 30.0];
        // Action
        let w = weighted_fit(&x, &y, &[0.01, 0.01, 0.01, 1e3]).unwrap();
        // Assertion
        assert!((w.slope - 1.0).abs() < 1e-3);
    }

    #[test]
    fn cas_degeneres() {
        // Moins de 3 points
        assert_eq!(linear_fit(&[], &[]), None);
        assert_eq!(linear_fit(&[1.0, 2.0], &[1.0, 2.0]), None);
        // Longueurs différentes
        assert_eq!(linear_fit(&[1.0, 2.0, 3.0], &[1.0, 2.0]), None);
        // x constants
        assert_eq!(linear_fit(&[2.0; 4], &[1.0, 2.0, 3.0, 4.0]), None);
        // NaN, infini
        assert_eq!(linear_fit(&[1.0, f64::NAN, 3.0], &[1.0, 2.0, 3.0]), None);
        assert_eq!(
            linear_fit(&[1.0, 2.0, 3.0], &[1.0, f64::INFINITY, 3.0]),
            None
        );
        // σ invalides
        let x = [1.0, 2.0, 3.0];
        assert_eq!(weighted_fit(&x, &x, &[1.0, 0.0, 1.0]), None);
        assert_eq!(weighted_fit(&x, &x, &[1.0, -1.0, 1.0]), None);
        assert_eq!(weighted_fit(&x, &x, &[1.0, f64::NAN, 1.0]), None);
        assert_eq!(weighted_fit(&x, &x, &[1.0, 1.0]), None);
        // σ minuscule : poids infini
        assert_eq!(weighted_fit(&x, &x, &[1e-300, 1.0, 1.0]), None);
        // Valeurs énormes : débordement
        assert_eq!(
            linear_fit(&[0.0, 1e300, -1e300], &[1e300, -1e300, 1e300]),
            None
        );
    }
}
