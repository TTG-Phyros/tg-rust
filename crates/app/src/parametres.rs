// SPDX-License-Identifier: GPL-2.0-only
//! Paramètres de l'application (fichier TOML dans le dossier de
//! configuration de l'utilisateur).
//!
//! Équivalent enrichi de `legacy/src/config.c` (fichier `tg-timer.ini`) :
//! tg ne sauvegardait que le BPH, l'angle de levée, la calibration et le
//! mode light. On y ajoute le choix du micro et de la fréquence, les
//! serveurs NTP, la cible de calibration, le calibre, etc. Comme tg, une
//! valeur hors plage est remplacée par sa valeur par défaut au chargement.
//!
//! ```
//! use tg_app::parametres::Parametres;
//! let p = Parametres::default();
//! let texte = p.vers_toml().unwrap();
//! let relu = Parametres::depuis_toml(&texte).unwrap();
//! assert_eq!(p, relu);
//! ```

use crate::logique::calibres::{BaseCalibres, Calibre};
use crate::logique::historique::Montre;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
use tg_core::bph::is_valid_bph;
use tg_core::results::{Settings, DEFAULT_LIFT_ANGLE, MAX_CAL_PPM, MAX_LIFT_ANGLE, MIN_LIFT_ANGLE};

/// Nom du dossier de l'application dans les dossiers de l'utilisateur.
pub const DOSSIER_APPLI: &str = "tg-rust";

/// Erreurs de lecture ou d'écriture des paramètres.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParametresError {
    /// Fichier illisible ou impossible à écrire.
    Io(String),
    /// Contenu TOML invalide.
    Format(String),
}

impl fmt::Display for ParametresError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParametresError::Io(m) => write!(f, "fichier de paramètres inaccessible : {m}"),
            ParametresError::Format(m) => write!(f, "fichier de paramètres invalide : {m}"),
        }
    }
}

impl std::error::Error for ParametresError {}

/// Thème de l'interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Toujours clair.
    Clair,
    /// Toujours sombre.
    Sombre,
    /// Suit le thème clair ou sombre du système (une valeur inconnue du
    /// fichier revient à celle-ci ; serde la veut en dernier).
    #[default]
    #[serde(other)]
    Systeme,
}

/// Paramètres persistants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Parametres {
    /// Nom du périphérique d'entrée (micro) ; `None` = entrée par défaut.
    pub peripherique: Option<String>,
    /// Fréquence d'échantillonnage demandée, en Hz ; `None` = automatique
    /// (44 100 Hz si possible).
    pub frequence: Option<u32>,
    /// Cadence imposée, en bph ; `None` = détection automatique.
    pub bph: Option<u32>,
    /// Angle de levée, en degrés (10 à 90).
    pub angle_levee: f64,
    /// Mode « light » de tg (moins de calcul, moins précis).
    pub light: bool,
    /// Nom du calibre choisi.
    pub calibre: Option<String>,
    /// Fiche de la montre à mesurer (identifiant dans l'historique).
    pub montre: Option<i64>,
    /// Correction manuelle de la carte son, en ppm (remplace la calibration
    /// sauvegardée si renseignée ; équivalent du réglage `cal` de tg).
    pub cal_manuelle_ppm: Option<f64>,
    /// Serveurs NTP interrogés pour la calibration.
    pub serveurs_ntp: Vec<String>,
    /// Incertitude visée pour la calibration NTP, en s/j.
    pub cible_ntp_s_j: f64,
    /// Intervalle entre deux salves NTP, en secondes.
    pub intervalle_salves_s: f64,
    /// Durée maximale d'une calibration NTP, en secondes.
    pub duree_max_ntp_s: f64,
    /// Âge au-delà duquel on propose de recalibrer, en jours.
    pub age_max_calibration_jours: f64,
    /// Durée de stabilisation par position (test multi-positions), en s.
    pub stabilisation_s: f64,
    /// Durée de mesure par position (test multi-positions), en s.
    pub mesure_position_s: f64,
    /// Dossier des enregistrements WAV ; `None` = dossier par défaut.
    pub dossier_enregistrements: Option<PathBuf>,
    /// Fichier de seuils du diagnostic personnalisé.
    pub fichier_seuils: Option<PathBuf>,
    /// Vrai quand l'assistant de première utilisation a été terminé.
    pub assistant_termine: bool,
    /// Thème de l'interface.
    pub theme: Theme,
}

impl Default for Parametres {
    fn default() -> Self {
        Parametres {
            peripherique: None,
            frequence: None,
            bph: None,
            angle_levee: DEFAULT_LIFT_ANGLE,
            light: false,
            calibre: None,
            montre: None,
            cal_manuelle_ppm: None,
            serveurs_ntp: vec!["pool.ntp.org".into()],
            cible_ntp_s_j: 0.3,
            intervalle_salves_s: 300.0,
            duree_max_ntp_s: 7200.0,
            age_max_calibration_jours: 30.0,
            stabilisation_s: 20.0,
            mesure_position_s: 30.0,
            dossier_enregistrements: None,
            fichier_seuils: None,
            assistant_termine: false,
            theme: Theme::Systeme,
        }
    }
}

fn dans(x: f64, min: f64, max: f64) -> bool {
    x >= min && x <= max
}

impl Parametres {
    /// Remplace chaque valeur hors plage par sa valeur par défaut (comme
    /// `load_config()` + `init_main_window()` de tg).
    pub fn valider(mut self) -> Self {
        let d = Parametres::default();
        if self.bph.is_some_and(|b| !is_valid_bph(b)) {
            self.bph = None;
        }
        if !dans(self.angle_levee, MIN_LIFT_ANGLE, MAX_LIFT_ANGLE) {
            self.angle_levee = d.angle_levee;
        }
        if self
            .frequence
            .is_some_and(|f| tg_core::dsp::check_sample_rate(f).is_err())
        {
            self.frequence = None;
        }
        if self
            .cal_manuelle_ppm
            .is_some_and(|c| !dans(c, -MAX_CAL_PPM, MAX_CAL_PPM))
        {
            self.cal_manuelle_ppm = None;
        }
        self.serveurs_ntp.retain(|s| !s.trim().is_empty());
        if self.serveurs_ntp.is_empty() {
            self.serveurs_ntp = d.serveurs_ntp.clone();
        }
        if !dans(self.cible_ntp_s_j, 0.01, 10.0) {
            self.cible_ntp_s_j = d.cible_ntp_s_j;
        }
        if !dans(self.intervalle_salves_s, 10.0, 3600.0) {
            self.intervalle_salves_s = d.intervalle_salves_s;
        }
        if !dans(self.duree_max_ntp_s, 60.0, 86400.0) {
            self.duree_max_ntp_s = d.duree_max_ntp_s;
        }
        if !dans(self.age_max_calibration_jours, 1.0, 3650.0) {
            self.age_max_calibration_jours = d.age_max_calibration_jours;
        }
        if !dans(self.stabilisation_s, 0.0, 600.0) {
            self.stabilisation_s = d.stabilisation_s;
        }
        if !dans(self.mesure_position_s, 5.0, 3600.0) {
            self.mesure_position_s = d.mesure_position_s;
        }
        self
    }

    /// Retient un calibre du catalogue avec sa cadence et son angle de levée
    /// (s'ils sont valables). `None` : hors catalogue, les réglages restent.
    pub fn choisir_calibre(&mut self, calibre: Option<&Calibre>) {
        self.calibre = calibre.map(|c| c.nom.clone());
        let Some(c) = calibre else { return };
        if is_valid_bph(c.bph) {
            self.bph = Some(c.bph);
        }
        if let Some(a) = c
            .angle_levee
            .filter(|a| dans(*a, MIN_LIFT_ANGLE, MAX_LIFT_ANGLE))
        {
            self.angle_levee = a;
        }
    }

    /// Retient la montre à mesurer et adapte la cadence, l'angle de levée et
    /// le calibre : valeurs de la fiche, sinon du calibre, sinon par défaut.
    /// Rien ne reste de la montre précédente.
    pub fn choisir_montre(&mut self, m: &Montre, base: &BaseCalibres) {
        self.montre = Some(m.id);
        self.bph = None;
        self.angle_levee = DEFAULT_LIFT_ANGLE;
        self.choisir_calibre(m.calibre.as_deref().and_then(|n| base.trouver(n)));
        if let Some(b) = m.bph.filter(|b| is_valid_bph(*b)) {
            self.bph = Some(b);
        }
        if let Some(a) = m
            .angle_levee
            .filter(|a| dans(*a, MIN_LIFT_ANGLE, MAX_LIFT_ANGLE))
        {
            self.angle_levee = a;
        }
    }

    /// Réglages de mesure correspondants, avec la correction `cal_ppm`
    /// (calibration sauvegardée) sauf si une correction manuelle existe.
    pub fn reglages(&self, cal_ppm: f64) -> Settings {
        Settings {
            bph: self.bph,
            lift_angle_deg: self.angle_levee,
            cal_ppm: self.cal_manuelle_ppm.unwrap_or(cal_ppm),
            light: self.light,
        }
    }

    /// Lit des paramètres TOML (valeurs hors plage remplacées).
    ///
    /// # Erreurs
    /// [`ParametresError::Format`] si le TOML est invalide.
    pub fn depuis_toml(texte: &str) -> Result<Self, ParametresError> {
        toml::from_str::<Parametres>(texte)
            .map(Parametres::valider)
            .map_err(|e| ParametresError::Format(e.to_string()))
    }

    /// Sérialise en TOML.
    ///
    /// # Erreurs
    /// [`ParametresError::Format`] si la sérialisation échoue.
    pub fn vers_toml(&self) -> Result<String, ParametresError> {
        toml::to_string_pretty(self).map_err(|e| ParametresError::Format(e.to_string()))
    }

    /// Charge le fichier ; un fichier absent donne les valeurs par défaut.
    ///
    /// # Erreurs
    /// [`ParametresError`] si le fichier existe mais est illisible ou
    /// invalide.
    pub fn charger(chemin: &Path) -> Result<Self, ParametresError> {
        match std::fs::read_to_string(chemin) {
            Ok(t) => Self::depuis_toml(&t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(ParametresError::Io(e.to_string())),
        }
    }

    /// Enregistre le fichier (crée le dossier si besoin).
    ///
    /// # Erreurs
    /// [`ParametresError::Io`] si l'écriture échoue.
    pub fn enregistrer(&self, chemin: &Path) -> Result<(), ParametresError> {
        if let Some(d) = chemin.parent() {
            std::fs::create_dir_all(d).map_err(|e| ParametresError::Io(e.to_string()))?;
        }
        std::fs::write(chemin, self.vers_toml()?).map_err(|e| ParametresError::Io(e.to_string()))
    }
}

/// Emplacements des fichiers de l'application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chemins {
    /// Fichier des paramètres.
    pub parametres: PathBuf,
    /// Fichier des calibrations de cartes son.
    pub calibrations: PathBuf,
    /// Base SQLite des montres et sessions.
    pub historique: PathBuf,
    /// Fichier de calibres de l'utilisateur (surcharge la base intégrée).
    pub calibres_utilisateur: PathBuf,
    /// Dossier par défaut des enregistrements.
    pub enregistrements: PathBuf,
}

impl Chemins {
    /// Chemins sous `base` (dossier de configuration) et `donnees`.
    pub fn sous(base: &Path, donnees: &Path) -> Self {
        Chemins {
            parametres: base.join("parametres.toml"),
            calibrations: base.join("calibrations.toml"),
            historique: donnees.join("historique.sqlite"),
            calibres_utilisateur: base.join("calibres.toml"),
            enregistrements: donnees.join("enregistrements"),
        }
    }

    /// Chemins standard du système (`%APPDATA%\tg-rust` sous Windows,
    /// `~/.config/tg-rust` et `~/.local/share/tg-rust` sous Linux), ou le
    /// dossier courant à défaut.
    pub fn standard() -> Self {
        let base = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(DOSSIER_APPLI);
        let donnees = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(DOSSIER_APPLI);
        Self::sous(&base, &donnees)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(nom: &str) -> PathBuf {
        std::env::temp_dir().join(format!("tg-app-param-{}-{nom}", std::process::id()))
    }

    #[test]
    fn aller_retour_et_valeurs_par_defaut() {
        let p = Parametres {
            peripherique: Some("Micro USB".into()),
            bph: Some(28800),
            ..Parametres::default()
        };
        assert_eq!(Parametres::depuis_toml(&p.vers_toml().unwrap()).unwrap(), p);
        assert_eq!(Parametres::depuis_toml("").unwrap(), Parametres::default());
    }

    #[test]
    fn theme_lu_et_valeur_inconnue_ignoree() {
        let p = Parametres::depuis_toml("theme = \"sombre\"").unwrap();
        assert_eq!(p.theme, Theme::Sombre);
        let p = Parametres::depuis_toml("theme = \"bleu\"").unwrap();
        assert_eq!(p.theme, Theme::Systeme);
        assert!(Parametres::default()
            .vers_toml()
            .unwrap()
            .contains("theme = \"systeme\""));
    }

    #[test]
    fn valeurs_hors_plage_remplacees() {
        let t = "bph = 5\nangle_levee = 200.0\nfrequence = 3\ncal_manuelle_ppm = 1e9\nserveurs_ntp = [\" \"]\ncible_ntp_s_j = -1.0\nintervalle_salves_s = 1.0\nduree_max_ntp_s = 1.0\nage_max_calibration_jours = 0.0\nstabilisation_s = -5.0\nmesure_position_s = 1.0\n";
        let p = Parametres::depuis_toml(t).unwrap();
        assert_eq!(p, Parametres::default());
        let nan = Parametres {
            angle_levee: f64::NAN,
            ..Parametres::default()
        }
        .valider();
        assert_eq!(nan.angle_levee, DEFAULT_LIFT_ANGLE);
    }

    #[test]
    fn calibre_puis_angle_personnalise() {
        let c = Calibre {
            nom: "NH35A".into(),
            bph: 21600,
            angle_levee: Some(53.0),
            ..Calibre::default()
        };
        let mut p = Parametres::default();
        p.choisir_calibre(Some(&c));
        assert_eq!(p.calibre.as_deref(), Some("NH35A"));
        assert_eq!((p.bph, p.angle_levee), (Some(21600), 53.0));
        // l'angle personnalisé survit à l'enregistrement, calibre gardé
        p.angle_levee = 49.5;
        assert_eq!(Parametres::depuis_toml(&p.vers_toml().unwrap()).unwrap(), p);
        // hors catalogue : l'angle reste celui de l'utilisateur
        p.choisir_calibre(None);
        assert_eq!((p.calibre.clone(), p.angle_levee), (None, 49.5));
        // fiche utilisateur incomplète ou aberrante : réglages conservés
        p.choisir_calibre(Some(&Calibre {
            angle_levee: Some(200.0),
            ..Calibre::default()
        }));
        assert_eq!((p.bph, p.angle_levee), (Some(21600), 49.5));
    }

    #[test]
    fn montre_choisie_regle_tout() {
        let base = BaseCalibres::integree().unwrap();
        let c = base.trouver("NH35").unwrap();
        let mut p = Parametres::default();
        // fiche sans réglage propre : ceux du calibre, même désigné par alias
        let seiko = Montre {
            id: 1,
            calibre: Some("NH35".into()),
            ..Montre::default()
        };
        p.choisir_montre(&seiko, &base);
        assert_eq!((p.montre, p.calibre.as_ref()), (Some(1), Some(&c.nom)));
        assert_eq!((p.bph, Some(p.angle_levee)), (Some(c.bph), c.angle_levee));
        // réglages propres à la montre
        let ancienne = Montre {
            id: 2,
            calibre: Some("Calibre de grand-père".into()),
            bph: Some(18000),
            angle_levee: Some(44.0),
            ..Montre::default()
        };
        p.choisir_montre(&ancienne, &base);
        assert_eq!((p.montre, p.calibre.as_ref()), (Some(2), None));
        assert_eq!((p.bph, p.angle_levee), (Some(18000), 44.0));
        assert_eq!(Parametres::depuis_toml(&p.vers_toml().unwrap()).unwrap(), p);
        // montre inconnue, valeurs aberrantes : rien ne reste de la précédente
        let inconnue = Montre {
            id: 3,
            bph: Some(5),
            angle_levee: Some(200.0),
            ..Montre::default()
        };
        p.choisir_montre(&inconnue, &base);
        assert_eq!((p.bph, p.angle_levee), (None, DEFAULT_LIFT_ANGLE));
    }

    #[test]
    fn valeurs_limites_acceptees() {
        let p = Parametres {
            bph: Some(12000),
            angle_levee: 10.0,
            frequence: Some(8000),
            cal_manuelle_ppm: Some(-MAX_CAL_PPM),
            ..Parametres::default()
        }
        .valider();
        assert_eq!(p.bph, Some(12000));
        assert_eq!(p.angle_levee, 10.0);
        assert_eq!(p.frequence, Some(8000));
        assert!(p.cal_manuelle_ppm.is_some());
    }

    #[test]
    fn reglages_priorite_a_la_correction_manuelle() {
        let mut p = Parametres::default();
        assert_eq!(p.reglages(12.0).cal_ppm, 12.0);
        p.cal_manuelle_ppm = Some(-3.0);
        p.bph = Some(21600);
        let s = p.reglages(12.0);
        assert_eq!(s.cal_ppm, -3.0);
        assert_eq!(s.bph, Some(21600));
    }

    #[test]
    fn fichiers() {
        let c = tmp("sous/parametres.toml");
        assert_eq!(Parametres::charger(&c).unwrap(), Parametres::default());
        let p = Parametres {
            light: true,
            ..Parametres::default()
        };
        p.enregistrer(&c).unwrap();
        assert_eq!(Parametres::charger(&c).unwrap(), p);
        std::fs::write(&c, "bph = [").unwrap();
        assert!(matches!(
            Parametres::charger(&c),
            Err(ParametresError::Format(_))
        ));
        let dossier = tmp("dossier");
        std::fs::create_dir_all(&dossier).unwrap();
        assert!(matches!(
            Parametres::charger(&dossier),
            Err(ParametresError::Io(_))
        ));
        assert!(p.enregistrer(&dossier).is_err());
        let _ = std::fs::remove_dir_all(tmp("sous"));
        let _ = std::fs::remove_dir_all(&dossier);
        assert!(ParametresError::Io("x".into()).to_string().contains('x'));
        assert!(ParametresError::Format("y".into())
            .to_string()
            .contains('y'));
    }

    #[test]
    fn chemins() {
        let c = Chemins::sous(Path::new("/c"), Path::new("/d"));
        assert!(c.parametres.ends_with("parametres.toml"));
        assert!(c.historique.starts_with("/d"));
        let s = Chemins::standard();
        assert!(s.parametres.to_string_lossy().contains(DOSSIER_APPLI));
    }
}
