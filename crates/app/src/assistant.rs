// SPDX-License-Identifier: GPL-2.0-only
//! Assistant de première utilisation (fonction A), sans dépendance à egui.
//!
//! Le parcours : bienvenue → choix du micro et vumètre → placement de la
//! montre → écoute (qualité du signal) → cadence détectée à confirmer →
//! calibre (remplit l'angle de levée) → proposition de calibration NTP →
//! fin. Chaque étape dit si l'on peut avancer et pourquoi.
//!
//! ```
//! use tg_app::assistant::{Assistant, Contexte, Etape};
//! let mut a = Assistant::default();
//! assert_eq!(a.etape(), Etape::Bienvenue);
//! a.suivante(&Contexte::default());
//! assert_eq!(a.etape(), Etape::Micro);
//! ```

use crate::parametres::Parametres;
use tg_audio::SignalQuality;

/// Étapes de l'assistant, dans l'ordre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etape {
    /// Présentation.
    Bienvenue,
    /// Choix du micro, vumètre.
    Micro,
    /// Conseils de placement.
    Placement,
    /// Écoute : qualité du signal.
    Ecoute,
    /// Cadence détectée, à confirmer.
    Cadence,
    /// Choix du calibre (angle de levée).
    Calibre,
    /// Proposition de calibration de la carte son.
    Calibration,
    /// Fin.
    Fin,
}

impl Etape {
    /// Toutes les étapes, dans l'ordre.
    pub const TOUTES: [Etape; 8] = [
        Etape::Bienvenue,
        Etape::Micro,
        Etape::Placement,
        Etape::Ecoute,
        Etape::Cadence,
        Etape::Calibre,
        Etape::Calibration,
        Etape::Fin,
    ];

    /// Rang de l'étape (0 à 7).
    pub fn rang(self) -> usize {
        Etape::TOUTES.iter().position(|&e| e == self).unwrap_or(0)
    }

    /// Titre affiché.
    pub fn titre(self) -> &'static str {
        match self {
            Etape::Bienvenue => "Bienvenue",
            Etape::Micro => "Choisir le micro",
            Etape::Placement => "Placer la montre",
            Etape::Ecoute => "Écouter la montre",
            Etape::Cadence => "Confirmer la cadence",
            Etape::Calibre => "Choisir le calibre",
            Etape::Calibration => "Calibrer la carte son",
            Etape::Fin => "C'est prêt",
        }
    }
}

/// Ce que l'assistant sait de l'état de l'application.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Contexte {
    /// Un micro est ouvert.
    pub micro_ouvert: bool,
    /// Qualité du signal mesurée sur les dernières secondes.
    pub qualite: Option<SignalQuality>,
    /// Niveau de signal de l'analyseur (0 à 4).
    pub signal: i32,
    /// Cadence détectée, en bph.
    pub bph_detecte: Option<u32>,
    /// Une calibration de la carte son existe pour ce micro.
    pub calibration_existante: bool,
}

/// État de l'assistant.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Assistant {
    rang: usize,
    /// Cadence confirmée par l'utilisateur, en bph.
    pub bph_confirme: Option<u32>,
    /// Calibre choisi (nom), s'il y en a un.
    pub calibre: Option<String>,
    /// Angle de levée retenu, en degrés.
    pub angle_levee: Option<f64>,
    /// L'utilisateur a choisi de lancer une calibration NTP.
    pub lancer_calibration: bool,
}

impl Assistant {
    /// Assistant partant du calibre et de l'angle de levée déjà réglés.
    pub fn depuis(p: &Parametres) -> Self {
        Assistant {
            calibre: p.calibre.clone(),
            angle_levee: Some(p.angle_levee),
            ..Assistant::default()
        }
    }

    /// Étape courante.
    pub fn etape(&self) -> Etape {
        Etape::TOUTES[self.rang.min(Etape::TOUTES.len() - 1)]
    }

    /// Avancement, de 0 à 1.
    pub fn progression(&self) -> f32 {
        self.rang as f32 / (Etape::TOUTES.len() - 1) as f32
    }

    /// `Ok(())` si l'on peut passer à l'étape suivante, sinon la raison à
    /// afficher.
    pub fn peut_avancer(&self, c: &Contexte) -> Result<(), &'static str> {
        match self.etape() {
            Etape::Micro if !c.micro_ouvert => Err("Choisissez un micro qui fonctionne."),
            Etape::Ecoute => verifier_ecoute(c),
            Etape::Cadence if self.bph_confirme.is_none() => {
                Err("Confirmez la cadence ou choisissez-en une autre.")
            }
            Etape::Fin => Err("L'assistant est terminé."),
            _ => Ok(()),
        }
    }

    /// Passe à l'étape suivante si c'est possible ; renvoie vrai si l'étape
    /// a changé.
    pub fn suivante(&mut self, c: &Contexte) -> bool {
        if self.peut_avancer(c).is_err() {
            return false;
        }
        self.rang += 1;
        true
    }

    /// Revient à l'étape précédente.
    pub fn precedente(&mut self) {
        self.rang = self.rang.saturating_sub(1);
    }

    /// L'utilisateur confirme la cadence (détectée ou choisie), en bph.
    /// Les valeurs hors [12 000, 72 000] sont refusées.
    pub fn confirmer_cadence(&mut self, bph: u32) -> bool {
        if tg_core::bph::is_valid_bph(bph) {
            self.bph_confirme = Some(bph);
            true
        } else {
            false
        }
    }

    /// L'utilisateur choisit un calibre : retient son nom, son angle de
    /// levée (s'il est connu) et sa cadence si aucune n'est confirmée.
    pub fn choisir_calibre(&mut self, nom: &str, bph: u32, angle_levee: Option<f64>) {
        self.calibre = Some(nom.to_string());
        if let Some(a) = angle_levee.filter(|a| (10.0..=90.0).contains(a)) {
            self.angle_levee = Some(a);
        }
        if self.bph_confirme.is_none() {
            self.confirmer_cadence(bph);
        }
    }

    /// Message de calibration à afficher à l'étape Calibration.
    pub fn conseil_calibration(c: &Contexte) -> &'static str {
        if c.calibration_existante {
            "Ce micro est déjà calibré : vous pouvez passer cette étape."
        } else {
            "Votre carte son n'est pas encore calibrée. Sans calibration, la marche peut être fausse de quelques secondes par jour. La calibration par Internet (NTP) ne demande aucun appareil : laissez simplement l'ordinateur allumé environ une heure, de préférence déjà chaud."
        }
    }
}

/// `Ok(())` si le son est bon et le tic-tac reconnu, sinon quoi faire.
pub fn verifier_ecoute(c: &Contexte) -> Result<(), &'static str> {
    match c.qualite {
        Some(SignalQuality::Clipping) => {
            Err("Le son sature : baissez le volume d'entrée ou éloignez un peu le micro.")
        }
        Some(SignalQuality::TooWeak) => {
            Err("Le son est trop faible : rapprochez le micro ou montez le volume d'entrée.")
        }
        Some(SignalQuality::TooNoisy) => Err(
            "Trop de bruit : isolez la montre et le micro, éloignez-vous des appareils bruyants.",
        ),
        None => Err("Écoute en cours…"),
        Some(SignalQuality::Ok) if c.signal < 2 => {
            Err("Le tic-tac n'est pas encore reconnu : patientez quelques secondes.")
        }
        Some(SignalQuality::Ok) => Ok(()),
    }
}

/// Étape de la mesure guidée d'une montre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EtapeMesure {
    /// Les réglages ne sont pas ceux de la montre.
    Regler,
    /// Le tic-tac n'est pas encore bien reçu.
    Poser,
    /// La mesure se stabilise.
    Stabiliser,
    /// La mesure est stable : résultat à lire et à enregistrer.
    Resultat,
}

/// Étape à faire maintenant : réglages de la montre appliqués ou non, niveau
/// de signal (0 à 4, la stabilité exige 4), mesure stable ou non.
pub fn etape_mesure(reglages_appliques: bool, signal: i32, stable: bool) -> EtapeMesure {
    if !reglages_appliques {
        EtapeMesure::Regler
    } else if stable {
        EtapeMesure::Resultat
    } else if signal < 4 {
        EtapeMesure::Poser
    } else {
        EtapeMesure::Stabiliser
    }
}

/// Conseils de placement du micro (étape Placement).
pub const CONSEILS_PLACEMENT: [&str; 5] = [
    "Posez la montre cadran en haut sur une surface stable et peu sonore (un tapis de souris, un linge plié).",
    "Placez le micro au contact du boîtier, idéalement contre le fond ou près de la couronne : c'est là que le tic-tac se transmet le mieux.",
    "Un micro-cravate ou un micro piezo (micro de contact) donne de bien meilleurs résultats que le micro intégré d'un portable.",
    "Coupez la musique, la ventilation bruyante et éloignez le téléphone ; ne touchez plus la montre pendant la mesure.",
    "Remontez complètement la montre avant de mesurer : l'amplitude dépend du remontage.",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> Contexte {
        Contexte {
            micro_ouvert: true,
            qualite: Some(SignalQuality::Ok),
            signal: 4,
            bph_detecte: Some(21600),
            calibration_existante: false,
        }
    }

    #[test]
    fn parcours_complet() {
        let mut a = Assistant::default();
        let c = ok();
        assert!(a.suivante(&c)); // Micro
        assert!(a.suivante(&c)); // Placement
        assert!(a.suivante(&c)); // Ecoute
        assert!(a.suivante(&c)); // Cadence
        assert_eq!(a.etape(), Etape::Cadence);
        assert!(!a.suivante(&c), "cadence non confirmée");
        assert!(a.confirmer_cadence(21600));
        assert!(a.suivante(&c));
        a.choisir_calibre("ETA 2824-2", 28800, Some(51.0));
        assert_eq!(a.angle_levee, Some(51.0));
        assert_eq!(a.bph_confirme, Some(21600), "la cadence confirmée reste");
        assert!(a.suivante(&c));
        assert!(a.suivante(&c));
        assert_eq!(a.etape(), Etape::Fin);
        assert!((a.progression() - 1.0).abs() < 1e-6);
        assert!(!a.suivante(&c));
        a.precedente();
        assert_eq!(a.etape(), Etape::Calibration);
    }

    #[test]
    fn blocages_explicites() {
        let mut a = Assistant::default();
        a.suivante(&Contexte::default());
        assert!(
            a.peut_avancer(&Contexte::default()).is_err(),
            "pas de micro"
        );
        a.suivante(&ok());
        a.suivante(&ok());
        assert_eq!(a.etape(), Etape::Ecoute);
        for (q, signal) in [
            (Some(SignalQuality::Clipping), 4),
            (Some(SignalQuality::TooWeak), 4),
            (Some(SignalQuality::TooNoisy), 4),
            (None, 4),
            (Some(SignalQuality::Ok), 1),
        ] {
            let c = Contexte {
                qualite: q,
                signal,
                ..ok()
            };
            assert!(a.peut_avancer(&c).is_err(), "{q:?} {signal}");
        }
    }

    #[test]
    fn mesure_guidee() {
        assert_eq!(etape_mesure(false, 4, true), EtapeMesure::Regler);
        assert_eq!(etape_mesure(true, 3, false), EtapeMesure::Poser);
        assert_eq!(etape_mesure(true, 4, false), EtapeMesure::Stabiliser);
        assert_eq!(etape_mesure(true, 4, true), EtapeMesure::Resultat);
    }

    #[test]
    fn repart_des_reglages() {
        let p = Parametres {
            calibre: Some("NH35A".into()),
            angle_levee: 49.5,
            ..Parametres::default()
        };
        let a = Assistant::depuis(&p);
        assert_eq!(a.etape(), Etape::Bienvenue);
        assert_eq!((a.calibre, a.angle_levee), (p.calibre, Some(49.5)));
    }

    #[test]
    fn cadence_et_calibre() {
        let mut a = Assistant::default();
        assert!(!a.confirmer_cadence(5));
        assert!(!a.confirmer_cadence(80000));
        a.choisir_calibre("NH35A", 21600, Some(200.0));
        assert_eq!(a.angle_levee, None, "angle aberrant ignoré");
        assert_eq!(a.bph_confirme, Some(21600));
        a.precedente();
        assert_eq!(a.etape(), Etape::Bienvenue);
    }

    #[test]
    fn textes() {
        for e in Etape::TOUTES {
            assert!(!e.titre().is_empty());
            assert_eq!(Etape::TOUTES[e.rang()], e);
        }
        assert!(Assistant::conseil_calibration(&ok()).contains("NTP"));
        let c = Contexte {
            calibration_existante: true,
            ..ok()
        };
        assert!(Assistant::conseil_calibration(&c).contains("déjà"));
        assert_eq!(CONSEILS_PLACEMENT.len(), 5);
    }
}
