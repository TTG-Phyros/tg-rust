// SPDX-License-Identifier: GPL-2.0-only
//! Stockage des calibrations dans un fichier TOML : une calibration par
//! couple périphérique + fréquence.
//!
//! ```
//! use tg_calib::{CalibMethod, CalibrationRecord, CalibrationStore};
//! let chemin = std::env::temp_dir().join("tg-calib-doc-store.toml");
//! let mut store = CalibrationStore::default();
//! store.set(CalibrationRecord {
//!     device: "Micro USB".into(), sample_rate: 44100, ppm: 37.2,
//!     uncertainty_ppm: 1.5, date_unix: 1_800_000_000, method: CalibMethod::Ntp,
//! });
//! store.save(&chemin).unwrap();
//! let relu = CalibrationStore::load(&chemin).unwrap();
//! let rec = relu.get("Micro USB", 44100).unwrap();
//! assert_eq!(rec.ppm, 37.2);
//! assert!(!CalibrationStore::needs_recalibration(rec, 1_800_000_000 + 86400, 30.0));
//! # std::fs::remove_file(&chemin).unwrap();
//! ```

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CalibError;

/// Méthode de calibration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalibMethod {
    /// Comptage d'échantillons contre un serveur NTP.
    Ntp,
    /// Comptage d'échantillons contre l'horloge système synchronisée.
    SystemClock,
    /// Montre à quartz (méthode de tg).
    Quartz,
    /// Valeur saisie à la main.
    Manual,
}

/// Une calibration enregistrée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationRecord {
    /// Nom du périphérique d'entrée.
    pub device: String,
    /// Fréquence nominale, en Hz.
    pub sample_rate: u32,
    /// Erreur de la carte, en ppm.
    pub ppm: f64,
    /// Incertitude à 95 % (2σ), en ppm.
    pub uncertainty_ppm: f64,
    /// Date de la calibration, en secondes Unix.
    pub date_unix: i64,
    /// Méthode employée.
    pub method: CalibMethod,
}

impl CalibrationRecord {
    fn is_valid(&self) -> bool {
        self.sample_rate > 0
            && self.ppm.is_finite()
            && self.uncertainty_ppm.is_finite()
            && self.uncertainty_ppm >= 0.0
    }
}

/// Ensemble des calibrations (fichier TOML, tableau `[[calibration]]`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalibrationStore {
    #[serde(default, rename = "calibration")]
    records: Vec<CalibrationRecord>,
}

impl CalibrationStore {
    /// Lit le fichier.
    ///
    /// # Erreurs
    /// [`CalibError::StoreNotFound`] si le fichier est absent,
    /// [`CalibError::StoreCorrupt`] s'il n'est pas du TOML valide ou contient
    /// une calibration incohérente (valeur non finie, fréquence nulle…),
    /// [`CalibError::Io`] pour les autres erreurs de lecture.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, CalibError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|e| match e.kind() {
            ErrorKind::NotFound => CalibError::StoreNotFound(path.to_path_buf()),
            ErrorKind::InvalidData => CalibError::StoreCorrupt(format!("{} : {e}", path.display())),
            _ => CalibError::Io(format!("{} : {e}", path.display())),
        })?;
        let store: Self = toml::from_str(&text)
            .map_err(|e| CalibError::StoreCorrupt(format!("{} : {e}", path.display())))?;
        if let Some(r) = store.records.iter().find(|r| !r.is_valid()) {
            return Err(CalibError::StoreCorrupt(format!(
                "{} : calibration incohérente pour « {} » à {} Hz",
                path.display(),
                r.device,
                r.sample_rate
            )));
        }
        Ok(store)
    }

    /// Écrit le fichier (via un fichier temporaire renommé, pour ne jamais
    /// laisser un fichier à moitié écrit) en créant le dossier si besoin.
    ///
    /// # Erreurs
    /// [`CalibError::InvalidArgument`] si une calibration est incohérente
    /// (rien n'est écrit) ; [`CalibError::Io`] en cas d'échec d'écriture.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), CalibError> {
        let path = path.as_ref();
        if self.records.iter().any(|r| !r.is_valid()) {
            return Err(CalibError::InvalidArgument("calibration incohérente"));
        }
        let io = |e: std::io::Error| CalibError::Io(format!("{} : {e}", path.display()));
        let text = toml::to_string(self).map_err(|e| CalibError::Io(e.to_string()))?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(io)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(io)?;
        fs::rename(&tmp, path).map_err(io)
    }

    /// Calibration d'un périphérique à une fréquence (Hz).
    pub fn get(&self, device: &str, sample_rate: u32) -> Option<&CalibrationRecord> {
        self.records
            .iter()
            .find(|r| r.device == device && r.sample_rate == sample_rate)
    }

    /// Ajoute ou remplace la calibration du même périphérique à la même fréquence.
    pub fn set(&mut self, rec: CalibrationRecord) {
        match self
            .records
            .iter_mut()
            .find(|r| r.device == rec.device && r.sample_rate == rec.sample_rate)
        {
            Some(r) => *r = rec,
            None => self.records.push(rec),
        }
    }

    /// Toutes les calibrations.
    pub fn records(&self) -> &[CalibrationRecord] {
        &self.records
    }

    /// Vrai si la calibration a plus de `max_age_days` jours à l'instant
    /// `now_unix` (s), si elle est datée du futur (horloge douteuse) ou si
    /// `max_age_days` n'est pas un nombre.
    pub fn needs_recalibration(rec: &CalibrationRecord, now_unix: i64, max_age_days: f64) -> bool {
        let age_s = now_unix.saturating_sub(rec.date_unix) as f64;
        !(age_s >= 0.0 && age_s <= max_age_days * 86400.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn rec(device: &str, rate: u32, ppm: f64) -> CalibrationRecord {
        CalibrationRecord {
            device: device.into(),
            sample_rate: rate,
            ppm,
            uncertainty_ppm: 2.0,
            date_unix: 1_000_000,
            method: CalibMethod::Ntp,
        }
    }

    fn dossier(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tg-calib-test-{nom}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn aller_retour_toml() {
        // Préparation
        let d = dossier("aller-retour");
        let chemin = d.join("sous").join("calib.toml");
        let mut s = CalibrationStore::default();
        s.set(rec("A", 44100, 10.0));
        s.set(rec("A", 48000, 11.0));
        s.set(rec("B", 44100, -3.0));
        s.set(CalibrationRecord {
            method: CalibMethod::SystemClock,
            ..rec("A", 44100, 12.0)
        });
        // Action
        s.save(&chemin).unwrap();
        let relu = CalibrationStore::load(&chemin).unwrap();
        // Assertion
        assert_eq!(relu, s);
        assert_eq!(relu.records().len(), 3);
        assert_eq!(relu.get("A", 44100).unwrap().ppm, 12.0);
        assert_eq!(
            relu.get("A", 44100).unwrap().method,
            CalibMethod::SystemClock
        );
        assert_eq!(relu.get("A", 96000), None);
        assert!(!chemin.with_extension("toml.tmp").exists());
        let texte = fs::read_to_string(&chemin).unwrap();
        assert!(texte.contains("[[calibration]]") && texte.contains("system_clock"));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn fichier_absent_ou_corrompu() {
        let d = dossier("corrompu");
        fs::create_dir_all(&d).unwrap();
        let absent = d.join("absent.toml");
        assert_eq!(
            CalibrationStore::load(&absent),
            Err(CalibError::StoreNotFound(absent.clone()))
        );
        let cas = [
            ("syntaxe.toml", "[[calibration]\n".as_bytes()),
            ("champ.toml", b"[[calibration]]\ndevice = \"A\"\n"),
            (
                "nan.toml",
                b"[[calibration]]\ndevice = \"A\"\nsample_rate = 44100\nppm = nan\nuncertainty_ppm = 1.0\ndate_unix = 0\nmethod = \"ntp\"\n",
            ),
            (
                "methode.toml",
                b"[[calibration]]\ndevice = \"A\"\nsample_rate = 44100\nppm = 1.0\nuncertainty_ppm = 1.0\ndate_unix = 0\nmethod = \"pendule\"\n",
            ),
            ("binaire.toml", &[0xff, 0xfe, 0x00, 0x41]),
        ];
        for (nom, contenu) in cas {
            let p = d.join(nom);
            fs::write(&p, contenu).unwrap();
            assert!(
                matches!(CalibrationStore::load(&p), Err(CalibError::StoreCorrupt(_))),
                "{nom}"
            );
        }
        // Fichier vide : aucune calibration
        let vide = d.join("vide.toml");
        fs::write(&vide, "").unwrap();
        assert_eq!(CalibrationStore::load(&vide).unwrap().records().len(), 0);
        // Un dossier à la place du fichier
        assert!(matches!(
            CalibrationStore::load(&d),
            Err(CalibError::Io(_) | CalibError::StoreCorrupt(_))
        ));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn refuse_d_ecrire_une_calibration_incoherente() {
        let d = dossier("incoherent");
        let chemin = d.join("calib.toml");
        let mut s = CalibrationStore::default();
        s.set(rec("A", 44100, f64::INFINITY));
        assert!(matches!(
            s.save(&chemin),
            Err(CalibError::InvalidArgument(_))
        ));
        assert!(!chemin.exists());
        let mut s = CalibrationStore::default();
        s.set(rec("A", 0, 1.0));
        assert!(s.save(&chemin).is_err());
    }

    #[test]
    fn age_de_la_calibration() {
        let r = rec("A", 44100, 1.0);
        let jour = 86400;
        assert!(!CalibrationStore::needs_recalibration(
            &r,
            r.date_unix,
            30.0
        ));
        assert!(!CalibrationStore::needs_recalibration(
            &r,
            r.date_unix + 30 * jour,
            30.0
        ));
        assert!(CalibrationStore::needs_recalibration(
            &r,
            r.date_unix + 31 * jour,
            30.0
        ));
        assert!(CalibrationStore::needs_recalibration(
            &r,
            r.date_unix - 10,
            30.0
        ));
        assert!(CalibrationStore::needs_recalibration(
            &r,
            r.date_unix,
            f64::NAN
        ));
        assert!(CalibrationStore::needs_recalibration(
            &r,
            r.date_unix + 1,
            0.0
        ));
        assert!(!CalibrationStore::needs_recalibration(
            &r,
            i64::MAX,
            f64::INFINITY
        ));
    }
}
