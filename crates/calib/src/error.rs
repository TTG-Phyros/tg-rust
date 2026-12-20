// SPDX-License-Identifier: GPL-2.0-only
//! Type d'erreur du crate.
//!
//! ```
//! use tg_calib::CalibError;
//! let e = CalibError::NoServer;
//! assert_eq!(e.to_string(), "aucun serveur de temps configuré");
//! ```

use std::fmt;
use std::path::PathBuf;

/// Erreurs de la calibration (réseau, protocole SNTP, horloge, stockage).
#[derive(Debug, Clone, PartialEq)]
pub enum CalibError {
    /// Aucun serveur de temps dans la liste.
    NoServer,
    /// Paramètre invalide (description).
    InvalidArgument(&'static str),
    /// Erreur réseau (résolution, envoi, réception).
    Network {
        /// Serveur interrogé.
        server: String,
        /// Message du système.
        message: String,
    },
    /// Pas de réponse dans le délai d'attente.
    Timeout {
        /// Serveur interrogé.
        server: String,
    },
    /// Paquet SNTP trop court (taille reçue, en octets).
    ShortPacket(usize),
    /// Mode SNTP inattendu (4 = serveur attendu).
    BadMode(u8),
    /// Paquet « kiss-o'-death » (strate 0) avec son code ASCII (ex. `RATE`).
    KissOfDeath(String),
    /// Serveur non synchronisé (indicateur de saut 3 ou strate ≥ 16).
    Unsynchronized,
    /// L'horodatage d'origine ne correspond pas à la requête envoyée.
    OriginMismatch,
    /// Horodatage d'émission nul dans la réponse.
    ZeroTransmitTime,
    /// Délai aller-retour négatif (s) : horloges incohérentes.
    NegativeDelay(f64),
    /// Horloge système inutilisable (antérieure à 1970…).
    SystemTime(String),
    /// L'OS ne se dit pas synchronisé : l'horloge système ne peut servir de référence.
    ClockNotSynchronized,
    /// Fichier de calibration absent.
    StoreNotFound(PathBuf),
    /// Fichier de calibration illisible ou incohérent.
    StoreCorrupt(String),
    /// Erreur d'entrée-sortie sur le fichier de calibration.
    Io(String),
}

impl fmt::Display for CalibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CalibError::NoServer => write!(f, "aucun serveur de temps configuré"),
            CalibError::InvalidArgument(m) => write!(f, "paramètre invalide : {m}"),
            CalibError::Network { server, message } => {
                write!(f, "erreur réseau avec {server} : {message}")
            }
            CalibError::Timeout { server } => write!(f, "pas de réponse de {server}"),
            CalibError::ShortPacket(n) => write!(f, "paquet SNTP trop court ({n} octets)"),
            CalibError::BadMode(m) => write!(f, "mode SNTP inattendu ({m})"),
            CalibError::KissOfDeath(c) => write!(f, "le serveur refuse de répondre (code {c})"),
            CalibError::Unsynchronized => write!(f, "serveur de temps non synchronisé"),
            CalibError::OriginMismatch => {
                write!(f, "réponse SNTP qui ne correspond pas à la requête")
            }
            CalibError::ZeroTransmitTime => write!(f, "réponse SNTP sans heure d'émission"),
            CalibError::NegativeDelay(d) => {
                write!(f, "délai aller-retour négatif ({:.1} ms)", d * 1e3)
            }
            CalibError::SystemTime(m) => write!(f, "horloge système inutilisable : {m}"),
            CalibError::ClockNotSynchronized => write!(
                f,
                "l'horloge système n'est pas synchronisée : elle ne peut servir de référence"
            ),
            CalibError::StoreNotFound(p) => {
                write!(f, "fichier de calibration absent : {}", p.display())
            }
            CalibError::StoreCorrupt(m) => write!(f, "fichier de calibration corrompu : {m}"),
            CalibError::Io(m) => write!(f, "erreur d'accès au fichier de calibration : {m}"),
        }
    }
}

impl std::error::Error for CalibError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_en_francais() {
        // Préparation
        let erreurs = [
            CalibError::NoServer,
            CalibError::InvalidArgument("x"),
            CalibError::Network {
                server: "s".into(),
                message: "m".into(),
            },
            CalibError::Timeout { server: "s".into() },
            CalibError::ShortPacket(3),
            CalibError::BadMode(1),
            CalibError::KissOfDeath("RATE".into()),
            CalibError::Unsynchronized,
            CalibError::OriginMismatch,
            CalibError::ZeroTransmitTime,
            CalibError::NegativeDelay(-0.01),
            CalibError::SystemTime("t".into()),
            CalibError::ClockNotSynchronized,
            CalibError::StoreNotFound(PathBuf::from("a.toml")),
            CalibError::StoreCorrupt("c".into()),
            CalibError::Io("i".into()),
        ];
        // Action
        let textes: Vec<String> = erreurs.iter().map(|e| e.to_string()).collect();
        // Assertion
        assert!(textes.iter().all(|t| !t.is_empty()));
        assert!(textes[6].contains("RATE"));
        assert!(textes[10].contains("-10.0 ms"));
        assert!(textes[13].contains("a.toml"));
    }
}
