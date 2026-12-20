// SPDX-License-Identifier: GPL-2.0-only
//! Outils statistiques de tg : maximum, sélection rapide, moyenne tronquée.
//!
//! Port de `vmax()`, `pivot()`, `quickselect()`, `mean_less_greatest()`,
//! `mean_less_two_greatest()` et `tmean()` de `legacy/src/algo.c`.
//!
//! ```
//! use tg_core::stats::{quickselect, tmean};
//! let mut v = vec![1.0, 5.0, 3.0, 4.0, 2.0];
//! quickselect(&mut v, 2);
//! assert_eq!(v[2], 3.0); // ordre décroissant : 5, 4 | 3 | ...
//! let mut w = vec![1.0, 1.0, 1.0, 100.0];
//! assert_eq!(tmean(&mut w), 1.0); // la plus grande valeur est exclue
//! ```

/// Maximum de `v[a..b]` et indice du premier maximum.
///
/// Comme `vmax()` de tg, la recherche part de `v[a]` ; si `a >= b`, le
/// résultat est `v[a]`. Renvoie `None` si `a` est hors du tableau.
pub fn vmax(v: &[f32], a: usize, b: usize) -> Option<(f32, usize)> {
    let mut max = *v.get(a)?;
    let mut i_max = a;
    let end = b.min(v.len());
    for (i, &x) in v.iter().enumerate().take(end).skip(a + 1) {
        if x > max {
            max = x;
            i_max = i;
        }
    }
    Some((max, i_max))
}

fn pivot(x: &[f32], l: usize, r: usize) -> usize {
    let m = (l + r) / 2;
    if x[l] < x[r] {
        if x[m] <= x[l] {
            return l;
        }
        if x[m] >= x[r] {
            return r;
        }
        m
    } else {
        if x[m] <= x[r] {
            return r;
        }
        if x[m] >= x[l] {
            return l;
        }
        m
    }
}

/// Partitionne `x` en ordre **décroissant** autour du rang `k` :
/// `x[0..k] >= x[k] >= x[k+1..]`. Les deux parties ne sont pas triées.
///
/// Port fidèle de `quickselect()` (pivot médiane de trois). Ne fait rien si
/// `x` est vide ou si `k` est hors du tableau. Les NaN ne bloquent pas
/// l'algorithme mais donnent un ordre non spécifié.
pub fn quickselect(x: &mut [f32], k: usize) {
    let n = x.len();
    if n == 0 || k >= n {
        return;
    }
    let (mut l, mut r) = (0usize, n - 1);
    loop {
        if l == r {
            return;
        }
        if r - l == 1 {
            if x[l] < x[r] {
                x.swap(l, r);
            }
            return;
        }
        let p0 = pivot(x, l, r);
        let pv = x[p0];
        x[p0] = x[r];
        let mut p = l;
        for i in l..r {
            if x[i] > pv {
                x.swap(i, p);
                p += 1;
            }
        }
        x[r] = x[p];
        x[p] = pv;
        if k == p {
            return;
        }
        if k < p {
            // p > k >= l, donc p >= 1
            r = p - 1;
        } else {
            l = p + 1;
        }
    }
}

/// Moyenne sans la plus grande valeur (`mean_less_greatest()`).
fn mean_less_greatest(x: &[f32]) -> f32 {
    let mut greatest = x[0];
    let mut sum = x[0];
    for &v in &x[1..] {
        sum += v;
        if v > greatest {
            greatest = v;
        }
    }
    (sum - greatest) / (x.len() as f32 - 1.0)
}

/// Moyenne sans les deux plus grandes valeurs (`mean_less_two_greatest()`).
/// Comme dans tg, le second maximum part de `FLT_MIN` (plus petit flottant
/// positif), et non de `x[0]` (cf. DECISIONS.md, D-02).
fn mean_less_two_greatest(x: &[f32]) -> f32 {
    let mut sum = x[0];
    let mut g = [x[0], f32::MIN_POSITIVE];
    for &v in &x[1..] {
        sum += v;
        if v > g[0] {
            g[1] = g[0];
            g[0] = v;
        } else if v > g[1] {
            g[1] = v;
        }
    }
    (sum - g[0] - g[1]) / (x.len() as f32 - 2.0)
}

/// Moyenne des quatre quintiles inférieurs (les 20 % de valeurs les plus
/// grandes sont exclues). Peut réordonner `x`. cf. `tmean()`.
///
/// Renvoie 0 pour un tableau vide et la valeur elle-même pour un seul
/// élément (tg diviserait par zéro dans ce cas).
pub fn tmean(x: &mut [f32]) -> f32 {
    let n = x.len();
    match n {
        0 => 0.0,
        1 => x[0],
        2..=5 => mean_less_greatest(x),
        6..=10 => mean_less_two_greatest(x),
        _ => {
            let k = n.div_ceil(5).min(n - 1); // (n+4)/5 de tg
            quickselect(x, k);
            let sum: f64 = x[k..].iter().map(|&v| v as f64).sum();
            (sum / (n - k) as f64) as f32
        }
    }
}

/// Médiane (au sens de tg : élément de rang `n/2` en ordre décroissant) d'une
/// copie de `x`. Renvoie `None` si `x` est vide.
pub fn median_desc(x: &[f32]) -> Option<f32> {
    if x.is_empty() {
        return None;
    }
    let mut v = x.to_vec();
    let k = v.len() / 2;
    quickselect(&mut v, k);
    Some(v[k])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vmax_trouve_le_premier_maximum() {
        let v = [1.0, 3.0, 2.0, 3.0];
        assert_eq!(vmax(&v, 0, 4), Some((3.0, 1)));
        assert_eq!(vmax(&v, 2, 4), Some((3.0, 3)));
    }

    #[test]
    fn vmax_intervalle_vide_rend_le_premier() {
        let v = [1.0, 3.0];
        assert_eq!(vmax(&v, 1, 1), Some((3.0, 1)));
        assert_eq!(vmax(&v, 5, 6), None);
        assert_eq!(vmax(&[], 0, 1), None);
    }

    #[test]
    fn vmax_borne_haute_au_dela_du_tableau() {
        let v = [1.0, 2.0];
        assert_eq!(vmax(&v, 0, 100), Some((2.0, 1)));
    }

    #[test]
    fn quickselect_partitionne_en_decroissant() {
        let base: Vec<f32> = (0..101).map(|i| ((i * 37) % 101) as f32).collect();
        for k in [0, 1, 50, 99, 100] {
            let mut v = base.clone();
            quickselect(&mut v, k);
            let pk = v[k];
            assert_eq!(pk, (100 - k) as f32);
            assert!(v[..k].iter().all(|&x| x >= pk));
            assert!(v[k + 1..].iter().all(|&x| x <= pk));
        }
    }

    #[test]
    fn quickselect_cas_limites() {
        let mut vide: Vec<f32> = vec![];
        quickselect(&mut vide, 0);
        let mut un = vec![4.0];
        quickselect(&mut un, 0);
        assert_eq!(un, vec![4.0]);
        let mut deux = vec![1.0, 2.0];
        quickselect(&mut deux, 1);
        assert_eq!(deux, vec![2.0, 1.0]);
        let mut hors = vec![1.0, 2.0];
        quickselect(&mut hors, 5);
        assert_eq!(hors, vec![1.0, 2.0]);
        let mut egaux = vec![3.0; 17];
        quickselect(&mut egaux, 8);
        assert_eq!(egaux[8], 3.0);
    }

    #[test]
    fn quickselect_avec_nan_termine() {
        let mut v = vec![1.0, f32::NAN, 3.0, f32::NAN, 2.0];
        quickselect(&mut v, 2);
        assert_eq!(v.len(), 5);
    }

    #[test]
    fn tmean_petites_listes() {
        assert_eq!(tmean(&mut []), 0.0);
        assert_eq!(tmean(&mut [7.0]), 7.0);
        assert_eq!(tmean(&mut [1.0, 9.0]), 1.0);
        // 6..=10 : deux plus grandes exclues
        assert_eq!(tmean(&mut [1.0, 1.0, 1.0, 1.0, 50.0, 60.0]), 1.0);
    }

    #[test]
    fn tmean_particularite_flt_min() {
        // toutes les valeurs négatives : le second maximum reste FLT_MIN (tg)
        let mut v = [-1.0f32; 6];
        let attendu = (-6.0 - (-1.0) - f32::MIN_POSITIVE) / 4.0;
        assert_eq!(tmean(&mut v), attendu);
    }

    #[test]
    fn tmean_grandes_listes_exclut_le_quintile_superieur() {
        let mut v: Vec<f32> = (1..=100).map(|i| i as f32).collect();
        // k = 20 valeurs exclues (81..100) ; moyenne de 1..80 = 40,5
        assert!((tmean(&mut v) - 40.5).abs() < 1e-5);
    }

    #[test]
    fn median_desc_fonctionne() {
        assert_eq!(median_desc(&[]), None);
        assert_eq!(median_desc(&[3.0, 1.0, 2.0]), Some(2.0));
    }
}
