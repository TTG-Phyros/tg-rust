// SPDX-License-Identifier: GPL-2.0-only
//! Liste des périphériques d'entrée audio (cpal).
//!
//! tg n'utilise que l'entrée par défaut (`Pa_GetDefaultInputDevice()` dans
//! `start_portaudio()`, `legacy/src/audio.c`) ; ici l'utilisateur peut en
//! choisir une par son nom exact.
//!
//! ```
//! // Fonctionne aussi sans carte son : la liste est alors vide (ou en erreur).
//! for d in tg_audio::list_input_devices().unwrap_or_default() {
//!     println!("{} ({} canaux, {:?} Hz)", d.name, d.max_channels, d.sample_rates);
//! }
//! ```

use crate::AudioError;
use cpal::traits::{DeviceTrait, HostTrait};

/// Fréquences d'échantillonnage usuelles testées sur chaque périphérique, en Hz.
pub const STANDARD_SAMPLE_RATES: [u32; 9] = [
    8000, 16000, 22050, 32000, 44100, 48000, 88200, 96000, 192000,
];

/// Description d'un périphérique d'entrée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Nom donné par le système (sert à le choisir dans
    /// [`CaptureConfig::device`](crate::CaptureConfig::device)).
    pub name: String,
    /// Vrai pour l'entrée par défaut du système.
    pub is_default: bool,
    /// Fréquences de [`STANDARD_SAMPLE_RATES`] prises en charge, en Hz, croissantes.
    pub sample_rates: Vec<u32>,
    /// Nombre maximal de canaux d'entrée.
    pub max_channels: u16,
}

/// Liste les périphériques d'entrée de l'hôte audio par défaut (WASAPI,
/// ALSA, CoreAudio…). Un périphérique dont le nom est illisible est omis.
///
/// # Erreurs
/// [`AudioError::Backend`] si l'énumération échoue.
pub fn list_input_devices() -> Result<Vec<DeviceInfo>, AudioError> {
    let host = cpal::default_host();
    let default = default_input_device_name();
    let devices = host
        .input_devices()
        .map_err(|e| AudioError::Backend(e.to_string()))?;
    Ok(devices
        .filter_map(|d| {
            let name = d.name().ok()?;
            let ranges: Vec<(u16, u32, u32)> = d
                .supported_input_configs()
                .map(|it| {
                    it.map(|c| (c.channels(), c.min_sample_rate().0, c.max_sample_rate().0))
                        .collect()
                })
                .unwrap_or_default();
            Some(DeviceInfo {
                is_default: default.as_deref() == Some(name.as_str()),
                name,
                sample_rates: rates_in_ranges(ranges.iter().map(|&(_, lo, hi)| (lo, hi))),
                max_channels: ranges.iter().map(|r| r.0).max().unwrap_or(0),
            })
        })
        .collect())
}

/// Nom de l'entrée par défaut du système, s'il y en a une.
pub fn default_input_device_name() -> Option<String> {
    cpal::default_host().default_input_device()?.name().ok()
}

/// Trouve l'entrée de nom exact `name`, ou l'entrée par défaut si `None`.
pub(crate) fn find_input_device(name: Option<&str>) -> Result<cpal::Device, AudioError> {
    let host = cpal::default_host();
    match name {
        None => host.default_input_device().ok_or(AudioError::NoDevice),
        Some(wanted) => host
            .input_devices()
            .map_err(|e| AudioError::Backend(e.to_string()))?
            .find(|d| d.name().is_ok_and(|n| n == wanted))
            .ok_or_else(|| AudioError::DeviceNotFound(wanted.to_string())),
    }
}

/// Fréquences usuelles (Hz) comprises dans au moins une plage `(min, max)`.
pub(crate) fn rates_in_ranges(ranges: impl Iterator<Item = (u32, u32)> + Clone) -> Vec<u32> {
    STANDARD_SAMPLE_RATES
        .into_iter()
        .filter(|r| ranges.clone().any(|(lo, hi)| (lo..=hi).contains(r)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequences_dans_les_plages() {
        // préparation
        let plages = [(44100, 48000), (8000, 8000), (100_000, 300_000)];
        // action
        let r = rates_in_ranges(plages.into_iter());
        // assertion
        assert_eq!(r, vec![8000, 44100, 48000, 192000]);
    }

    #[test]
    fn frequences_plages_vides_ou_inversees() {
        // préparation / action
        let vide = rates_in_ranges(std::iter::empty());
        let inversee = rates_in_ranges([(48000, 44100)].into_iter());
        // assertion
        assert!(vide.is_empty());
        assert!(inversee.is_empty());
    }

    /// Seul test qui interroge le vrai pilote audio. cpal 0.15 garde un
    /// énumérateur WASAPI global, créé dans le premier thread qui l'utilise ;
    /// libtest donne un thread à chaque test et le termine ensuite, ce qui
    /// libère COM et rend l'énumérateur invalide pour le test suivant
    /// (violation d'accès constatée en CI Windows). Tout est donc fait ici.
    #[test]
    fn pilote_reel_sans_echouer() {
        // préparation / action : peut ne rien trouver (machine sans carte son)
        let liste = list_input_devices();
        let defaut = default_input_device_name();
        let absent = find_input_device(Some("périphérique qui n'existe pas ×42"));
        let capture = crate::capture::Capture::start(&crate::capture::CaptureConfig {
            device: Some("périphérique qui n'existe pas ×42".into()),
            sample_rate: None,
        });
        // assertion : cohérence quand l'énumération réussit
        if let Ok(liste) = liste {
            assert!(liste.iter().filter(|d| d.is_default).count() <= 1);
            for d in &liste {
                assert!(d.sample_rates.windows(2).all(|w| w[0] < w[1]));
            }
            if liste.iter().any(|d| d.is_default) {
                assert!(defaut.is_some());
            }
        }
        assert!(matches!(
            absent,
            Err(AudioError::DeviceNotFound(_)) | Err(AudioError::Backend(_))
        ));
        assert!(matches!(
            capture.err(),
            Some(AudioError::DeviceNotFound(_)) | Some(AudioError::Backend(_))
        ));
    }
}
