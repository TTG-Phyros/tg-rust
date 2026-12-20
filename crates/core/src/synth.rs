// SPDX-License-Identifier: GPL-2.0-only
//! Générateur de signal de montre synthétique, aux paramètres connus.
//!
//! Chaque battement est modélisé par deux clics (sinusoïdes amorties à
//! 6 kHz) : le **déverrouillage**, puis le **choc principal**, plus fort,
//! qui arrive après la durée d'impulsion `t = P·asin(LA/(2A))/π`
//! (la relation qu'inverse `compute_amplitude()` de tg). Le tac suit le tic
//! d'une demi-période plus le beat error. On peut ajouter un bruit blanc
//! gaussien et simuler une carte son dont le quartz est décalé de quelques
//! ppm. Le générateur est déterministe (graine fixée).
//!
//! ```
//! use tg_core::synth::{generate, SynthParams};
//! let p = SynthParams { duration_s: 1.0, ..SynthParams::default() };
//! let s = generate(&p).unwrap();
//! assert_eq!(s.len(), 44100);
//! ```

use std::f64::consts::PI;
use std::fmt;

/// Paramètres du signal synthétique.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SynthParams {
    /// Fréquence d'échantillonnage nominale, en Hz (16 000 à 384 000).
    pub sample_rate: u32,
    /// Cadence de la montre, en bph (12 000 à 72 000).
    pub bph: u32,
    /// Marche injectée, en s/j (±1000).
    pub rate_s_per_day: f64,
    /// Beat error injecté, en ms (intervalle tic→tac = P/2 + be).
    pub beat_error_ms: f64,
    /// Amplitude du balancier, en degrés (> LA/2, ≤ 360).
    pub amplitude_deg: f64,
    /// Angle de levée, en degrés (10 à 90).
    pub lift_angle_deg: f64,
    /// Écart-type du bruit blanc, relatif au choc principal (≥ 0).
    pub noise_rms: f64,
    /// Durée, en secondes (> 0, ≤ 3600).
    pub duration_s: f64,
    /// Erreur simulée de la carte son, en ppm (±2000) : elle échantillonne
    /// réellement à `sample_rate·(1 + ppm·10⁻⁶)`.
    pub card_ppm: f64,
    /// Amplitude crête du choc principal (0 à 1).
    pub gain: f64,
    /// Graine du générateur de bruit.
    pub seed: u64,
}

impl Default for SynthParams {
    fn default() -> Self {
        SynthParams {
            sample_rate: 44100,
            bph: 21600,
            rate_s_per_day: 0.0,
            beat_error_ms: 0.0,
            amplitude_deg: 270.0,
            lift_angle_deg: 52.0,
            noise_rms: 0.01,
            duration_s: 30.0,
            card_ppm: 0.0,
            gain: 0.5,
            seed: 1,
        }
    }
}

/// Paramètre de synthèse invalide (nom du paramètre).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SynthError(pub &'static str);

impl fmt::Display for SynthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "paramètre de synthèse invalide : {}", self.0)
    }
}

impl std::error::Error for SynthError {}

const CARRIER_HZ: f64 = 6000.0;
const DECAY_S: f64 = 0.000_25;
const UNLOCK_GAIN: f64 = 0.4;

/// Générateur pseudo-aléatoire xorshift64* avec loi normale (Box-Muller).
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// Crée un générateur ; une graine nulle est remplacée par une constante.
    pub fn new(seed: u64) -> Self {
        Rng(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    /// Réel uniforme dans ]0, 1].
    pub fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let v = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((v >> 11) as f64 + 1.0) / (1u64 << 53) as f64
    }

    /// Réel de loi normale centrée réduite.
    pub fn normal(&mut self) -> f64 {
        let (u1, u2) = (self.uniform(), self.uniform());
        (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
    }
}

fn check(cond: bool, name: &'static str) -> Result<(), SynthError> {
    if cond {
        Ok(())
    } else {
        Err(SynthError(name))
    }
}

/// Durée d'impulsion (s) d'un battement : `P·asin(LA/(2A))/π`.
pub fn pulse_duration_s(period_s: f64, lift_angle_deg: f64, amplitude_deg: f64) -> f64 {
    period_s * (lift_angle_deg / (2.0 * amplitude_deg)).asin() / PI
}

/// Ajoute un clic (sinusoïde amortie) commençant à `t0` secondes.
fn add_click(out: &mut [f32], sr_real: f64, t0: f64, gain: f64) {
    let start = (t0 * sr_real).ceil().max(0.0) as usize;
    let end = (((t0 + 12.0 * DECAY_S) * sr_real).ceil() as usize).min(out.len());
    for (n, v) in out.iter_mut().enumerate().take(end).skip(start) {
        let t = n as f64 / sr_real - t0;
        *v += (gain * (-t / DECAY_S).exp() * (2.0 * PI * CARRIER_HZ * t).sin()) as f32;
    }
}

/// Génère le signal mono décrit par `p`.
///
/// # Erreurs
/// [`SynthError`] si un paramètre est hors de sa plage (ou NaN).
pub fn generate(p: &SynthParams) -> Result<Vec<f32>, SynthError> {
    check((16_000..=384_000).contains(&p.sample_rate), "sample_rate")?;
    check((12_000..=72_000).contains(&p.bph), "bph")?;
    check(p.rate_s_per_day.abs() <= 1000.0, "rate_s_per_day")?;
    check((10.0..=90.0).contains(&p.lift_angle_deg), "lift_angle_deg")?;
    check(
        p.amplitude_deg > p.lift_angle_deg / 2.0 && p.amplitude_deg <= 360.0,
        "amplitude_deg",
    )?;
    check(p.noise_rms >= 0.0 && p.noise_rms.is_finite(), "noise_rms")?;
    check(p.duration_s > 0.0 && p.duration_s <= 3600.0, "duration_s")?;
    check(p.card_ppm.abs() <= 2000.0, "card_ppm")?;
    check((0.0..=1.0).contains(&p.gain), "gain")?;
    let period = 7200.0 / p.bph as f64 / (1.0 + p.rate_s_per_day / 86400.0);
    let be = p.beat_error_ms / 1000.0;
    check(be.abs() < period / 8.0, "beat_error_ms")?;

    let sr = p.sample_rate as f64;
    let sr_real = sr * (1.0 + p.card_ppm * 1e-6);
    let n = (p.duration_s * sr).round() as usize;
    let mut out = vec![0.0f32; n];
    let pulse = pulse_duration_s(period, p.lift_angle_deg, p.amplitude_deg);
    let t_end = n as f64 / sr_real;
    let mut k = 0u64;
    loop {
        let tic = 0.02 + k as f64 * period;
        if tic > t_end {
            break;
        }
        for unlock in [tic, tic + period / 2.0 + be] {
            add_click(&mut out, sr_real, unlock, p.gain * UNLOCK_GAIN);
            add_click(&mut out, sr_real, unlock + pulse, p.gain);
        }
        k += 1;
    }
    if p.noise_rms > 0.0 {
        let mut rng = Rng::new(p.seed);
        let sigma = p.noise_rms * p.gain;
        for v in out.iter_mut() {
            *v += (sigma * rng.normal()) as f32;
        }
    }
    Ok(out)
}

/// Génère le signal d'une montre à quartz : un clic par seconde exacte,
/// capté par une carte décalée de `card_ppm` ppm.
///
/// # Erreurs
/// [`SynthError`] si un paramètre est hors de sa plage.
pub fn generate_quartz(
    sample_rate: u32,
    duration_s: f64,
    card_ppm: f64,
    noise_rms: f64,
    seed: u64,
) -> Result<Vec<f32>, SynthError> {
    check((16_000..=384_000).contains(&sample_rate), "sample_rate")?;
    check(duration_s > 0.0 && duration_s <= 36_000.0, "duration_s")?;
    check(card_ppm.abs() <= 2000.0, "card_ppm")?;
    check(noise_rms >= 0.0 && noise_rms.is_finite(), "noise_rms")?;
    let sr = sample_rate as f64;
    let sr_real = sr * (1.0 + card_ppm * 1e-6);
    let n = (duration_s * sr).round() as usize;
    let mut out = vec![0.0f32; n];
    let mut k = 0u64;
    while (k as f64 + 0.3) * sr_real < n as f64 + sr_real {
        add_click(&mut out, sr_real, k as f64 + 0.3, 0.5);
        k += 1;
    }
    if noise_rms > 0.0 {
        let mut rng = Rng::new(seed);
        for v in out.iter_mut() {
            *v += (0.5 * noise_rms * rng.normal()) as f32;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parametres_invalides() {
        let d = SynthParams::default();
        let cas = [
            (
                SynthParams {
                    sample_rate: 1000,
                    ..d
                },
                "sample_rate",
            ),
            (SynthParams { bph: 100, ..d }, "bph"),
            (
                SynthParams {
                    rate_s_per_day: f64::NAN,
                    ..d
                },
                "rate_s_per_day",
            ),
            (
                SynthParams {
                    lift_angle_deg: 5.0,
                    ..d
                },
                "lift_angle_deg",
            ),
            (
                SynthParams {
                    amplitude_deg: 20.0,
                    ..d
                },
                "amplitude_deg",
            ),
            (
                SynthParams {
                    amplitude_deg: f64::INFINITY,
                    ..d
                },
                "amplitude_deg",
            ),
            (
                SynthParams {
                    noise_rms: -1.0,
                    ..d
                },
                "noise_rms",
            ),
            (
                SynthParams {
                    duration_s: 0.0,
                    ..d
                },
                "duration_s",
            ),
            (SynthParams { card_ppm: 1e6, ..d }, "card_ppm"),
            (SynthParams { gain: 2.0, ..d }, "gain"),
            (
                SynthParams {
                    beat_error_ms: 100.0,
                    ..d
                },
                "beat_error_ms",
            ),
        ];
        for (p, nom) in cas {
            assert_eq!(generate(&p), Err(SynthError(nom)));
        }
        assert!(SynthError("x").to_string().contains('x'));
        assert!(generate_quartz(10, 1.0, 0.0, 0.0, 1).is_err());
        assert!(generate_quartz(44100, -1.0, 0.0, 0.0, 1).is_err());
        assert!(generate_quartz(44100, 1.0, 1e9, 0.0, 1).is_err());
        assert!(generate_quartz(44100, 1.0, 0.0, f64::NAN, 1).is_err());
    }

    #[test]
    fn deterministe_et_borne() {
        let p = SynthParams {
            duration_s: 2.0,
            ..SynthParams::default()
        };
        let a = generate(&p).unwrap();
        assert_eq!(a, generate(&p).unwrap());
        assert!(a.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        let b = generate(&SynthParams { seed: 2, ..p }).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn clics_aux_bons_instants() {
        let p = SynthParams {
            duration_s: 1.0,
            noise_rms: 0.0,
            ..SynthParams::default()
        };
        let s = generate(&p).unwrap();
        // aucun son avant le premier déverrouillage (20 ms)
        assert!(s[..800].iter().all(|&v| v == 0.0));
        assert!(s[882..900].iter().any(|&v| v != 0.0));
    }

    #[test]
    fn rng_et_impulsion() {
        let mut r = Rng::new(0);
        let u = r.uniform();
        assert!(u > 0.0 && u <= 1.0);
        let m: f64 = (0..20000).map(|_| r.normal()).sum::<f64>() / 20000.0;
        assert!(m.abs() < 0.05);
        let t = pulse_duration_s(1.0 / 3.0, 52.0, 270.0);
        assert!((t * 1000.0 - 10.24).abs() < 0.05, "{t}");
    }

    #[test]
    fn quartz_un_clic_par_seconde() {
        let s = generate_quartz(16000, 3.0, 0.0, 0.0, 1).unwrap();
        assert_eq!(s.len(), 48000);
        let actifs = s
            .chunks(16000)
            .filter(|c| c.iter().any(|&v| v != 0.0))
            .count();
        assert_eq!(actifs, 3);
    }
}
