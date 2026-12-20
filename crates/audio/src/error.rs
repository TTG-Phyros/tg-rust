// SPDX-License-Identifier: GPL-2.0-only
//! Erreurs de la capture audio.
//!
//! Équivalent des messages `error(...)` de `start_portaudio()`
//! (`legacy/src/audio.c`), regroupés dans un type d'erreur.
//!
//! ```
//! use tg_audio::AudioError;
//! let e = AudioError::DeviceNotFound("Micro USB".into());
//! assert_eq!(e.to_string(), "périphérique d'entrée introuvable : « Micro USB »");
//! ```

use std::fmt;

/// Erreur de capture audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    /// Aucun périphérique d'entrée par défaut (pas de micro ni d'entrée ligne).
    NoDevice,
    /// Aucun périphérique d'entrée ne porte exactement ce nom.
    DeviceNotFound(String),
    /// Le périphérique ne propose pas de configuration utilisable
    /// (fréquence en Hz demandée absente, format d'échantillon inconnu…).
    UnsupportedConfig(String),
    /// Erreur renvoyée par le système audio (cpal), message d'origine.
    Backend(String),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::NoDevice => f.write_str("aucun périphérique d'entrée audio"),
            AudioError::DeviceNotFound(n) => {
                write!(f, "périphérique d'entrée introuvable : « {n} »")
            }
            AudioError::UnsupportedConfig(s) => {
                write!(f, "configuration audio non prise en charge : {s}")
            }
            AudioError::Backend(s) => write!(f, "erreur du système audio : {s}"),
        }
    }
}

impl std::error::Error for AudioError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_en_francais() {
        // préparation
        let cas = [
            (AudioError::NoDevice, "aucun périphérique d'entrée audio"),
            (
                AudioError::DeviceNotFound("X".into()),
                "périphérique d'entrée introuvable : « X »",
            ),
            (
                AudioError::UnsupportedConfig("12 Hz".into()),
                "configuration audio non prise en charge : 12 Hz",
            ),
            (
                AudioError::Backend("panne".into()),
                "erreur du système audio : panne",
            ),
        ];
        for (erreur, attendu) in cas {
            // action
            let texte = erreur.to_string();
            // assertion
            assert_eq!(texte, attendu);
        }
    }

    #[test]
    fn implemente_error() {
        // préparation
        let e: Box<dyn std::error::Error> = Box::new(AudioError::NoDevice);
        // action / assertion
        assert!(e.source().is_none());
    }
}
