// SPDX-License-Identifier: GPL-2.0-only
//! Test multi-positions : guidage pas à pas et synthèse des résultats.
//!
//! Pour chaque position, la [`Sequence`] laisse d'abord la montre se
//! stabiliser (20 s par défaut), puis garde les mesures reçues pendant la
//! phase de mesure (30 s par défaut). [`Resultats`] fait ensuite les
//! moyennes par position et les écarts entre positions.
//!
//! ```
//! use tg_app::logique::positions::*;
//! use tg_core::results::Measurement;
//! let m = Measurement { rate_s_per_day: 4.0, beat_error_ms: 0.3, amplitude_deg: Some(270.0),
//!     bph: 28800, bph_guessed: false, period_s: 0.25, sigma_s: 0.0, effective_sample_rate: 44100.0 };
//! let mut seq = Sequence::nouvelle(vec![Position::CadranHaut, Position::CouronneBas], 1.0, 2.0);
//! while seq.etat() != EtatSequence::Terminee {
//!     seq.avancer(0.5, Some(&m));
//! }
//! let r = seq.resultats();
//! assert_eq!(r.marche_moyenne, Some(4.0));
//! assert_eq!(r.ecart_max, Some(0.0));
//! ```

use tg_core::results::Measurement;

/// Durée de stabilisation par défaut, en s.
pub const DUREE_STABILISATION_S: f64 = 20.0;
/// Durée de mesure par défaut, en s.
pub const DUREE_MESURE_S: f64 = 30.0;

/// Position de la montre pendant la mesure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Position {
    /// Cadran en haut (à plat).
    CadranHaut,
    /// Cadran en bas (à plat).
    CadranBas,
    /// Couronne en haut (verticale).
    CouronneHaut,
    /// Couronne en bas (verticale).
    CouronneBas,
    /// Couronne à gauche (verticale).
    CouronneGauche,
    /// Couronne à droite (verticale).
    CouronneDroite,
}

impl Position {
    /// Les six positions dans l'ordre par défaut du test.
    pub const TOUTES: [Position; 6] = [
        Position::CadranHaut,
        Position::CadranBas,
        Position::CouronneHaut,
        Position::CouronneBas,
        Position::CouronneGauche,
        Position::CouronneDroite,
    ];

    /// Libellé français, par exemple « Couronne en bas ».
    pub fn libelle(self) -> &'static str {
        match self {
            Position::CadranHaut => "Cadran en haut",
            Position::CadranBas => "Cadran en bas",
            Position::CouronneHaut => "Couronne en haut",
            Position::CouronneBas => "Couronne en bas",
            Position::CouronneGauche => "Couronne à gauche",
            Position::CouronneDroite => "Couronne à droite",
        }
    }

    /// Abréviation française (CH, CB, CoH, CoB, CoG, CoD).
    pub fn abreviation(self) -> &'static str {
        match self {
            Position::CadranHaut => "CH",
            Position::CadranBas => "CB",
            Position::CouronneHaut => "CoH",
            Position::CouronneBas => "CoB",
            Position::CouronneGauche => "CoG",
            Position::CouronneDroite => "CoD",
        }
    }

    /// Abréviation anglaise usuelle (DU, DD, CU, CD, CL, CR).
    pub fn abreviation_en(self) -> &'static str {
        match self {
            Position::CadranHaut => "DU",
            Position::CadranBas => "DD",
            Position::CouronneHaut => "CU",
            Position::CouronneBas => "CD",
            Position::CouronneGauche => "CL",
            Position::CouronneDroite => "CR",
        }
    }

    /// Vrai pour les positions à plat (cadran en haut ou en bas).
    pub fn est_horizontale(self) -> bool {
        matches!(self, Position::CadranHaut | Position::CadranBas)
    }

    /// Consigne de pose courte, pour l'illustration.
    pub fn description_pose(self) -> &'static str {
        match self {
            Position::CadranHaut => "Posez la montre à plat, cadran vers le haut.",
            Position::CadranBas => "Posez la montre à plat, cadran vers le bas.",
            Position::CouronneHaut => "Mettez la montre debout, couronne vers le haut.",
            Position::CouronneBas => "Mettez la montre debout, couronne vers le bas.",
            Position::CouronneGauche => "Mettez la montre debout, couronne à gauche.",
            Position::CouronneDroite => "Mettez la montre debout, couronne à droite.",
        }
    }
}

/// État de la séquence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EtatSequence {
    /// La montre se stabilise dans la position ; mesures ignorées.
    Stabilisation {
        /// Position demandée.
        position: Position,
        /// Temps restant, en s.
        restant_s: f64,
    },
    /// Mesures gardées pour la position.
    Mesure {
        /// Position mesurée.
        position: Position,
        /// Temps restant, en s.
        restant_s: f64,
    },
    /// Toutes les positions sont faites.
    Terminee,
    /// L'utilisateur a annulé.
    Annulee,
}

/// Machine à états du test multi-positions, pilotée par le temps.
#[derive(Debug, Clone)]
pub struct Sequence {
    positions: Vec<Position>,
    duree_stabilisation_s: f64,
    duree_mesure_s: f64,
    mesures: Vec<Vec<Measurement>>,
    faites: Vec<bool>,
    etat: EtatSequence,
}

/// Remplace une durée non finie ou négative par 0.
fn duree(d: f64) -> f64 {
    if d.is_finite() && d > 0.0 {
        d
    } else {
        0.0
    }
}

impl Sequence {
    /// Crée une séquence sur `positions` (dans cet ordre) ; les durées sont
    /// en s, une durée non finie ou négative vaut 0. Sans position, la
    /// séquence est d'emblée terminée.
    pub fn nouvelle(
        positions: Vec<Position>,
        duree_stabilisation_s: f64,
        duree_mesure_s: f64,
    ) -> Sequence {
        let n = positions.len();
        let mut s = Sequence {
            positions,
            duree_stabilisation_s: duree(duree_stabilisation_s),
            duree_mesure_s: duree(duree_mesure_s),
            mesures: vec![Vec::new(); n],
            faites: vec![false; n],
            etat: EtatSequence::Terminee,
        };
        s.suivante();
        s
    }

    /// Séquence des six positions avec les durées par défaut.
    pub fn par_defaut() -> Sequence {
        Sequence::nouvelle(
            Position::TOUTES.to_vec(),
            DUREE_STABILISATION_S,
            DUREE_MESURE_S,
        )
    }

    /// État courant.
    pub fn etat(&self) -> EtatSequence {
        self.etat
    }

    /// Passe à la première position non faite, ou termine.
    fn suivante(&mut self) {
        self.etat = match self.faites.iter().position(|f| !f) {
            Some(i) => EtatSequence::Stabilisation {
                position: self.positions[i],
                restant_s: self.duree_stabilisation_s,
            },
            None => EtatSequence::Terminee,
        };
    }

    fn indice(&self, p: Position) -> Option<usize> {
        self.positions.iter().position(|x| *x == p)
    }

    /// Fait avancer le temps de `dt_s` secondes et fournit la mesure du
    /// moment. La mesure n'est gardée qu'en phase de mesure, et seulement si
    /// sa marche est finie. Un `dt_s` non fini ou négatif compte pour 0. Un
    /// grand saut de temps ne franchit qu'une transition à la fois (pas de
    /// report sur la phase suivante).
    pub fn avancer(&mut self, dt_s: f64, mesure: Option<&Measurement>) {
        let dt = duree(dt_s);
        match self.etat {
            EtatSequence::Stabilisation {
                position,
                restant_s,
            } => {
                let restant = restant_s - dt;
                self.etat = if restant <= 0.0 {
                    EtatSequence::Mesure {
                        position,
                        restant_s: self.duree_mesure_s,
                    }
                } else {
                    EtatSequence::Stabilisation {
                        position,
                        restant_s: restant,
                    }
                };
            }
            EtatSequence::Mesure {
                position,
                restant_s,
            } => {
                let i = self.indice(position);
                if let (Some(i), Some(m)) = (i, mesure) {
                    if m.rate_s_per_day.is_finite() {
                        self.mesures[i].push(*m);
                    }
                }
                let restant = restant_s - dt;
                if restant <= 0.0 {
                    if let Some(i) = i {
                        self.faites[i] = true;
                    }
                    self.suivante();
                } else {
                    self.etat = EtatSequence::Mesure {
                        position,
                        restant_s: restant,
                    };
                }
            }
            EtatSequence::Terminee | EtatSequence::Annulee => {}
        }
    }

    /// Recommence la position `p` (ses mesures sont effacées). Sans effet si
    /// `p` ne fait pas partie de la séquence.
    pub fn refaire(&mut self, p: Position) {
        if let Some(i) = self.indice(p) {
            self.mesures[i].clear();
            self.faites[i] = false;
            self.etat = EtatSequence::Stabilisation {
                position: p,
                restant_s: self.duree_stabilisation_s,
            };
        }
    }

    /// Annule le test ; les mesures déjà prises restent consultables.
    pub fn annuler(&mut self) {
        self.etat = EtatSequence::Annulee;
    }

    /// Mesures gardées pour la position `p`.
    pub fn mesures(&self, p: Position) -> &[Measurement] {
        self.indice(p).map_or(&[], |i| &self.mesures[i])
    }

    /// Synthèse des mesures gardées.
    pub fn resultats(&self) -> Resultats {
        Resultats::calculer(
            self.positions
                .iter()
                .zip(&self.mesures)
                .map(|(p, m)| (*p, m.as_slice())),
        )
    }
}

/// Moyennes d'une position.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultatPosition {
    /// Position.
    pub position: Position,
    /// Nombre de mesures gardées.
    pub nb_mesures: usize,
    /// Marche moyenne, en s/j (`None` sans mesure).
    pub marche: Option<f64>,
    /// Beat error moyen, en ms.
    pub beat_error: Option<f64>,
    /// Amplitude moyenne, en ° (`None` si jamais mesurée).
    pub amplitude: Option<f64>,
}

/// Synthèse du test multi-positions. Les grandeurs globales ne tiennent
/// compte que des positions qui ont des mesures.
#[derive(Debug, Clone, PartialEq)]
pub struct Resultats {
    /// Résultats par position, dans l'ordre de la séquence.
    pub par_position: Vec<ResultatPosition>,
    /// Moyenne des marches des positions, en s/j.
    pub marche_moyenne: Option<f64>,
    /// Écart maximal entre positions (max − min des marches), en s/j.
    pub ecart_max: Option<f64>,
    /// Moyenne des horizontales − moyenne des verticales, en s/j.
    pub ecart_horizontal_vertical: Option<f64>,
    /// Chute d'amplitude H→V (moyenne horizontales − moyenne verticales),
    /// en ° ; positive si l'amplitude baisse en vertical.
    pub chute_amplitude: Option<f64>,
}

/// Moyenne des valeurs finies, `None` s'il n'y en a pas.
fn moyenne(valeurs: impl IntoIterator<Item = f64>) -> Option<f64> {
    let (s, n) = valeurs
        .into_iter()
        .filter(|v| v.is_finite())
        .fold((0.0, 0usize), |(s, n), v| (s + v, n + 1));
    (n > 0).then_some(s / n as f64)
}

impl Resultats {
    /// Calcule la synthèse à partir des mesures de chaque position. Les
    /// valeurs non finies sont ignorées.
    pub fn calculer<'a>(
        entrees: impl IntoIterator<Item = (Position, &'a [Measurement])>,
    ) -> Resultats {
        let par_position: Vec<ResultatPosition> = entrees
            .into_iter()
            .map(|(position, m)| ResultatPosition {
                position,
                nb_mesures: m.len(),
                marche: moyenne(m.iter().map(|x| x.rate_s_per_day)),
                beat_error: moyenne(m.iter().map(|x| x.beat_error_ms)),
                amplitude: moyenne(m.iter().filter_map(|x| x.amplitude_deg)),
            })
            .collect();
        let marches: Vec<f64> = par_position.iter().filter_map(|r| r.marche).collect();
        let selon = |h: bool, f: fn(&ResultatPosition) -> Option<f64>| {
            moyenne(
                par_position
                    .iter()
                    .filter(|r| r.position.est_horizontale() == h)
                    .filter_map(f),
            )
        };
        let difference = |a: Option<f64>, b: Option<f64>| Some(a? - b?);
        let ecart_max = marches
            .iter()
            .copied()
            .reduce(f64::max)
            .zip(marches.iter().copied().reduce(f64::min))
            .map(|(max, min)| max - min);
        Resultats {
            marche_moyenne: moyenne(marches.iter().copied()),
            ecart_max,
            ecart_horizontal_vertical: difference(
                selon(true, |r| r.marche),
                selon(false, |r| r.marche),
            ),
            chute_amplitude: difference(
                selon(true, |r| r.amplitude),
                selon(false, |r| r.amplitude),
            ),
            par_position,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(r: f64, b: f64, a: Option<f64>) -> Measurement {
        Measurement {
            rate_s_per_day: r,
            beat_error_ms: b,
            amplitude_deg: a,
            bph: 28800,
            bph_guessed: false,
            period_s: 0.25,
            sigma_s: 0.0,
            effective_sample_rate: 44100.0,
        }
    }

    #[test]
    fn positions_libelles() {
        // Assertion
        assert_eq!(Position::TOUTES.len(), 6);
        let abr: Vec<_> = Position::TOUTES.iter().map(|p| p.abreviation()).collect();
        assert_eq!(abr, ["CH", "CB", "CoH", "CoB", "CoG", "CoD"]);
        let en: Vec<_> = Position::TOUTES
            .iter()
            .map(|p| p.abreviation_en())
            .collect();
        assert_eq!(en, ["DU", "DD", "CU", "CD", "CL", "CR"]);
        assert_eq!(
            Position::TOUTES
                .iter()
                .filter(|p| p.est_horizontale())
                .count(),
            2
        );
        for p in Position::TOUTES {
            assert!(!p.libelle().is_empty());
            assert!(p.description_pose().ends_with('.'));
        }
        assert_eq!(Position::CouronneGauche.libelle(), "Couronne à gauche");
    }

    #[test]
    fn sequence_complete() {
        // Préparation
        let mut s = Sequence::par_defaut();
        assert_eq!(
            s.etat(),
            EtatSequence::Stabilisation {
                position: Position::CadranHaut,
                restant_s: 20.0
            }
        );
        // Action : 20 s de stabilisation (mesures ignorées)
        for _ in 0..20 {
            s.avancer(1.0, Some(&m(99.0, 0.0, None)));
        }
        // Assertion
        assert_eq!(
            s.etat(),
            EtatSequence::Mesure {
                position: Position::CadranHaut,
                restant_s: 30.0
            }
        );
        assert!(s.mesures(Position::CadranHaut).is_empty());
        // Action : 30 s de mesure
        for _ in 0..30 {
            s.avancer(1.0, Some(&m(2.0, 0.1, Some(280.0))));
        }
        // Assertion
        assert_eq!(s.mesures(Position::CadranHaut).len(), 30);
        assert!(matches!(
            s.etat(),
            EtatSequence::Stabilisation {
                position: Position::CadranBas,
                ..
            }
        ));
        // Le reste
        for _ in 0..(5 * 50) {
            s.avancer(1.0, Some(&m(2.0, 0.1, Some(280.0))));
        }
        assert_eq!(s.etat(), EtatSequence::Terminee);
        s.avancer(1.0, Some(&m(2.0, 0.1, None)));
        assert_eq!(s.etat(), EtatSequence::Terminee);
        assert!(Position::TOUTES.iter().all(|p| s.mesures(*p).len() == 30));
    }

    #[test]
    fn dt_nul_nan_negatif() {
        // Préparation
        let mut s = Sequence::nouvelle(vec![Position::CadranHaut], 1.0, 1.0);
        // Action
        s.avancer(0.0, None);
        s.avancer(f64::NAN, None);
        s.avancer(-5.0, None);
        s.avancer(f64::INFINITY, None);
        // Assertion
        assert_eq!(
            s.etat(),
            EtatSequence::Stabilisation {
                position: Position::CadranHaut,
                restant_s: 1.0
            }
        );
        // Mesure avec dt nul : gardée, le temps ne bouge pas ; marche NaN rejetée.
        s.avancer(1.0, None);
        s.avancer(0.0, Some(&m(1.0, 0.0, None)));
        s.avancer(0.0, Some(&m(f64::NAN, 0.0, None)));
        assert_eq!(s.mesures(Position::CadranHaut).len(), 1);
        assert_eq!(
            s.etat(),
            EtatSequence::Mesure {
                position: Position::CadranHaut,
                restant_s: 1.0
            }
        );
    }

    #[test]
    fn saut_de_temps_une_transition_a_la_fois() {
        // Préparation
        let mut s = Sequence::nouvelle(vec![Position::CadranHaut, Position::CadranBas], 20.0, 30.0);
        // Action : saut de 1000 s
        s.avancer(1000.0, Some(&m(1.0, 0.0, None)));
        // Assertion : passe en mesure sans avoir gardé la mesure
        assert_eq!(
            s.etat(),
            EtatSequence::Mesure {
                position: Position::CadranHaut,
                restant_s: 30.0
            }
        );
        s.avancer(1000.0, Some(&m(1.0, 0.0, None)));
        assert!(matches!(
            s.etat(),
            EtatSequence::Stabilisation {
                position: Position::CadranBas,
                ..
            }
        ));
        assert_eq!(s.mesures(Position::CadranHaut).len(), 1);
    }

    #[test]
    fn refaire_et_annuler() {
        // Préparation
        let mut s = Sequence::nouvelle(vec![Position::CadranHaut, Position::CouronneBas], 0.0, 1.0);
        s.avancer(0.0, None);
        s.avancer(1.0, Some(&m(5.0, 0.0, None)));
        s.avancer(0.0, None);
        s.avancer(1.0, Some(&m(7.0, 0.0, None)));
        assert_eq!(s.etat(), EtatSequence::Terminee);
        // Action
        s.refaire(Position::CadranHaut);
        // Assertion
        assert!(s.mesures(Position::CadranHaut).is_empty());
        assert!(matches!(
            s.etat(),
            EtatSequence::Stabilisation {
                position: Position::CadranHaut,
                ..
            }
        ));
        s.avancer(0.0, None);
        s.avancer(1.0, Some(&m(6.0, 0.0, None)));
        assert_eq!(s.etat(), EtatSequence::Terminee);
        assert_eq!(s.resultats().par_position[0].marche, Some(6.0));
        // Position absente : sans effet
        s.refaire(Position::CadranBas);
        assert_eq!(s.etat(), EtatSequence::Terminee);
        assert!(s.mesures(Position::CadranBas).is_empty());
        // Annulation
        s.refaire(Position::CouronneBas);
        s.annuler();
        s.avancer(10.0, Some(&m(1.0, 0.0, None)));
        assert_eq!(s.etat(), EtatSequence::Annulee);
        assert_eq!(s.resultats().par_position[0].marche, Some(6.0));
    }

    #[test]
    fn sequence_vide() {
        let s = Sequence::nouvelle(vec![], 20.0, 30.0);
        assert_eq!(s.etat(), EtatSequence::Terminee);
        let r = s.resultats();
        assert!(r.par_position.is_empty());
        assert_eq!(r.marche_moyenne, None);
        assert_eq!(r.ecart_max, None);
    }

    #[test]
    fn calculs_des_resultats() {
        // Préparation
        let ch = [m(2.0, 0.2, Some(290.0)), m(4.0, 0.4, Some(300.0))]; // 3 ; 0,3 ; 295
        let cb = [m(5.0, 0.5, Some(285.0))];
        let cob = [m(-4.0, 0.6, Some(250.0)), m(-6.0, 0.8, None)]; // −5 ; 0,7 ; 250
        let cog = [m(1.0, 0.1, Some(f64::NAN))];
        let vide: [Measurement; 0] = [];
        // Action
        let r = Resultats::calculer([
            (Position::CadranHaut, &ch[..]),
            (Position::CadranBas, &cb[..]),
            (Position::CouronneBas, &cob[..]),
            (Position::CouronneGauche, &cog[..]),
            (Position::CouronneDroite, &vide[..]),
        ]);
        // Assertion
        let p = &r.par_position;
        assert_eq!(p[0].marche, Some(3.0));
        assert!((p[0].beat_error.unwrap() - 0.3).abs() < 1e-12);
        assert_eq!(p[0].amplitude, Some(295.0));
        assert_eq!(p[2].nb_mesures, 2);
        assert_eq!(p[2].amplitude, Some(250.0));
        assert_eq!(p[3].amplitude, None);
        assert_eq!(
            (p[4].nb_mesures, p[4].marche, p[4].beat_error),
            (0, None, None)
        );
        // Marche moyenne des 4 positions mesurées : (3 + 5 − 5 + 1) / 4 = 1
        assert_eq!(r.marche_moyenne, Some(1.0));
        assert_eq!(r.ecart_max, Some(10.0));
        // H = (3 + 5) / 2 = 4 ; V = (−5 + 1) / 2 = −2
        assert_eq!(r.ecart_horizontal_vertical, Some(6.0));
        // H = (295 + 285) / 2 = 290 ; V = 250
        assert_eq!(r.chute_amplitude, Some(40.0));
    }

    #[test]
    fn resultats_sans_verticale() {
        // Préparation
        let ch = [m(2.0, 0.2, Some(290.0))];
        // Action
        let r = Resultats::calculer([(Position::CadranHaut, &ch[..])]);
        // Assertion
        assert_eq!(r.ecart_max, Some(0.0));
        assert_eq!(r.ecart_horizontal_vertical, None);
        assert_eq!(r.chute_amplitude, None);
    }
}
