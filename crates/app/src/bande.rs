// SPDX-License-Identifier: GPL-2.0-only
//! Géométrie de la bande papier, indépendante du dessin.
//!
//! Port de `paperstrip_draw_event()`, `shift_trace()` et
//! `handle_center_trace()` (`legacy/src/output_panel.c`). Chaque battement
//! devient un point : une ligne par battement (le plus récent en haut), la
//! colonne étant la position du battement dans une fenêtre de
//! `balayage/zoom` échantillons. Une montre à l'heure trace des droites
//! verticales ; une montre qui avance ou retarde trace des droites
//! inclinées, de pente égale à la marche.
//!
//! ```
//! use tg_app::bande::{Bande, Point};
//! // 21 600 bph à 44 100 Hz : un battement = 7 350 échantillons
//! let b = Bande::mesure(44100.0, 21600, 0.0);
//! let pts = b.points(&[7350, 14700, 22050], 22050, 0.0, 100);
//! assert_eq!(pts.len(), 3);
//! assert!(pts.iter().all(|p| (p.x - pts[0].x).abs() < 1e-9));
//! ```

/// Zoom de la bande en mesure (`PAPERSTRIP_ZOOM`).
pub const ZOOM_MESURE: f64 = 10.0;
/// Zoom de la bande en calibration (`PAPERSTRIP_ZOOM_CAL`).
pub const ZOOM_CALIBRATION: f64 = 100.0;
/// Marge de la bande (`PAPERSTRIP_MARGIN`).
pub const MARGE: f64 = 0.2;

/// Paramètres d'une bande papier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bande {
    /// Échantillons par ligne (un battement, ou une seconde en calibration).
    pub balayage: f64,
    /// Facteur de zoom (largeur affichée = balayage/zoom).
    pub zoom: f64,
    /// Pente attendue des traces, en fraction de largeur par ligne
    /// (`None` : pas de lignes de pente).
    pub pente: Option<f64>,
    /// Fréquence d'échantillonnage, en Hz.
    pub frequence: f64,
}

/// Un point de la bande : `x` dans [0, 1[ (fraction de la largeur utile),
/// `ligne` = numéro de ligne depuis le haut (0 = le plus récent).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Abscisse relative, dans [0, 1[.
    pub x: f64,
    /// Ligne (0 en haut).
    pub ligne: usize,
}

impl Bande {
    /// Bande de mesure : une ligne par battement (`sample_rate·3600/bph`),
    /// pente = marche (s/j) convertie comme tg (`−marche·zoom/86400`).
    pub fn mesure(frequence: f64, bph: u32, marche_s_j: f64) -> Self {
        let bph = bph.max(1) as f64;
        let pente = -marche_s_j * ZOOM_MESURE / 86400.0;
        Bande {
            balayage: frequence * 3600.0 / bph,
            zoom: ZOOM_MESURE,
            pente: pente.is_finite().then_some(pente),
            frequence,
        }
    }

    /// Bande de calibration : une ligne par seconde, zoom 100, pente
    /// correspondant à la correction courante (en ppm).
    pub fn calibration(frequence: f64, cal_ppm: f64) -> Self {
        let pente = cal_ppm * 1e-6 * ZOOM_CALIBRATION;
        Bande {
            balayage: frequence,
            zoom: ZOOM_CALIBRATION,
            pente: pente.is_finite().then_some(pente),
            frequence,
        }
    }

    /// Largeur affichée, en échantillons (`balayage/zoom`).
    pub fn largeur(&self) -> f64 {
        self.balayage / self.zoom
    }

    /// Largeur affichée, en millisecondes (légende de l'échelle de tg).
    pub fn largeur_ms(&self) -> f64 {
        1000.0 * self.largeur() / self.frequence
    }

    /// Points à afficher : `evenements` (instants en échantillons, dans
    /// n'importe quel ordre), `maintenant` (échantillons), `centrage`
    /// (décalage, en échantillons), au plus `lignes` lignes. Les instants
    /// postérieurs à `maintenant` sont ignorés.
    pub fn points(
        &self,
        evenements: &[u64],
        maintenant: u64,
        centrage: f64,
        lignes: usize,
    ) -> Vec<Point> {
        let l = self.largeur();
        if !(l > 0.0 && self.balayage.is_finite()) {
            return Vec::new();
        }
        let now = self.balayage * (maintenant as f64 / self.balayage).ceil();
        let marge = self.balayage * MARGE / (2.0 * self.zoom);
        evenements
            .iter()
            .filter(|&&e| e <= maintenant)
            .filter_map(|&e| {
                let ev = now - e as f64 + centrage + marge;
                if ev < 0.0 {
                    return None;
                }
                let ligne = (ev / self.balayage).floor() as usize;
                (ligne < lignes).then_some(Point {
                    x: (ev % l) / l,
                    ligne,
                })
            })
            .collect()
    }

    /// Lignes horizontales : une toutes les 10 s ; `true` pour celles des
    /// minutes (rouges dans tg). Renvoie (ligne, est_minute).
    pub fn lignes_horaires(&self, lignes: usize) -> Vec<(usize, bool)> {
        let dix_s = self.frequence * 10.0 / self.balayage;
        if !(dix_s >= 1.0 && dix_s.is_finite()) {
            return Vec::new();
        }
        (0..)
            .map(|i| ((i as f64 * dix_s).round() as usize, i % 6 == 0))
            .take_while(|(l, _)| *l < lignes)
            .collect()
    }
}

/// Décalage de 10 % de la largeur vers la gauche (`gauche = true`) ou la
/// droite (boutons « < » et « > » de tg).
pub fn decaler(centrage: f64, largeur: f64, gauche: bool) -> f64 {
    if largeur.is_nan() || largeur <= 0.0 {
        return 0.0;
    }
    let f = if gauche { 1.1 } else { 0.9 };
    (centrage + largeur * f).rem_euclid(largeur)
}

/// Centrage qui place le dernier battement au milieu (bouton « Centrer »).
pub fn centrer(dernier: Option<u64>, largeur: f64) -> f64 {
    match dernier {
        Some(e) if largeur > 0.0 => (e as f64 + 0.5 * largeur).rem_euclid(largeur),
        _ => 0.0,
    }
}

/// Portion de la forme d'onde autour de `centre` (tic ou tac), de
/// `avant_ms` avant à `apres_ms` après, en points (temps en ms, valeur
/// normalisée par `max`). La forme d'onde couvre une période : les indices
/// sont pris modulo sa longueur. Équivalent de `draw_waveform()`
/// (`legacy/src/output_panel.c`, fenêtre de −25 à +10 ms).
pub fn fenetre_onde(
    onde: &[f32],
    centre: usize,
    frequence: f64,
    avant_ms: f64,
    apres_ms: f64,
    max: f64,
) -> Vec<[f64; 2]> {
    let n = onde.len() as i64;
    let positif = |x: f64| x > 0.0;
    let valides = positif(frequence) && positif(max) && avant_ms >= 0.0 && apres_ms >= 0.0;
    if n == 0 || !valides {
        return Vec::new();
    }
    let a = (avant_ms * frequence / 1000.0).round() as i64;
    let b = (apres_ms * frequence / 1000.0).round() as i64;
    (-a..=b)
        .map(|k| {
            let i = (centre as i64 + k).rem_euclid(n) as usize;
            [1000.0 * k as f64 / frequence, onde[i] as f64 / max]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn montre_a_l_heure_trace_verticale() {
        let b = Bande::mesure(48000.0, 28800, 0.0);
        assert_eq!(b.balayage, 6000.0);
        assert!((b.largeur_ms() - 12.5).abs() < 1e-9);
        let ev: Vec<u64> = (1..=50).map(|i| i * 6000 + 123).collect();
        let pts = b.points(&ev, 300_123, 0.0, 1000);
        assert_eq!(pts.len(), 50);
        assert!(pts.iter().all(|p| (p.x - pts[0].x).abs() < 1e-9));
        let lignes: Vec<usize> = pts.iter().map(|p| p.ligne).collect();
        assert!(lignes.contains(&0));
    }

    #[test]
    fn montre_qui_avance_trace_inclinee() {
        // +86,4 s/j = 1e-3 : chaque battement arrive 6 échantillons trop tôt
        let b = Bande::mesure(48000.0, 28800, 86.4);
        let ev: Vec<u64> = (1..=20).map(|i| i * 5994).collect();
        let pts = b.points(&ev, 20 * 5994, 0.0, 1000);
        let dx = pts[0].x - pts[1].x;
        assert!((dx.abs() - 6.0 / 600.0).abs() < 1e-9, "{dx}");
        assert!((b.pente.unwrap() + 0.01).abs() < 1e-12);
    }

    #[test]
    fn limites_et_filtrage() {
        let b = Bande::mesure(48000.0, 28800, 0.0);
        assert!(b.points(&[], 1000, 0.0, 10).is_empty());
        assert!(b.points(&[5000], 1000, 0.0, 10).is_empty(), "futur ignoré");
        let ev: Vec<u64> = (1..=100).map(|i| i * 6000).collect();
        assert_eq!(b.points(&ev, 600_000, 0.0, 10).len(), 10);
        let zero = Bande { balayage: 0.0, ..b };
        assert!(zero.points(&ev, 600_000, 0.0, 10).is_empty());
        let nan = Bande::mesure(48000.0, 0, f64::NAN);
        assert!(nan.pente.is_none());
    }

    #[test]
    fn calibration_et_lignes_horaires() {
        let b = Bande::calibration(44100.0, 37.0);
        assert_eq!(b.balayage, 44100.0);
        assert!((b.largeur_ms() - 10.0).abs() < 1e-9);
        assert!((b.pente.unwrap() - 0.0037).abs() < 1e-12);
        let h = b.lignes_horaires(70);
        assert_eq!(h[0], (0, true));
        assert_eq!(h[1], (10, false));
        assert_eq!(h[6], (60, true));
        let m = Bande::mesure(44100.0, 21600, 0.0);
        assert_eq!(m.lignes_horaires(200)[1].0, 60);
        let vide = Bande {
            frequence: 0.0,
            ..m
        };
        assert!(vide.lignes_horaires(100).is_empty());
    }

    #[test]
    fn decalage_et_centrage() {
        assert!((decaler(0.0, 100.0, true) - 10.0).abs() < 1e-9);
        assert!((decaler(0.0, 100.0, false) - 90.0).abs() < 1e-9);
        assert_eq!(decaler(5.0, 0.0, true), 0.0);
        assert_eq!(decaler(5.0, f64::NAN, true), 0.0);
        assert!((centrer(Some(1030), 100.0) - 80.0).abs() < 1e-9);
        assert_eq!(centrer(None, 100.0), 0.0);
        assert_eq!(centrer(Some(5), 0.0), 0.0);
    }

    #[test]
    fn fenetre_de_forme_d_onde() {
        let onde: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let f = fenetre_onde(&onde, 5, 1000.0, 10.0, 3.0, 99.0);
        assert_eq!(f.len(), 14);
        assert_eq!(f[0], [-10.0, 95.0 / 99.0], "repli modulo la période");
        assert_eq!(f[10], [0.0, 5.0 / 99.0]);
        assert!(fenetre_onde(&[], 0, 1000.0, 1.0, 1.0, 1.0).is_empty());
        assert!(fenetre_onde(&onde, 0, f64::NAN, 1.0, 1.0, 1.0).is_empty());
        assert!(fenetre_onde(&onde, 0, 1000.0, 1.0, 1.0, 0.0).is_empty());
        assert!(fenetre_onde(&onde, 0, 1000.0, -1.0, 1.0, 1.0).is_empty());
    }
}
