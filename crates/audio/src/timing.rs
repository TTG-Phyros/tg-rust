// SPDX-License-Identifier: GPL-2.0-only
//! Détection des pertes d'échantillons à partir des horodatages des blocs.
//!
//! tg compte simplement les trames reçues (`timestamp += frame_count` dans
//! `paudio_callback()`, `legacy/src/audio.c`) sans vérifier qu'il n'en
//! manque pas. Pour la calibration, une perte fausse la mesure : on compare
//! donc le temps écoulé (horloge monotone commune, et horodatage de capture
//! fourni par cpal quand il existe) à la durée des trames reçues.
//!
//! Principe, pour chaque horloge : le **retard** d'un bloc est
//! `(t − t₀) − (trames − trames₀)/fréquence`. Sans perte il reste presque
//! constant (à la gigue près) ; une perte le fait monter d'un coup de la
//! durée manquante. On suit le **plancher** du retard (son minimum, autorisé
//! à monter lentement de [`MAX_DRIFT`] pour absorber l'écart de quartz de la
//! carte) et on signale un [`IntegrityEvent::Gap`] quand le retard dépasse ce
//! plancher de plus de `max(50 ms, 3 × durée moyenne d'un bloc)`.
//!
//! Quand le bloc porte un horodatage de capture valable, lui seul décide :
//! un callback en retard dont le son attendait dans le tampon du pilote n'a
//! rien perdu. L'horloge monotone sert sinon.
//!
//! ```
//! use tg_audio::timing::{GapDetector, IntegrityEvent};
//! let mut d = GapDetector::new(44100);
//! assert!(d.push(441, 0.01, Some(0.00)).is_none());
//! assert!(d.push(441, 0.02, Some(0.01)).is_none());
//! // le bloc suivant arrive 0,2 s trop tard : des trames ont été perdues
//! let ev = d.push(441, 0.23, Some(0.22));
//! assert!(matches!(ev, Some(IntegrityEvent::Gap { at_frames: 882, .. })));
//! ```

/// Tolérance minimale avant de signaler un trou, en s.
pub const MIN_GAP_S: f64 = 0.05;
/// Multiple de la durée moyenne d'un bloc toléré avant de signaler un trou.
pub const GAP_BLOCKS: f64 = 3.0;
/// Montée maximale du plancher de retard, en s par s (1000 ppm) : couvre
/// l'écart de quartz d'une carte son (typiquement < 200 ppm) sans masquer
/// une perte, qui fait monter le retard instantanément.
pub const MAX_DRIFT: f64 = 1e-3;
/// Fréquences acceptées par le détecteur, en Hz ; en dehors il est inactif.
pub const VALID_RATES_HZ: std::ops::RangeInclusive<u32> = 1000..=1_000_000;

/// Repère temporel d'un bloc reçu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockStamp {
    /// Trames reçues depuis le démarrage, ce bloc compris.
    pub frames_total: u64,
    /// Instant du callback, en s, dans la base monotone commune
    /// (`tg_core::clock::mono_now_s`).
    pub mono_s: f64,
}

/// Incident d'intégrité du flux audio.
#[derive(Debug, Clone, PartialEq)]
pub enum IntegrityEvent {
    /// Trou détecté dans les horodatages (capture ou monotone).
    Gap {
        /// Position du trou : trames reçues avant le bloc fautif.
        at_frames: u64,
        /// Durée apparemment manquante, en s.
        missing_s: f64,
    },
    /// Erreur signalée par cpal (débordement, périphérique perdu…).
    StreamError(String),
}

/// Suivi du retard d'une horloge par rapport aux trames reçues.
#[derive(Debug, Clone, Copy, Default)]
struct Track {
    /// (t₀ en s, trames₀) du premier horodatage valide.
    anchor: Option<(f64, u64)>,
    floor: f64,
    last_t: f64,
    /// Horodatage jugé inutilisable (il n'avance pas).
    broken: bool,
}

impl Track {
    /// Observe `t` (s) pour la position `frames` ; rend le saut en s s'il
    /// dépasse `tol`. Un horodatage qui n'avance pas alors que des trames
    /// arrivent rend la piste inutilisable si `strict`.
    fn observe(&mut self, t: f64, frames: u64, rate: f64, tol: f64, strict: bool) -> Option<f64> {
        if self.broken || !t.is_finite() {
            return None;
        }
        let Some((t0, f0)) = self.anchor else {
            *self = Track {
                anchor: Some((t, frames)),
                floor: 0.0,
                last_t: t,
                broken: false,
            };
            return None;
        };
        if strict && t <= self.last_t {
            // shortcut: un horodatage de capture figé ou qui recule est ignoré
            // plutôt que signalé (certains pilotes n'en fournissent pas de vrai).
            self.broken = true;
            return None;
        }
        let lateness = (t - t0) - frames.saturating_sub(f0) as f64 / rate;
        let floor = self.floor + MAX_DRIFT * (t - self.last_t).max(0.0);
        self.last_t = t;
        let jump = lateness - floor;
        if jump > tol {
            self.floor = lateness;
            Some(jump)
        } else {
            self.floor = lateness.min(floor);
            None
        }
    }
}

/// Détecteur de trous dans le flux audio (logique pure, sans carte son).
#[derive(Debug, Clone)]
pub struct GapDetector {
    rate: Option<f64>,
    frames_total: u64,
    blocks: u64,
    mono: Track,
    capture: Track,
}

impl GapDetector {
    /// Détecteur pour une fréquence d'échantillonnage en Hz. Hors de
    /// [`VALID_RATES_HZ`] (fréquence nulle ou aberrante), il compte les
    /// trames mais ne signale jamais rien.
    pub fn new(sample_rate: u32) -> Self {
        GapDetector {
            rate: VALID_RATES_HZ
                .contains(&sample_rate)
                .then_some(f64::from(sample_rate)),
            frames_total: 0,
            blocks: 0,
            mono: Track::default(),
            capture: Track::default(),
        }
    }

    /// Vrai si la fréquence est valable et la détection active.
    pub fn is_active(&self) -> bool {
        self.rate.is_some()
    }

    /// Trames reçues depuis la création.
    pub fn frames_total(&self) -> u64 {
        self.frames_total
    }

    /// Enregistre un bloc de `frames_in_block` trames reçu à l'instant
    /// `mono_s` (s, base monotone commune, pris à l'appel du callback) et
    /// dont la première trame a été capturée à `capture_s` (s, horloge
    /// propre au pilote, origine quelconque ; `None` si inconnu). Rend un
    /// [`IntegrityEvent::Gap`] si un trou est détecté sur l'horloge de
    /// capture, ou sur la monotone quand la capture est inutilisable (bloc
    /// vide, horodatage absent, figé, NaN ou infini).
    pub fn push(
        &mut self,
        frames_in_block: usize,
        mono_s: f64,
        capture_s: Option<f64>,
    ) -> Option<IntegrityEvent> {
        let before = self.frames_total;
        self.frames_total += frames_in_block as u64;
        if frames_in_block > 0 {
            self.blocks += 1;
        }
        let rate = self.rate?;
        let mean_block_s = self.frames_total as f64 / rate / self.blocks.max(1) as f64;
        let tol = MIN_GAP_S.max(GAP_BLOCKS * mean_block_s);
        // le callback suit le bloc (trames après), la capture le précède
        let by_mono = self
            .mono
            .observe(mono_s, self.frames_total, rate, tol, false);
        let by_capture = capture_s.and_then(|c| {
            let strict = frames_in_block > 0;
            self.capture.observe(c, before, rate, tol, strict)
        });
        let capture_ok =
            frames_in_block > 0 && !self.capture.broken && capture_s.is_some_and(f64::is_finite);
        let missing_s = if capture_ok { by_capture } else { by_mono }?;
        Some(IntegrityEvent::Gap {
            at_frames: before,
            missing_s,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48000;
    const BLOCK: usize = 480; // 10 ms

    /// Pousse `n` blocs réguliers de 10 ms avec une gigue de callback
    /// pseudo-aléatoire jusqu'à `jitter_s`, et rend les événements.
    fn regular(
        d: &mut GapDetector,
        start_block: u64,
        n: u64,
        jitter_s: f64,
    ) -> Vec<IntegrityEvent> {
        (start_block..start_block + n)
            .filter_map(|k| {
                let j = jitter_s * (((k * 7919) % 13) as f64 / 12.0);
                let capture = k as f64 * 0.01;
                d.push(BLOCK, capture + 0.01 + j, Some(capture))
            })
            .collect()
    }

    #[test]
    fn flux_regulier_sans_alerte() {
        // préparation
        let mut d = GapDetector::new(RATE);
        // action : 10 min de blocs avec 20 ms de gigue
        let ev = regular(&mut d, 0, 60_000, 0.02);
        // assertion
        assert!(ev.is_empty(), "{ev:?}");
        assert_eq!(d.frames_total(), 60_000 * BLOCK as u64);
        assert!(d.is_active());
    }

    #[test]
    fn derive_de_quartz_toleree() {
        // préparation : la carte est lente de 300 ppm (moins de trames que prévu)
        let mut d = GapDetector::new(RATE);
        let mut ev = Vec::new();
        // action : 1 h de blocs
        for k in 0..360_000u64 {
            let t = k as f64 * 0.01 * (1.0 + 300e-6);
            ev.extend(d.push(BLOCK, t + 0.01, Some(t)));
        }
        // assertion
        assert!(ev.is_empty(), "{ev:?}");
    }

    #[test]
    fn trou_sur_l_horloge_monotone() {
        // préparation
        let mut d = GapDetector::new(RATE);
        regular(&mut d, 0, 100, 0.0);
        // action : 0,3 s de silence du callback, sans horodatage de capture
        let ev = d.push(BLOCK, 1.0 + 0.01 + 0.3, None);
        // assertion
        match ev {
            Some(IntegrityEvent::Gap {
                at_frames,
                missing_s,
            }) => {
                assert_eq!(at_frames, 100 * BLOCK as u64);
                assert!((missing_s - 0.3).abs() < 1e-3, "{missing_s}");
            }
            autre => panic!("attendu un trou, obtenu {autre:?}"),
        }
        // le flux reprend normalement ensuite : pas de nouvelle alerte
        let suite: Vec<_> = (102..200u64)
            .filter_map(|k| d.push(BLOCK, k as f64 * 0.01 + 0.3, None))
            .collect();
        assert!(suite.is_empty(), "{suite:?}");
    }

    #[test]
    fn callback_en_retard_sans_perte() {
        // préparation
        let mut d = GapDetector::new(RATE);
        regular(&mut d, 0, 100, 0.0);
        // action : callback bloqué 0,3 s, puis les blocs en attente arrivent
        // d'un coup, avec leurs vrais instants de capture
        let ev: Vec<_> = (100..200u64)
            .filter_map(|k| {
                let capture = k as f64 * 0.01;
                d.push(BLOCK, (capture + 0.01).max(1.31), Some(capture))
            })
            .collect();
        // assertion
        assert!(ev.is_empty(), "{ev:?}");
    }

    #[test]
    fn saut_de_l_horodatage_de_capture() {
        // préparation
        let mut d = GapDetector::new(RATE);
        regular(&mut d, 0, 100, 0.0);
        // action : le callback est à l'heure mais la capture a sauté de 0,1 s
        let ev = d.push(BLOCK, 1.01, Some(1.10));
        // assertion
        assert!(
            matches!(ev, Some(IntegrityEvent::Gap { missing_s, .. }) if (missing_s - 0.1).abs() < 1e-3),
            "{ev:?}"
        );
    }

    #[test]
    fn capture_figee_ignoree() {
        // préparation : pilote qui renvoie toujours le même horodatage
        let mut d = GapDetector::new(RATE);
        // action
        let ev: Vec<_> = (0..1000u64)
            .filter_map(|k| d.push(BLOCK, k as f64 * 0.01 + 0.01, Some(0.0)))
            .collect();
        // assertion
        assert!(ev.is_empty(), "{ev:?}");
    }

    #[test]
    fn petit_retard_sous_la_tolerance() {
        // préparation
        let mut d = GapDetector::new(RATE);
        regular(&mut d, 0, 100, 0.0);
        // action : 40 ms de retard < 50 ms
        let ev = d.push(BLOCK, 1.01 + 0.04, Some(1.0));
        // assertion
        assert!(ev.is_none());
    }

    #[test]
    fn tolerance_suit_la_taille_des_blocs() {
        // préparation : blocs de 100 ms, tolérance 300 ms
        let mut d = GapDetector::new(RATE);
        for k in 0..10u64 {
            d.push(4800, k as f64 * 0.1 + 0.1, None);
        }
        // action : 200 ms de retard toléré, puis 500 ms signalé
        let toleré = d.push(4800, 1.1 + 0.2, None);
        let signalé = d.push(4800, 1.2 + 0.7, None);
        // assertion
        assert!(toleré.is_none());
        assert!(signalé.is_some());
    }

    #[test]
    fn bloc_vide() {
        // préparation
        let mut d = GapDetector::new(RATE);
        regular(&mut d, 0, 10, 0.0);
        // action : callback vide à l'heure, puis callback vide très tardif
        let a = d.push(0, 0.105, Some(0.1));
        let b = d.push(0, 2.0, Some(0.1));
        // assertion : le compte ne bouge pas ; l'attente sans trames est un trou
        assert!(a.is_none());
        assert!(matches!(
            b,
            Some(IntegrityEvent::Gap {
                at_frames: 4800,
                ..
            })
        ));
        assert_eq!(d.frames_total(), 4800);
    }

    #[test]
    fn horodatages_nan_ou_infinis_ignores() {
        // préparation
        let mut d = GapDetector::new(RATE);
        regular(&mut d, 0, 10, 0.0);
        // action
        let ev = [
            d.push(BLOCK, f64::NAN, Some(f64::NAN)),
            d.push(BLOCK, f64::INFINITY, Some(f64::NEG_INFINITY)),
            d.push(BLOCK, 0.13, Some(0.12)),
        ];
        // assertion : rien de signalé, trames comptées
        assert!(ev.iter().all(Option::is_none), "{ev:?}");
        assert_eq!(d.frames_total(), 13 * BLOCK as u64);
    }

    #[test]
    fn premier_horodatage_nan_puis_valide() {
        // préparation
        let mut d = GapDetector::new(RATE);
        // action
        let a = d.push(BLOCK, f64::NAN, None);
        let b = d.push(BLOCK, 5.0, None);
        let c = d.push(BLOCK, 5.01, None);
        // assertion : l'ancrage se fait au premier horodatage valide
        assert!(a.is_none() && b.is_none() && c.is_none());
    }

    #[test]
    fn frequence_nulle_ou_aberrante() {
        for rate in [0, 999, 1_000_001, u32::MAX] {
            // préparation
            let mut d = GapDetector::new(rate);
            // action
            let a = d.push(BLOCK, 0.0, Some(0.0));
            let b = d.push(BLOCK, 100.0, Some(100.0));
            // assertion
            assert!(!d.is_active());
            assert!(a.is_none() && b.is_none());
            assert_eq!(d.frames_total(), 2 * BLOCK as u64);
        }
    }
}
