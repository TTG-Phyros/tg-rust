// SPDX-License-Identifier: GPL-2.0-only
//! Diagnostic en clair pour un débutant.
//!
//! Trois indicateurs sont jugés : la marche (s/j), le beat error (ms) et
//! l'amplitude (°). Chacun reçoit un [`Voyant`] (vert, orange, rouge), une
//! phrase d'explication et une action conseillée. Les seuils viennent de
//! `assets/seuils.toml` (sources en commentaires dans ce fichier) et peuvent
//! être surchargés par un fichier utilisateur.
//!
//! Aucun verdict n'est rendu tant que la mesure n'est pas stable (voir
//! [`Stabilite`]).
//!
//! ```
//! use tg_app::logique::diagnostic::*;
//! use tg_core::results::Measurement;
//! # fn main() -> Result<(), DiagError> {
//! let seuils = Seuils::charger(None)?;
//! let mut stab = Stabilite::nouvelle(&seuils);
//! for i in 0..=20 {
//!     stab.ajouter(PointStabilite { t_s: i as f64, marche_s_j: 3.0, beat_error_ms: 0.2,
//!                                   amplitude_deg: Some(280.0), signal: 4 });
//! }
//! let mesure = Measurement { rate_s_per_day: 3.0, beat_error_ms: 0.2, amplitude_deg: Some(280.0),
//!     bph: 21600, bph_guessed: false, period_s: 1.0 / 3.0, sigma_s: 0.0, effective_sample_rate: 44100.0 };
//! match diagnostiquer(&mesure, &Contexte::default(), &stab, &seuils) {
//!     Diagnostic::Verdicts(v) => assert!(v.iter().all(|x| x.voyant == Voyant::Vert)),
//!     Diagnostic::EnAttente { raison } => panic!("{raison}"),
//! }
//! # Ok(())
//! # }
//! ```

use std::collections::VecDeque;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use tg_core::results::Measurement;

/// Seuils par défaut intégrés au programme.
const SEUILS_DEFAUT: &str = include_str!("../../assets/seuils.toml");

/// Nombre minimal de points dans la fenêtre de stabilité.
pub const MIN_POINTS_STABILITE: usize = 3;

/// Erreur de chargement des seuils.
#[derive(Debug)]
pub enum DiagError {
    /// Le fichier utilisateur n'a pas pu être lu.
    Lecture {
        /// Chemin du fichier.
        chemin: PathBuf,
        /// Erreur d'entrée-sortie.
        source: std::io::Error,
    },
    /// Le TOML est mal formé ou contient une clé inconnue.
    Syntaxe(String),
    /// Une valeur est hors domaine (non finie, négative, seuils inversés).
    Invalide(String),
}

impl fmt::Display for DiagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiagError::Lecture { chemin, source } => {
                write!(f, "lecture de {} impossible : {source}", chemin.display())
            }
            DiagError::Syntaxe(m) => write!(f, "fichier de seuils mal formé : {m}"),
            DiagError::Invalide(m) => write!(f, "seuils invalides : {m}"),
        }
    }
}

impl std::error::Error for DiagError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DiagError::Lecture { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Seuils de marche, en s/j (valeur absolue).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeuilsMarche {
    /// Limite du vert, en s/j.
    pub vert: f64,
    /// Limite de l'orange, en s/j.
    pub orange: f64,
    /// Marge orange autour de la tolérance d'un calibre, en s/j.
    pub marge_orange_calibre: f64,
}

/// Seuils de beat error, en ms.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeuilsBeatError {
    /// Limite du vert, en ms.
    pub vert: f64,
    /// Limite de l'orange, en ms.
    pub orange: f64,
}

/// Seuils d'amplitude, en degrés (montre horizontale et remontée).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeuilsAmplitude {
    /// Amplitude minimale du vert, en °.
    pub vert_min: f64,
    /// Amplitude minimale de l'orange, en °.
    pub orange_min: f64,
    /// Amplitude maximale avant le rouge (rebattement), en °.
    pub max: f64,
    /// Baisse des minima en position verticale, en °.
    pub baisse_verticale: f64,
    /// Baisse des minima avec un remontage partiel, en °.
    pub baisse_remontage_partiel: f64,
}

/// Critères de stabilité de la mesure.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeuilsStabilite {
    /// Durée minimale de signal maximal (4), en s.
    pub duree_min_s: f64,
    /// Écart-type maximal de la marche sur la fenêtre, en s/j.
    pub ecart_type_max_marche: f64,
}

/// Ensemble des seuils du diagnostic.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seuils {
    /// Seuils de marche.
    pub marche: SeuilsMarche,
    /// Seuils de beat error.
    pub beat_error: SeuilsBeatError,
    /// Seuils d'amplitude.
    pub amplitude: SeuilsAmplitude,
    /// Critères de stabilité.
    pub stabilite: SeuilsStabilite,
}

impl Seuils {
    /// Charge les seuils intégrés, surchargés par le fichier utilisateur
    /// `chemin_utilisateur` s'il est fourni (seules ses clés présentes
    /// remplacent les valeurs par défaut).
    ///
    /// # Erreurs
    /// [`DiagError::Lecture`] si le fichier ne peut être lu,
    /// [`DiagError::Syntaxe`] s'il est mal formé ou contient une clé inconnue,
    /// [`DiagError::Invalide`] si une valeur est hors domaine.
    pub fn charger(chemin_utilisateur: Option<&Path>) -> Result<Seuils, DiagError> {
        match chemin_utilisateur {
            None => Self::avec_surcharge(""),
            Some(chemin) => {
                let texte =
                    std::fs::read_to_string(chemin).map_err(|source| DiagError::Lecture {
                        chemin: chemin.to_path_buf(),
                        source,
                    })?;
                Self::avec_surcharge(&texte)
            }
        }
    }

    fn avec_surcharge(utilisateur: &str) -> Result<Seuils, DiagError> {
        let syntaxe = |e: toml::de::Error| DiagError::Syntaxe(e.to_string());
        let mut base: toml::Value = toml::from_str(SEUILS_DEFAUT).map_err(syntaxe)?;
        let sur: toml::Value = toml::from_str(utilisateur).map_err(syntaxe)?;
        fusionner(&mut base, sur);
        let seuils: Seuils = base.try_into().map_err(syntaxe)?;
        seuils.valider()?;
        Ok(seuils)
    }

    fn valider(&self) -> Result<(), DiagError> {
        let m = &self.marche;
        let b = &self.beat_error;
        let a = &self.amplitude;
        let s = &self.stabilite;
        let toutes = [
            m.vert,
            m.orange,
            m.marge_orange_calibre,
            b.vert,
            b.orange,
            a.vert_min,
            a.orange_min,
            a.max,
            a.baisse_verticale,
            a.baisse_remontage_partiel,
            s.duree_min_s,
            s.ecart_type_max_marche,
        ];
        if toutes.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err(DiagError::Invalide(
                "toutes les valeurs doivent être finies et positives".into(),
            ));
        }
        if m.vert > m.orange || b.vert > b.orange {
            return Err(DiagError::Invalide(
                "le vert doit être inférieur ou égal à l'orange".into(),
            ));
        }
        if a.orange_min > a.vert_min || a.vert_min > a.max {
            return Err(DiagError::Invalide(
                "amplitude : il faut orange_min ≤ vert_min ≤ max".into(),
            ));
        }
        Ok(())
    }
}

/// Fusionne récursivement les tables de `sur` dans `base`.
fn fusionner(base: &mut toml::Value, sur: toml::Value) {
    match (base, sur) {
        (toml::Value::Table(b), toml::Value::Table(s)) => {
            for (cle, val) in s {
                match b.get_mut(&cle) {
                    Some(existant) => fusionner(existant, val),
                    None => {
                        b.insert(cle, val);
                    }
                }
            }
        }
        (b, s) => *b = s,
    }
}

/// Couleur du voyant ; l'ordre va du meilleur au pire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Voyant {
    /// Tout va bien.
    Vert,
    /// À surveiller.
    Orange,
    /// Problème.
    Rouge,
}

/// Indicateur jugé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Indicateur {
    /// Marche, en s/j.
    Marche,
    /// Beat error, en ms.
    BeatError,
    /// Amplitude, en °.
    Amplitude,
}

impl Indicateur {
    /// Libellé français de l'indicateur.
    pub fn libelle(self) -> &'static str {
        match self {
            Indicateur::Marche => "Marche",
            Indicateur::BeatError => "Beat error",
            Indicateur::Amplitude => "Amplitude",
        }
    }
}

/// Verdict sur un indicateur.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// Indicateur jugé.
    pub indicateur: Indicateur,
    /// Couleur du voyant.
    pub voyant: Voyant,
    /// Valeur jugée (s/j, ms ou °), `None` si non mesurable.
    pub valeur: Option<f64>,
    /// Explication en français clair.
    pub phrase: String,
    /// Action conseillée.
    pub action: String,
}

/// Orientation de la montre pendant la mesure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    /// À plat (cadran en haut ou en bas).
    #[default]
    Horizontale,
    /// Sur la tranche.
    Verticale,
}

/// État du remontage du ressort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Remontage {
    /// Ressort remonté complètement.
    Complet,
    /// Ressort partiellement remonté.
    Partiel,
    /// Inconnu (aucune baisse des seuils).
    #[default]
    Inconnu,
}

/// Contexte de la mesure.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Contexte {
    /// Orientation de la montre.
    pub orientation: Orientation,
    /// État du remontage.
    pub remontage: Remontage,
    /// Tolérance de marche du calibre `(min, max)` en s/j ; remplace les
    /// seuils génériques de marche. Ignorée si non finie ou si min > max.
    pub tolerance_marche: Option<(f64, f64)>,
}

/// Point de mesure horodaté pour l'évaluation de la stabilité.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointStabilite {
    /// Instant de la mesure, en s (base monotone).
    pub t_s: f64,
    /// Marche, en s/j.
    pub marche_s_j: f64,
    /// Beat error, en ms.
    pub beat_error_ms: f64,
    /// Amplitude, en °, si disponible.
    pub amplitude_deg: Option<f64>,
    /// Niveau de signal, de 0 (rien) à 4 (excellent).
    pub signal: u8,
}

/// État de stabilité de la mesure.
#[derive(Debug, Clone, PartialEq)]
pub enum EtatStabilite {
    /// Pas encore stable ; la raison est expliquée en clair.
    EnAttente {
        /// Explication pour l'utilisateur.
        raison: String,
    },
    /// Mesure stable.
    Stable {
        /// Durée de signal maximal, en s.
        duree_s: f64,
        /// Écart-type de la marche sur la fenêtre, en s/j.
        ecart_type_marche: f64,
    },
}

/// Accumulateur de mesures pour décider si la mesure est stable.
///
/// Stable si le signal vaut 4 sans interruption depuis au moins
/// `duree_min_s`, avec au moins [`MIN_POINTS_STABILITE`] points dans la
/// fenêtre glissante `[t − duree_min_s, t]` et un écart-type de la marche
/// sur cette fenêtre au plus égal à `ecart_type_max_marche`.
#[derive(Debug, Clone)]
pub struct Stabilite {
    duree_min_s: f64,
    ecart_type_max: f64,
    fenetre: VecDeque<PointStabilite>,
    debut_signal_max: Option<f64>,
    dernier: Option<(f64, u8)>,
}

impl Stabilite {
    /// Crée un accumulateur vide avec les critères de `seuils.stabilite`.
    pub fn nouvelle(seuils: &Seuils) -> Stabilite {
        Stabilite {
            duree_min_s: seuils.stabilite.duree_min_s,
            ecart_type_max: seuils.stabilite.ecart_type_max_marche,
            fenetre: VecDeque::new(),
            debut_signal_max: None,
            dernier: None,
        }
    }

    /// Oublie toutes les mesures (changement de montre ou de position).
    pub fn reinitialiser(&mut self) {
        self.fenetre.clear();
        self.debut_signal_max = None;
        self.dernier = None;
    }

    /// Ajoute une mesure. Un instant non fini est ignoré ; un retour en
    /// arrière du temps réinitialise l'accumulateur.
    pub fn ajouter(&mut self, p: PointStabilite) {
        if !p.t_s.is_finite() {
            return;
        }
        if matches!(self.dernier, Some((t, _)) if p.t_s < t) {
            self.reinitialiser();
        }
        self.dernier = Some((p.t_s, p.signal));
        if p.signal < 4 {
            self.fenetre.clear();
            self.debut_signal_max = None;
            return;
        }
        self.debut_signal_max.get_or_insert(p.t_s);
        self.fenetre.push_back(p);
        while self
            .fenetre
            .front()
            .is_some_and(|f| f.t_s < p.t_s - self.duree_min_s)
        {
            self.fenetre.pop_front();
        }
    }

    /// État courant de la stabilité.
    pub fn etat(&self) -> EtatStabilite {
        let attente = |raison: String| EtatStabilite::EnAttente { raison };
        let (t, signal) = match self.dernier {
            None => return attente("Aucune mesure reçue pour l'instant.".into()),
            Some(d) => d,
        };
        if signal < 4 {
            return attente(
                "Signal insuffisant : rapprochez le micro de la montre et évitez les bruits."
                    .into(),
            );
        }
        let duree = t - self.debut_signal_max.unwrap_or(t);
        if duree < self.duree_min_s {
            return attente(format!(
                "Stabilisation en cours : encore {} s sans toucher la montre.",
                (self.duree_min_s - duree).ceil()
            ));
        }
        if self.fenetre.len() < MIN_POINTS_STABILITE {
            return attente("Pas encore assez de mesures pour juger.".into());
        }
        let n = self.fenetre.len() as f64;
        let moyenne = self.fenetre.iter().map(|p| p.marche_s_j).sum::<f64>() / n;
        let variance = self
            .fenetre
            .iter()
            .map(|p| (p.marche_s_j - moyenne).powi(2))
            .sum::<f64>()
            / n;
        let ecart = variance.sqrt();
        // NaN (marche non finie dans la fenêtre) compte comme instable.
        if ecart.is_nan() || ecart > self.ecart_type_max {
            return attente(format!(
                "La marche varie encore trop (écart-type {} s/j) : attendez sans toucher la montre.",
                fr(ecart, 1)
            ));
        }
        EtatStabilite::Stable {
            duree_s: duree,
            ecart_type_marche: ecart,
        }
    }
}

/// Résultat du diagnostic.
#[derive(Debug, Clone, PartialEq)]
pub enum Diagnostic {
    /// Mesure pas encore stable : aucun verdict.
    EnAttente {
        /// Explication pour l'utilisateur.
        raison: String,
    },
    /// Verdicts dans l'ordre marche, beat error, amplitude.
    Verdicts(Vec<Verdict>),
}

/// Rend le diagnostic d'une mesure, seulement si `stabilite` est stable.
pub fn diagnostiquer(
    mesure: &Measurement,
    contexte: &Contexte,
    stabilite: &Stabilite,
    seuils: &Seuils,
) -> Diagnostic {
    match stabilite.etat() {
        EtatStabilite::EnAttente { raison } => Diagnostic::EnAttente { raison },
        EtatStabilite::Stable { .. } => Diagnostic::Verdicts(vec![
            verdict_marche(mesure.rate_s_per_day, contexte, &seuils.marche),
            verdict_beat_error(mesure.beat_error_ms, &seuils.beat_error),
            verdict_amplitude(mesure.amplitude_deg, contexte, &seuils.amplitude),
        ]),
    }
}

/// Couleur que le diagnostic donnerait à `valeur` (s/j, ms ou °) : sert à
/// dessiner les zones des jauges avec exactement les mêmes seuils.
pub fn voyant_de(
    indicateur: Indicateur,
    valeur: f64,
    contexte: &Contexte,
    seuils: &Seuils,
) -> Voyant {
    match indicateur {
        Indicateur::Marche => verdict_marche(valeur, contexte, &seuils.marche).voyant,
        Indicateur::BeatError => verdict_beat_error(valeur, &seuils.beat_error).voyant,
        Indicateur::Amplitude => {
            verdict_amplitude(Some(valeur), contexte, &seuils.amplitude).voyant
        }
    }
}

/// Formate un nombre à la française (virgule décimale).
fn fr(v: f64, decimales: usize) -> String {
    format!("{v:.decimales$}").replace('.', ",")
}

fn verdict(
    indicateur: Indicateur,
    voyant: Voyant,
    valeur: Option<f64>,
    phrase: String,
    action: &str,
) -> Verdict {
    Verdict {
        indicateur,
        voyant,
        valeur,
        phrase,
        action: action.to_string(),
    }
}

const RIEN: &str = "Rien à faire.";
const NON_MESURABLE: &str =
    "Vérifiez le placement du micro et le niveau du signal, puis refaites la mesure.";

fn verdict_marche(r: f64, ctx: &Contexte, s: &SeuilsMarche) -> Verdict {
    let i = Indicateur::Marche;
    if !r.is_finite() {
        return verdict(
            i,
            Voyant::Orange,
            None,
            "La marche n'a pas pu être mesurée.".into(),
            NON_MESURABLE,
        );
    }
    let sens = if r > 0.0 {
        format!("La montre avance de {} s/j", fr(r, 1))
    } else if r < 0.0 {
        format!("La montre retarde de {} s/j", fr(-r, 1))
    } else {
        "La montre est exactement à l'heure (0 s/j)".to_string()
    };
    let tolerance = ctx
        .tolerance_marche
        .filter(|(min, max)| min.is_finite() && max.is_finite() && min <= max);
    let (voyant, precision) = match tolerance {
        Some((min, max)) => {
            let borne = format!("tolérance du calibre : {} à {} s/j", fr(min, 0), fr(max, 0));
            let v = if (min..=max).contains(&r) {
                Voyant::Vert
            } else if (min - s.marge_orange_calibre..=max + s.marge_orange_calibre).contains(&r) {
                Voyant::Orange
            } else {
                Voyant::Rouge
            };
            (v, borne)
        }
        None => {
            let v = if r.abs() <= s.vert {
                Voyant::Vert
            } else if r.abs() <= s.orange {
                Voyant::Orange
            } else {
                Voyant::Rouge
            };
            (v, format!("repère usuel : ±{} s/j", fr(s.vert, 0)))
        }
    };
    let (jugement, action) = match voyant {
        Voyant::Vert => ("c'est bien", RIEN),
        Voyant::Orange => (
            "c'est un peu trop",
            "Mesurez aussi dans d'autres positions ; un horloger peut ajuster la marche lors d'un réglage.",
        ),
        Voyant::Rouge => (
            "c'est beaucoup trop",
            "Un réglage ou une révision est nécessaire ; si la montre a été près d'un aimant, faites-la démagnétiser.",
        ),
    };
    verdict(
        i,
        voyant,
        Some(r),
        format!("{sens} ({precision}) : {jugement}."),
        action,
    )
}

fn verdict_beat_error(b: f64, s: &SeuilsBeatError) -> Verdict {
    let i = Indicateur::BeatError;
    if !b.is_finite() {
        return verdict(
            i,
            Voyant::Orange,
            None,
            "Le beat error n'a pas pu être mesuré.".into(),
            NON_MESURABLE,
        );
    }
    let b = b.abs();
    let v = fr(b, 1);
    if b <= s.vert {
        verdict(
            i,
            Voyant::Vert,
            Some(b),
            format!("Le tic et le tac sont bien équilibrés ({v} ms)."),
            RIEN,
        )
    } else if b <= s.orange {
        verdict(
            i,
            Voyant::Orange,
            Some(b),
            format!("Le tic et le tac sont un peu déséquilibrés ({v} ms)."),
            "Ce n'est pas grave en soi ; un horloger peut corriger le repère lors d'une révision.",
        )
    } else {
        verdict(
            i,
            Voyant::Rouge,
            Some(b),
            format!("Le tic et le tac sont nettement déséquilibrés ({v} ms)."),
            "Faites corriger le repère par un horloger : un fort déséquilibre peut empêcher la montre de repartir seule.",
        )
    }
}

fn verdict_amplitude(a: Option<f64>, ctx: &Contexte, s: &SeuilsAmplitude) -> Verdict {
    let i = Indicateur::Amplitude;
    let a = match a.filter(|a| a.is_finite()) {
        Some(a) => a,
        None => {
            return verdict(
                i,
                Voyant::Orange,
                None,
                "Amplitude non mesurable.".into(),
                "Vérifiez l'angle de levée et le placement du micro.",
            )
        }
    };
    let mut baisse = 0.0;
    if ctx.orientation == Orientation::Verticale {
        baisse += s.baisse_verticale;
    }
    if ctx.remontage == Remontage::Partiel {
        baisse += s.baisse_remontage_partiel;
    }
    let v = fr(a, 0);
    let remonter = "Remontez complètement la montre et refaites la mesure ; si l'amplitude reste basse, une révision est à envisager.";
    if a > s.max {
        verdict(
            i,
            Voyant::Rouge,
            Some(a),
            format!("L'amplitude est trop élevée ({v}°) : le balancier risque de rebattre (heurter la fourchette)."),
            "Vérifiez l'angle de levée saisi ; si la valeur se confirme, consultez un horloger.",
        )
    } else if a >= s.vert_min - baisse {
        verdict(
            i,
            Voyant::Vert,
            Some(a),
            format!("L'amplitude est bonne ({v}°)."),
            RIEN,
        )
    } else if a >= s.orange_min - baisse {
        let action = if ctx.remontage == Remontage::Complet {
            "Surveillez-la ; si elle reste à ce niveau, une révision (nettoyage et huilage) est à envisager."
        } else {
            remonter
        };
        verdict(
            i,
            Voyant::Orange,
            Some(a),
            format!("L'amplitude est un peu faible ({v}°)."),
            action,
        )
    } else {
        verdict(
            i,
            Voyant::Rouge,
            Some(a),
            format!("L'amplitude est faible ({v}°)."),
            remonter,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seuils() -> Seuils {
        Seuils::charger(None).unwrap()
    }

    fn mesure(r: f64, b: f64, a: Option<f64>) -> Measurement {
        Measurement {
            rate_s_per_day: r,
            beat_error_ms: b,
            amplitude_deg: a,
            bph: 21600,
            bph_guessed: false,
            period_s: 1.0 / 3.0,
            sigma_s: 0.0,
            effective_sample_rate: 44100.0,
        }
    }

    #[test]
    fn voyant_de_suit_les_seuils() {
        let s = seuils();
        let c = Contexte::default();
        assert_eq!(voyant_de(Indicateur::Marche, 5.0, &c, &s), Voyant::Vert);
        assert_eq!(voyant_de(Indicateur::Marche, -20.0, &c, &s), Voyant::Orange);
        assert_eq!(voyant_de(Indicateur::Marche, 40.0, &c, &s), Voyant::Rouge);
        assert_eq!(voyant_de(Indicateur::BeatError, 0.4, &c, &s), Voyant::Vert);
        assert_eq!(voyant_de(Indicateur::BeatError, 2.0, &c, &s), Voyant::Rouge);
        assert_eq!(
            voyant_de(Indicateur::Amplitude, 230.0, &c, &s),
            Voyant::Orange
        );
        let debout = Contexte {
            orientation: Orientation::Verticale,
            ..c
        };
        assert_eq!(
            voyant_de(Indicateur::Amplitude, 230.0, &debout, &s),
            Voyant::Vert
        );
    }

    fn point(t: f64, marche: f64, signal: u8) -> PointStabilite {
        PointStabilite {
            t_s: t,
            marche_s_j: marche,
            beat_error_ms: 0.1,
            amplitude_deg: None,
            signal,
        }
    }

    fn stable() -> Stabilite {
        let mut s = Stabilite::nouvelle(&seuils());
        for i in 0..=20 {
            s.ajouter(point(i as f64 * 0.5, 0.0, 4));
        }
        s
    }

    fn voyants(m: Measurement, ctx: Contexte) -> Vec<Voyant> {
        match diagnostiquer(&m, &ctx, &stable(), &seuils()) {
            Diagnostic::Verdicts(v) => v.iter().map(|x| x.voyant).collect(),
            Diagnostic::EnAttente { raison } => panic!("attente : {raison}"),
        }
    }

    const E: f64 = 1e-9;

    #[test]
    fn defauts_documentes() {
        // Action
        let s = seuils();
        // Assertion
        assert_eq!((s.marche.vert, s.marche.orange), (10.0, 30.0));
        assert_eq!((s.beat_error.vert, s.beat_error.orange), (0.6, 1.2));
        assert_eq!(
            (
                s.amplitude.vert_min,
                s.amplitude.orange_min,
                s.amplitude.max
            ),
            (250.0, 200.0, 330.0)
        );
        assert_eq!(s.stabilite.duree_min_s, 10.0);
        assert_eq!(s.stabilite.ecart_type_max_marche, 1.0);
    }

    #[test]
    fn marche_limites_exactes() {
        // Préparation
        let ctx = Contexte::default();
        let cas = [
            (10.0 - E, Voyant::Vert),
            (10.0, Voyant::Vert),
            (10.0 + E, Voyant::Orange),
            (-10.0, Voyant::Vert),
            (-10.0 - E, Voyant::Orange),
            (30.0 - E, Voyant::Orange),
            (30.0, Voyant::Orange),
            (30.0 + E, Voyant::Rouge),
            (-30.0 - E, Voyant::Rouge),
        ];
        for (r, attendu) in cas {
            // Action
            let v = voyants(mesure(r, 0.0, Some(280.0)), ctx);
            // Assertion
            assert_eq!(v[0], attendu, "marche {r}");
        }
    }

    #[test]
    fn beat_error_limites_exactes() {
        let cas = [
            (0.6 - E, Voyant::Vert),
            (0.6, Voyant::Vert),
            (0.6 + E, Voyant::Orange),
            (1.2 - E, Voyant::Orange),
            (1.2, Voyant::Orange),
            (1.2 + E, Voyant::Rouge),
            (-0.5, Voyant::Vert),
        ];
        for (b, attendu) in cas {
            let v = voyants(mesure(0.0, b, Some(280.0)), Contexte::default());
            assert_eq!(v[1], attendu, "beat error {b}");
        }
    }

    #[test]
    fn amplitude_limites_exactes_horizontale() {
        let cas = [
            (330.0 + E, Voyant::Rouge),
            (330.0, Voyant::Vert),
            (250.0 + E, Voyant::Vert),
            (250.0, Voyant::Vert),
            (250.0 - E, Voyant::Orange),
            (200.0 + E, Voyant::Orange),
            (200.0, Voyant::Orange),
            (200.0 - E, Voyant::Rouge),
        ];
        for (a, attendu) in cas {
            let v = voyants(mesure(0.0, 0.0, Some(a)), Contexte::default());
            assert_eq!(v[2], attendu, "amplitude {a}");
        }
    }

    #[test]
    fn amplitude_baisse_verticale_et_partielle() {
        // Préparation
        let vert = Contexte {
            orientation: Orientation::Verticale,
            ..Contexte::default()
        };
        let partiel = Contexte {
            remontage: Remontage::Partiel,
            ..Contexte::default()
        };
        let les_deux = Contexte {
            orientation: Orientation::Verticale,
            remontage: Remontage::Partiel,
            ..Contexte::default()
        };
        // Action / Assertion
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(220.0)), vert)[2],
            Voyant::Vert
        );
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(220.0 - E)), vert)[2],
            Voyant::Orange
        );
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(170.0)), vert)[2],
            Voyant::Orange
        );
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(170.0 - E)), vert)[2],
            Voyant::Rouge
        );
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(230.0)), partiel)[2],
            Voyant::Vert
        );
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(230.0 - E)), partiel)[2],
            Voyant::Orange
        );
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(200.0)), les_deux)[2],
            Voyant::Vert
        );
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(150.0 - E)), les_deux)[2],
            Voyant::Rouge
        );
        // Le maximum ne baisse pas.
        assert_eq!(
            voyants(mesure(0.0, 0.0, Some(330.0 + E)), les_deux)[2],
            Voyant::Rouge
        );
    }

    #[test]
    fn amplitude_faible_conseille_de_remonter() {
        // Préparation
        let m = mesure(0.0, 0.0, Some(230.0));
        // Action
        let d = diagnostiquer(&m, &Contexte::default(), &stable(), &seuils());
        let complet = Contexte {
            remontage: Remontage::Complet,
            ..Contexte::default()
        };
        let d2 = diagnostiquer(&m, &complet, &stable(), &seuils());
        // Assertion
        let Diagnostic::Verdicts(v) = d else { panic!() };
        assert!(v[2].action.starts_with("Remontez complètement la montre"));
        let Diagnostic::Verdicts(v2) = d2 else {
            panic!()
        };
        assert!(v2[2].action.contains("révision"));
        assert!(!v2[2].action.starts_with("Remontez"));
    }

    #[test]
    fn valeurs_non_finies() {
        // Préparation
        let m = mesure(f64::NAN, f64::INFINITY, Some(f64::NAN));
        // Action
        let Diagnostic::Verdicts(v) = diagnostiquer(&m, &Contexte::default(), &stable(), &seuils())
        else {
            panic!()
        };
        // Assertion
        assert!(v
            .iter()
            .all(|x| x.voyant == Voyant::Orange && x.valeur.is_none()));
        assert_eq!(
            v[2].action,
            "Vérifiez l'angle de levée et le placement du micro."
        );
        assert_eq!(
            voyants(mesure(f64::NEG_INFINITY, 0.0, None), Contexte::default()),
            vec![Voyant::Orange, Voyant::Vert, Voyant::Orange]
        );
    }

    #[test]
    fn tolerance_calibre_remplace_generique() {
        // Préparation (tolérance −10/+30 s/j, marge 20 s/j)
        let ctx = Contexte {
            tolerance_marche: Some((-10.0, 30.0)),
            ..Contexte::default()
        };
        let cas = [
            (30.0, Voyant::Vert),
            (30.0 + E, Voyant::Orange),
            (-10.0, Voyant::Vert),
            (-10.0 - E, Voyant::Orange),
            (50.0, Voyant::Orange),
            (50.0 + E, Voyant::Rouge),
            (-30.0 - E, Voyant::Rouge),
        ];
        for (r, attendu) in cas {
            assert_eq!(
                voyants(mesure(r, 0.0, Some(280.0)), ctx)[0],
                attendu,
                "marche {r}"
            );
        }
        // Tolérance incohérente ignorée.
        let inv = Contexte {
            tolerance_marche: Some((5.0, -5.0)),
            ..Contexte::default()
        };
        assert_eq!(
            voyants(mesure(10.0, 0.0, Some(280.0)), inv)[0],
            Voyant::Vert
        );
        let nan = Contexte {
            tolerance_marche: Some((f64::NAN, 5.0)),
            ..Contexte::default()
        };
        assert_eq!(
            voyants(mesure(10.0, 0.0, Some(280.0)), nan)[0],
            Voyant::Vert
        );
    }

    #[test]
    fn phrases_en_clair() {
        let Diagnostic::Verdicts(v) = diagnostiquer(
            &mesure(-12.34, 0.7, Some(180.0)),
            &Contexte::default(),
            &stable(),
            &seuils(),
        ) else {
            panic!()
        };
        assert!(v[0].phrase.contains("retarde de 12,3 s/j"));
        assert!(v[1].phrase.contains("0,7 ms"));
        assert!(v[2].phrase.contains("180°"));
        let Diagnostic::Verdicts(v) = diagnostiquer(
            &mesure(0.0, 0.0, Some(340.0)),
            &Contexte::default(),
            &stable(),
            &seuils(),
        ) else {
            panic!()
        };
        assert!(v[0].phrase.contains("exactement"));
        assert!(v[2].phrase.contains("rebattre"));
    }

    #[test]
    fn pas_de_verdict_sans_stabilite() {
        // Préparation
        let s = Stabilite::nouvelle(&seuils());
        // Action
        let d = diagnostiquer(
            &mesure(0.0, 0.0, Some(280.0)),
            &Contexte::default(),
            &s,
            &seuils(),
        );
        // Assertion
        assert!(matches!(d, Diagnostic::EnAttente { .. }));
    }

    #[test]
    fn stabilite_duree_limite() {
        // Préparation : signal 4 de t = 0 à t = 10 - ε, puis t = 10.
        let mut s = Stabilite::nouvelle(&seuils());
        for i in 0..10 {
            s.ajouter(point(i as f64, 1.0, 4));
        }
        s.ajouter(point(10.0 - E, 1.0, 4));
        // Assertion
        assert!(matches!(s.etat(), EtatStabilite::EnAttente { .. }));
        // Action
        s.ajouter(point(10.0, 1.0, 4));
        // Assertion
        assert_eq!(
            s.etat(),
            EtatStabilite::Stable {
                duree_s: 10.0,
                ecart_type_marche: 0.0
            }
        );
    }

    #[test]
    fn stabilite_pas_assez_de_points() {
        // Préparation : deux points espacés de 15 s.
        let mut s = Stabilite::nouvelle(&seuils());
        s.ajouter(point(0.0, 1.0, 4));
        s.ajouter(point(15.0, 1.0, 4));
        // Action
        let e = s.etat();
        // Assertion
        let EtatStabilite::EnAttente { raison } = e else {
            panic!()
        };
        assert!(raison.contains("assez"));
    }

    #[test]
    fn stabilite_signal_insuffisant() {
        // Préparation
        let mut s = stable();
        // Action
        s.ajouter(point(11.0, 0.0, 3));
        // Assertion
        let EtatStabilite::EnAttente { raison } = s.etat() else {
            panic!()
        };
        assert!(raison.contains("Signal"));
        // Le signal revient : il faut à nouveau 10 s.
        s.ajouter(point(12.0, 0.0, 4));
        assert!(matches!(s.etat(), EtatStabilite::EnAttente { .. }));
    }

    #[test]
    fn stabilite_dispersion() {
        // Préparation : alternance ±1 → écart-type 1 (limite), puis ±1,1.
        let mut s = Stabilite::nouvelle(&seuils());
        for i in 0..=20 {
            s.ajouter(point(i as f64, if i % 2 == 0 { 1.0 } else { -1.0 }, 4));
        }
        let EtatStabilite::Stable {
            ecart_type_marche, ..
        } = s.etat()
        else {
            panic!("{:?}", s.etat())
        };
        assert!(ecart_type_marche <= 1.0);
        let mut s2 = Stabilite::nouvelle(&seuils());
        for i in 0..=20 {
            s2.ajouter(point(i as f64, if i % 2 == 0 { 1.1 } else { -1.1 }, 4));
        }
        // Assertion
        let EtatStabilite::EnAttente { raison } = s2.etat() else {
            panic!()
        };
        assert!(raison.contains("varie"));
    }

    #[test]
    fn stabilite_fenetre_glissante() {
        // Préparation : dispersion forte au début, puis 11 s de calme.
        let mut s = Stabilite::nouvelle(&seuils());
        for i in 0..10 {
            s.ajouter(point(i as f64, if i % 2 == 0 { 20.0 } else { -20.0 }, 4));
        }
        assert!(matches!(s.etat(), EtatStabilite::EnAttente { .. }));
        // Action
        for i in 10..=21 {
            s.ajouter(point(i as f64, 5.0, 4));
        }
        // Assertion : les points anciens sont sortis de la fenêtre.
        assert!(matches!(s.etat(), EtatStabilite::Stable { duree_s, .. } if duree_s == 21.0));
    }

    #[test]
    fn stabilite_nan_et_saut_arriere() {
        // Préparation
        let mut s = stable();
        // Action : temps non fini ignoré, marche NaN rend instable.
        s.ajouter(point(f64::NAN, 0.0, 4));
        assert!(matches!(s.etat(), EtatStabilite::Stable { .. }));
        s.ajouter(point(10.5, f64::NAN, 4));
        assert!(matches!(s.etat(), EtatStabilite::EnAttente { .. }));
        // Retour en arrière du temps : réinitialisation.
        let mut s = stable();
        s.ajouter(point(1.0, 0.0, 4));
        assert!(matches!(s.etat(), EtatStabilite::EnAttente { .. }));
        s.reinitialiser();
        let EtatStabilite::EnAttente { raison } = s.etat() else {
            panic!()
        };
        assert!(raison.contains("Aucune"));
    }

    #[test]
    fn surcharge_partielle() {
        // Préparation
        let texte = "[marche]\nvert = 5\n[amplitude]\nbaisse_verticale = 40.0\n";
        // Action
        let s = Seuils::avec_surcharge(texte).unwrap();
        // Assertion
        assert_eq!(s.marche.vert, 5.0);
        assert_eq!(s.marche.orange, 30.0);
        assert_eq!(s.amplitude.baisse_verticale, 40.0);
        assert_eq!(s.beat_error, seuils().beat_error);
    }

    #[test]
    fn surcharge_corrompue_ou_invalide() {
        assert!(matches!(
            Seuils::avec_surcharge("[marche\nvert="),
            Err(DiagError::Syntaxe(_))
        ));
        assert!(matches!(
            Seuils::avec_surcharge("[marche]\nvret = 3.0"),
            Err(DiagError::Syntaxe(_))
        ));
        assert!(matches!(
            Seuils::avec_surcharge("[marche]\nvert = \"dix\""),
            Err(DiagError::Syntaxe(_))
        ));
        assert!(matches!(
            Seuils::avec_surcharge("[marche]\nvert = 50.0"),
            Err(DiagError::Invalide(_))
        ));
        assert!(matches!(
            Seuils::avec_surcharge("[marche]\nvert = -1.0"),
            Err(DiagError::Invalide(_))
        ));
        assert!(matches!(
            Seuils::avec_surcharge("[marche]\nvert = nan"),
            Err(DiagError::Invalide(_))
        ));
        assert!(matches!(
            Seuils::avec_surcharge("[amplitude]\nmax = 240.0"),
            Err(DiagError::Invalide(_))
        ));
        assert!(matches!(
            Seuils::avec_surcharge("marche = 3"),
            Err(DiagError::Syntaxe(_))
        ));
    }

    #[test]
    fn charger_fichier() {
        // Préparation
        let dir = std::env::temp_dir().join(format!("tg-seuils-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let chemin = dir.join("seuils.toml");
        std::fs::write(&chemin, "[beat_error]\nvert = 0.5\n").unwrap();
        // Action
        let s = Seuils::charger(Some(&chemin)).unwrap();
        let absent = Seuils::charger(Some(&dir.join("absent.toml")));
        // Assertion
        assert_eq!(s.beat_error.vert, 0.5);
        let err = absent.unwrap_err();
        assert!(matches!(err, DiagError::Lecture { .. }));
        assert!(std::error::Error::source(&err).is_some());
        assert!(err.to_string().contains("absent.toml"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn libelles() {
        assert_eq!(Indicateur::Marche.libelle(), "Marche");
        assert_eq!(Indicateur::BeatError.libelle(), "Beat error");
        assert_eq!(Indicateur::Amplitude.libelle(), "Amplitude");
        assert!(Voyant::Vert < Voyant::Orange && Voyant::Orange < Voyant::Rouge);
        assert!(DiagError::Invalide("x".into()).to_string().contains("x"));
        assert!(DiagError::Syntaxe("y".into()).to_string().contains("y"));
    }
}
