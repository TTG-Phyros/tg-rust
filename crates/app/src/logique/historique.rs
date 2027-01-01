// SPDX-License-Identifier: GPL-2.0-only
//! Fiches de montres et historique des mesures (SQLite).
//!
//! Le schéma est créé ou migré à l'ouverture ; sa version est rangée dans
//! la table `schema_version`. Les dates sont des secondes Unix (UTC).
//!
//! ```
//! use tg_app::logique::historique::*;
//! # fn main() -> Result<(), HistoriqueError> {
//! let h = Historique::ouvrir_en_memoire()?;
//! let id = h.ajouter_montre(&Montre { id: 0, nom: "Montre de papa".into(),
//!     calibre: Some("ETA 2824-2".into()), creee_le: 1_700_000_000, ..Montre::default() })?;
//! h.ajouter_session(&Session { montre_id: id, date: 1_700_000_100, marche: 4.5,
//!     ..Session::default() })?;
//! assert_eq!(h.serie_marche(id)?, vec![(1_700_000_100, 4.5)]);
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Row};

/// Version courante du schéma.
pub const VERSION_SCHEMA: i64 = 2;

/// Erreur de l'historique.
#[derive(Debug)]
pub enum HistoriqueError {
    /// Erreur SQLite.
    Sqlite(rusqlite::Error),
    /// La base a été créée par une version plus récente du programme.
    VersionInconnue(i64),
    /// Aucun élément avec cet identifiant.
    Introuvable {
        /// « montre » ou « session ».
        quoi: &'static str,
        /// Identifiant cherché.
        id: i64,
    },
    /// Valeur refusée (nom vide, nombre non fini, mode inconnu…).
    Invalide(String),
}

impl fmt::Display for HistoriqueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HistoriqueError::Sqlite(e) => write!(f, "erreur de la base : {e}"),
            HistoriqueError::VersionInconnue(v) => write!(
                f,
                "base créée par une version plus récente (schéma {v}, attendu {VERSION_SCHEMA})"
            ),
            HistoriqueError::Introuvable { quoi, id } => write!(f, "{quoi} {id} introuvable"),
            HistoriqueError::Invalide(m) => write!(f, "valeur invalide : {m}"),
        }
    }
}

impl std::error::Error for HistoriqueError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            HistoriqueError::Sqlite(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for HistoriqueError {
    fn from(e: rusqlite::Error) -> Self {
        HistoriqueError::Sqlite(e)
    }
}

/// Fiche d'une montre.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Montre {
    /// Identifiant (ignoré à l'ajout).
    pub id: i64,
    /// Nom donné par l'utilisateur (non vide).
    pub nom: String,
    /// Nom du calibre, si connu.
    pub calibre: Option<String>,
    /// Notes libres.
    pub notes: String,
    /// Date de création, en secondes Unix.
    pub creee_le: i64,
    /// Cadence propre à la montre, en bph ; `None` = celle du calibre.
    pub bph: Option<u32>,
    /// Angle de levée propre à la montre, en ° ; `None` = celui du calibre.
    pub angle_levee: Option<f64>,
}

/// Mode de mesure d'une session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Mesure simple dans une position.
    #[default]
    Simple,
    /// Test multi-positions.
    Multipositions,
}

impl Mode {
    /// Texte stocké en base : « simple » ou « multipositions ».
    pub fn texte(self) -> &'static str {
        match self {
            Mode::Simple => "simple",
            Mode::Multipositions => "multipositions",
        }
    }

    /// Lit le texte stocké en base.
    pub fn depuis_texte(s: &str) -> Option<Mode> {
        match s {
            "simple" => Some(Mode::Simple),
            "multipositions" => Some(Mode::Multipositions),
            _ => None,
        }
    }
}

/// Session de mesure.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Session {
    /// Identifiant (ignoré à l'ajout).
    pub id: i64,
    /// Montre mesurée.
    pub montre_id: i64,
    /// Date, en secondes Unix.
    pub date: i64,
    /// Mode de mesure.
    pub mode: Mode,
    /// Position (libellé libre), si mesure simple.
    pub position: Option<String>,
    /// Cadence, en bph.
    pub bph: u32,
    /// Angle de levée, en °.
    pub angle_levee: f64,
    /// Marche, en s/j (moyenne en multi-positions).
    pub marche: f64,
    /// Beat error, en ms.
    pub beat_error: f64,
    /// Amplitude, en °, si mesurée.
    pub amplitude: Option<f64>,
    /// Calibration de la carte son, en ppm.
    pub cal_ppm: f64,
    /// Notes libres.
    pub notes: String,
    /// Détails libres (par exemple les résultats par position).
    pub details: Option<String>,
}

/// Historique ouvert.
pub struct Historique {
    conn: Connection,
}

const SCHEMA_V1: &str = "
CREATE TABLE montres (
    id INTEGER PRIMARY KEY,
    nom TEXT NOT NULL,
    calibre TEXT,
    notes TEXT NOT NULL DEFAULT '',
    creee_le INTEGER NOT NULL
);
CREATE TABLE sessions (
    id INTEGER PRIMARY KEY,
    montre_id INTEGER NOT NULL REFERENCES montres(id) ON DELETE CASCADE,
    date INTEGER NOT NULL,
    mode TEXT NOT NULL,
    position TEXT,
    bph INTEGER NOT NULL,
    angle_levee REAL NOT NULL,
    marche REAL NOT NULL,
    beat_error REAL NOT NULL,
    amplitude REAL,
    cal_ppm REAL NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    details TEXT
);
CREATE INDEX sessions_montre_date ON sessions(montre_id, date);
";

const MIGRATION_V2: &str = "
ALTER TABLE montres ADD COLUMN bph INTEGER;
ALTER TABLE montres ADD COLUMN angle_levee REAL;
INSERT INTO schema_version (version) VALUES (2);
";

fn verifier_fini(nom: &str, v: f64) -> Result<(), HistoriqueError> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(HistoriqueError::Invalide(format!("{nom} non fini")))
    }
}

fn lire_montre(r: &Row) -> rusqlite::Result<Montre> {
    Ok(Montre {
        id: r.get(0)?,
        nom: r.get(1)?,
        calibre: r.get(2)?,
        notes: r.get(3)?,
        creee_le: r.get(4)?,
        bph: r.get(5)?,
        angle_levee: r.get(6)?,
    })
}

impl Historique {
    /// Ouvre (ou crée) l'historique dans le fichier `chemin`.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Sqlite`] si le fichier n'est pas une base SQLite,
    /// [`HistoriqueError::VersionInconnue`] si son schéma est trop récent.
    pub fn ouvrir(chemin: &Path) -> Result<Historique, HistoriqueError> {
        Self::preparer(Connection::open(chemin)?)
    }

    /// Ouvre un historique temporaire en mémoire.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Sqlite`] en cas d'échec de SQLite.
    pub fn ouvrir_en_memoire() -> Result<Historique, HistoriqueError> {
        Self::preparer(Connection::open_in_memory()?)
    }

    fn preparer(conn: Connection) -> Result<Historique, HistoriqueError> {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL);",
        )?;
        let version: i64 = conn
            .query_row("SELECT MAX(version) FROM schema_version", [], |r| {
                r.get::<_, Option<i64>>(0)
            })?
            .unwrap_or(0);
        if version > VERSION_SCHEMA {
            return Err(HistoriqueError::VersionInconnue(version));
        }
        if version < 1 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(SCHEMA_V1)?;
            tx.execute("INSERT INTO schema_version (version) VALUES (1)", [])?;
            tx.commit()?;
        }
        if version < 2 {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(MIGRATION_V2)?;
            tx.commit()?;
        }
        // Les migrations futures (version < 3, …) s'ajouteront ici.
        Ok(Historique { conn })
    }

    fn verifier_montre(m: &Montre) -> Result<(), HistoriqueError> {
        if m.nom.trim().is_empty() {
            return Err(HistoriqueError::Invalide("nom de montre vide".into()));
        }
        Ok(())
    }

    /// Ajoute une montre et renvoie son identifiant (`m.id` est ignoré).
    ///
    /// # Erreurs
    /// [`HistoriqueError::Invalide`] si le nom est vide.
    pub fn ajouter_montre(&self, m: &Montre) -> Result<i64, HistoriqueError> {
        Self::verifier_montre(m)?;
        self.conn.execute(
            "INSERT INTO montres (nom, calibre, notes, creee_le, bph, angle_levee)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![m.nom, m.calibre, m.notes, m.creee_le, m.bph, m.angle_levee],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Met à jour la montre `m.id`.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Introuvable`] si elle n'existe pas,
    /// [`HistoriqueError::Invalide`] si le nom est vide.
    pub fn modifier_montre(&self, m: &Montre) -> Result<(), HistoriqueError> {
        Self::verifier_montre(m)?;
        let n = self.conn.execute(
            "UPDATE montres SET nom = ?1, calibre = ?2, notes = ?3, creee_le = ?4,
                 bph = ?5, angle_levee = ?6
             WHERE id = ?7",
            params![
                m.nom,
                m.calibre,
                m.notes,
                m.creee_le,
                m.bph,
                m.angle_levee,
                m.id
            ],
        )?;
        if n == 0 {
            return Err(HistoriqueError::Introuvable {
                quoi: "montre",
                id: m.id,
            });
        }
        Ok(())
    }

    /// Supprime la montre `id` et toutes ses sessions.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Introuvable`] si elle n'existe pas.
    pub fn supprimer_montre(&self, id: i64) -> Result<(), HistoriqueError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM sessions WHERE montre_id = ?1", [id])?;
        let n = tx.execute("DELETE FROM montres WHERE id = ?1", [id])?;
        if n == 0 {
            return Err(HistoriqueError::Introuvable { quoi: "montre", id });
        }
        tx.commit()?;
        Ok(())
    }

    /// Montre `id`, ou `None` si elle n'existe pas.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Sqlite`] en cas d'échec de SQLite.
    pub fn montre(&self, id: i64) -> Result<Option<Montre>, HistoriqueError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, nom, calibre, notes, creee_le, bph, angle_levee FROM montres WHERE id = ?1",
                [id],
                lire_montre,
            )
            .optional()?)
    }

    /// Toutes les montres, triées par nom.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Sqlite`] en cas d'échec de SQLite.
    pub fn lister_montres(&self) -> Result<Vec<Montre>, HistoriqueError> {
        let mut st = self.conn.prepare(
            "SELECT id, nom, calibre, notes, creee_le, bph, angle_levee FROM montres
             ORDER BY nom COLLATE NOCASE, id",
        )?;
        let v = st.query_map([], lire_montre)?.collect::<Result<_, _>>()?;
        Ok(v)
    }

    /// Ajoute une session et renvoie son identifiant (`s.id` est ignoré).
    ///
    /// # Erreurs
    /// [`HistoriqueError::Introuvable`] si la montre n'existe pas,
    /// [`HistoriqueError::Invalide`] si un nombre n'est pas fini.
    pub fn ajouter_session(&self, s: &Session) -> Result<i64, HistoriqueError> {
        verifier_fini("angle de levée", s.angle_levee)?;
        verifier_fini("marche", s.marche)?;
        verifier_fini("beat error", s.beat_error)?;
        verifier_fini("calibration", s.cal_ppm)?;
        if let Some(a) = s.amplitude {
            verifier_fini("amplitude", a)?;
        }
        if self.montre(s.montre_id)?.is_none() {
            return Err(HistoriqueError::Introuvable {
                quoi: "montre",
                id: s.montre_id,
            });
        }
        self.conn.execute(
            "INSERT INTO sessions (montre_id, date, mode, position, bph, angle_levee, marche,
                 beat_error, amplitude, cal_ppm, notes, details)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                s.montre_id,
                s.date,
                s.mode.texte(),
                s.position,
                s.bph,
                s.angle_levee,
                s.marche,
                s.beat_error,
                s.amplitude,
                s.cal_ppm,
                s.notes,
                s.details
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Supprime la session `id`.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Introuvable`] si elle n'existe pas.
    pub fn supprimer_session(&self, id: i64) -> Result<(), HistoriqueError> {
        if self
            .conn
            .execute("DELETE FROM sessions WHERE id = ?1", [id])?
            == 0
        {
            return Err(HistoriqueError::Introuvable {
                quoi: "session",
                id,
            });
        }
        Ok(())
    }

    /// Sessions de la montre `montre_id`, par date croissante.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Invalide`] si un mode stocké est inconnu.
    pub fn sessions(&self, montre_id: i64) -> Result<Vec<Session>, HistoriqueError> {
        let mut st = self.conn.prepare(
            "SELECT id, montre_id, date, mode, position, bph, angle_levee, marche, beat_error,
                    amplitude, cal_ppm, notes, details
             FROM sessions WHERE montre_id = ?1 ORDER BY date, id",
        )?;
        let lignes = st.query_map([montre_id], |r| {
            Ok((
                r.get::<_, String>(3)?,
                Session {
                    id: r.get(0)?,
                    montre_id: r.get(1)?,
                    date: r.get(2)?,
                    mode: Mode::Simple,
                    position: r.get(4)?,
                    bph: r.get(5)?,
                    angle_levee: r.get(6)?,
                    marche: r.get(7)?,
                    beat_error: r.get(8)?,
                    amplitude: r.get(9)?,
                    cal_ppm: r.get(10)?,
                    notes: r.get(11)?,
                    details: r.get(12)?,
                },
            ))
        })?;
        let mut v = Vec::new();
        for l in lignes {
            let (mode, mut s) = l?;
            s.mode = Mode::depuis_texte(&mode)
                .ok_or_else(|| HistoriqueError::Invalide(format!("mode inconnu « {mode} »")))?;
            v.push(s);
        }
        Ok(v)
    }

    /// Série `(date, marche en s/j)` de la montre, par date croissante, pour
    /// le graphe d'évolution.
    ///
    /// # Erreurs
    /// [`HistoriqueError::Sqlite`] en cas d'échec de SQLite.
    pub fn serie_marche(&self, montre_id: i64) -> Result<Vec<(i64, f64)>, HistoriqueError> {
        let mut st = self
            .conn
            .prepare("SELECT date, marche FROM sessions WHERE montre_id = ?1 ORDER BY date, id")?;
        let v = st
            .query_map([montre_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn montre(nom: &str) -> Montre {
        Montre {
            id: 0,
            nom: nom.into(),
            calibre: Some("NH35".into()),
            notes: "achetée en 2020".into(),
            creee_le: 1_600_000_000,
            ..Montre::default()
        }
    }

    fn session(montre_id: i64, date: i64, marche: f64) -> Session {
        Session {
            montre_id,
            date,
            mode: Mode::Simple,
            position: Some("Cadran en haut".into()),
            bph: 21600,
            angle_levee: 53.0,
            marche,
            beat_error: 0.4,
            amplitude: Some(270.0),
            cal_ppm: -1.5,
            notes: "note ; \"guillemets\"".into(),
            details: None,
            ..Session::default()
        }
    }

    #[test]
    fn crud_montres() {
        // Préparation
        let h = Historique::ouvrir_en_memoire().unwrap();
        // Action
        let b = h.ajouter_montre(&montre("b montre")).unwrap();
        let a = h.ajouter_montre(&montre("A montre")).unwrap();
        // Assertion
        let liste = h.lister_montres().unwrap();
        assert_eq!(liste.iter().map(|m| m.id).collect::<Vec<_>>(), vec![a, b]);
        assert_eq!(h.montre(a).unwrap().unwrap().notes, "achetée en 2020");
        // Modification
        let mut m = h.montre(b).unwrap().unwrap();
        m.calibre = None;
        m.nom = "B renommée".into();
        m.bph = Some(18000);
        m.angle_levee = Some(49.5);
        h.modifier_montre(&m).unwrap();
        assert_eq!(h.montre(b).unwrap().unwrap(), m);
        // Erreurs
        assert!(matches!(
            h.ajouter_montre(&montre("  ")),
            Err(HistoriqueError::Invalide(_))
        ));
        m.id = 999;
        assert!(matches!(
            h.modifier_montre(&m),
            Err(HistoriqueError::Introuvable { .. })
        ));
        assert!(matches!(
            h.supprimer_montre(999),
            Err(HistoriqueError::Introuvable { .. })
        ));
        assert_eq!(h.montre(999).unwrap(), None);
    }

    #[test]
    fn sessions_et_suppression_en_cascade() {
        // Préparation
        let h = Historique::ouvrir_en_memoire().unwrap();
        let a = h.ajouter_montre(&montre("A")).unwrap();
        let b = h.ajouter_montre(&montre("B")).unwrap();
        // Action
        let s2 = h.ajouter_session(&session(a, 200, 2.0)).unwrap();
        h.ajouter_session(&session(a, 100, 1.0)).unwrap();
        let mut multi = session(a, 300, 3.0);
        multi.mode = Mode::Multipositions;
        multi.amplitude = None;
        multi.details = Some("CH +1 ; CB +2".into());
        h.ajouter_session(&multi).unwrap();
        h.ajouter_session(&session(b, 50, 9.0)).unwrap();
        // Assertion
        let liste = h.sessions(a).unwrap();
        assert_eq!(
            liste.iter().map(|s| s.date).collect::<Vec<_>>(),
            vec![100, 200, 300]
        );
        assert_eq!(liste[2].mode, Mode::Multipositions);
        assert_eq!(liste[2].amplitude, None);
        assert_eq!(liste[2].details.as_deref(), Some("CH +1 ; CB +2"));
        assert_eq!(liste[0].notes, "note ; \"guillemets\"");
        assert_eq!(
            h.serie_marche(a).unwrap(),
            vec![(100, 1.0), (200, 2.0), (300, 3.0)]
        );
        // Suppression d'une session
        h.supprimer_session(s2).unwrap();
        assert_eq!(h.sessions(a).unwrap().len(), 2);
        assert!(matches!(
            h.supprimer_session(s2),
            Err(HistoriqueError::Introuvable {
                quoi: "session",
                ..
            })
        ));
        // Suppression de la montre et de ses sessions
        h.supprimer_montre(a).unwrap();
        assert!(h.sessions(a).unwrap().is_empty());
        assert_eq!(h.sessions(b).unwrap().len(), 1);
    }

    #[test]
    fn session_refusee() {
        // Préparation
        let h = Historique::ouvrir_en_memoire().unwrap();
        let a = h.ajouter_montre(&montre("A")).unwrap();
        // Action / Assertion
        assert!(matches!(
            h.ajouter_session(&session(a + 1, 0, 1.0)),
            Err(HistoriqueError::Introuvable { .. })
        ));
        assert!(matches!(
            h.ajouter_session(&session(a, 0, f64::NAN)),
            Err(HistoriqueError::Invalide(_))
        ));
        let mut s = session(a, 0, 1.0);
        s.amplitude = Some(f64::INFINITY);
        assert!(matches!(
            h.ajouter_session(&s),
            Err(HistoriqueError::Invalide(_))
        ));
        assert!(h.sessions(a).unwrap().is_empty());
    }

    #[test]
    fn modes() {
        assert_eq!(Mode::depuis_texte(Mode::Simple.texte()), Some(Mode::Simple));
        assert_eq!(
            Mode::depuis_texte(Mode::Multipositions.texte()),
            Some(Mode::Multipositions)
        );
        assert_eq!(Mode::depuis_texte("autre"), None);
    }

    #[test]
    fn mode_inconnu_en_base() {
        // Préparation
        let h = Historique::ouvrir_en_memoire().unwrap();
        let a = h.ajouter_montre(&montre("A")).unwrap();
        h.ajouter_session(&session(a, 0, 1.0)).unwrap();
        h.conn
            .execute("UPDATE sessions SET mode = 'bizarre'", [])
            .unwrap();
        // Action
        let r = h.sessions(a);
        // Assertion
        assert!(matches!(r, Err(HistoriqueError::Invalide(_))));
    }

    fn chemin_temporaire(nom: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("tg-historique-{}-{nom}.sqlite", std::process::id()))
    }

    #[test]
    fn fichier_persistant_et_version() {
        // Préparation
        let chemin = chemin_temporaire("persistant");
        let _ = std::fs::remove_file(&chemin);
        {
            let h = Historique::ouvrir(&chemin).unwrap();
            let a = h.ajouter_montre(&montre("A")).unwrap();
            h.ajouter_session(&session(a, 10, 1.5)).unwrap();
        }
        // Action : réouverture (pas de nouvelle migration)
        let h = Historique::ouvrir(&chemin).unwrap();
        // Assertion
        assert_eq!(h.lister_montres().unwrap().len(), 1);
        let n: i64 = h
            .conn
            .query_row("SELECT COUNT(*) FROM schema_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, VERSION_SCHEMA);
        // Schéma trop récent
        h.conn
            .execute("INSERT INTO schema_version (version) VALUES (99)", [])
            .unwrap();
        drop(h);
        let err = Historique::ouvrir(&chemin).err().unwrap();
        assert!(matches!(err, HistoriqueError::VersionInconnue(99)));
        assert!(err.to_string().contains("99"));
        std::fs::remove_file(&chemin).unwrap();
    }

    /// Une base créée par une version précédente garde ses fiches.
    #[test]
    fn migration_depuis_v1() {
        // Préparation
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_version (version INTEGER NOT NULL);
             INSERT INTO schema_version (version) VALUES (1);
             INSERT INTO montres (nom, calibre, notes, creee_le)
                 VALUES ('b montre', 'NH35', 'achetée en 2020', 1600000000);",
        )
        .unwrap();
        // Action
        let h = Historique::preparer(conn).unwrap();
        // Assertion
        let attendue = Montre {
            id: 1,
            ..montre("b montre")
        };
        assert_eq!(h.lister_montres().unwrap(), vec![attendue]);
    }

    #[test]
    fn fichier_corrompu() {
        // Préparation
        let chemin = chemin_temporaire("corrompu");
        std::fs::write(
            &chemin,
            b"ceci n'est pas une base SQLite, vraiment pas du tout.....",
        )
        .unwrap();
        // Action
        let err = Historique::ouvrir(&chemin).err().unwrap();
        // Assertion
        assert!(matches!(err, HistoriqueError::Sqlite(_)));
        assert!(std::error::Error::source(&err).is_some());
        assert!(!err.to_string().is_empty());
        std::fs::remove_file(&chemin).unwrap();
    }

    #[test]
    fn messages_d_erreur() {
        assert_eq!(
            HistoriqueError::Introuvable {
                quoi: "montre",
                id: 3
            }
            .to_string(),
            "montre 3 introuvable"
        );
        assert!(HistoriqueError::Invalide("x".into())
            .to_string()
            .contains('x'));
        assert!(std::error::Error::source(&HistoriqueError::Invalide("x".into())).is_none());
    }
}
