// SPDX-License-Identifier: GPL-2.0-only
//! Session de calibration de la carte son par NTP, sans montre.
//!
//! Principe : on compte les trames audio reçues pendant ~1 h et on les
//! rapporte au temps de référence :
//! `erreur (ppm) = (N_reçues / (f_nominale × T_ref) − 1) × 10⁶`
//! (1 ppm = 0,0864 s/j).
//!
//! Tous les temps sont dans la base monotone commune
//! ([`tg_core::clock::mono_now_s`]) et **passés explicitement** : la session
//! ne lit aucune horloge, ce qui la rend testable avec un temps simulé.
//!
//! Estimation :
//! 1. régression des trames cumulées contre le temps monotone (tous les
//!    blocs, décimés à ~1 point/s) → `R_m`, trames par seconde monotone ;
//! 2. régression pondérée des écarts NTP contre le temps monotone → pente
//!    `s_o` ; comme `écart = réf − mono + cte`, `d(réf)/d(mono) = 1 + s_o`
//!    (dérive de l'horloge monotone elle-même) ;
//! 3. trames par seconde de référence `R_ref = R_m / (1 + s_o)`, puis
//!    `ppm = (R_ref / f_nominale − 1) × 10⁶`.
//!
//! Incertitude à 95 % : `U = 2 × 10⁶ × (R_ref / f) × √((σ_Rm / R_m)² + (σ_so / (1 + s_o))²)`,
//! où `σ_Rm` vient des résidus de la régression audio, et `σ_so` de la
//! régression NTP pondérée avec `σ_i = délai_i / √12` (erreur d'écart
//! uniforme dans ±délai/2), agrandie par le facteur de Birge si les écarts
//! sont plus dispersés que ne le prévoient les délais. Pas d'estimation
//! avant 3 salves NTP.
//!
//! ```
//! use tg_calib::{AudioStamp, NtpCalibConfig, NtpCalibration, NtpSample, SessionState};
//! let mut cal = NtpCalibration::new(NtpCalibConfig::default()); // 44 100 Hz
//! for k in 0..=3600u64 {
//!     let t = k as f64; // horloge monotone parfaite, carte à +10 ppm
//!     let frames_total = (44100.0 * (1.0 + 10e-6) * t) as u64;
//!     cal.on_audio(&[AudioStamp { frames_total, mono_s: t }]);
//!     if cal.needs_burst(t) {
//!         cal.on_ntp(NtpSample { server: "exemple".into(), mono_s: t, offset_s: 0.0, delay_s: 0.01 });
//!     }
//! }
//! let e = cal.estimate().unwrap();
//! assert!((e.ppm - 10.0).abs() < e.uncertainty_ppm);
//! assert_eq!(e.state, SessionState::Converged);
//! ```

use tg_core::results::{ppm_to_s_per_day, s_per_day_to_ppm};

use crate::regression::{linear_fit, weighted_fit, Fit};
use crate::sntp::NtpSample;

/// Écart maximal plausible entre la fréquence mesurée et la nominale, en ppm.
pub const MAX_PLAUSIBLE_PPM: f64 = 2000.0;
/// Nombre minimal de salves NTP pour une estimation et pour converger.
pub const MIN_BURSTS: usize = 3;
/// Seuil plancher de détection d'un saut d'horloge, en s.
pub const JUMP_FLOOR_S: f64 = 0.02;
/// Seuil de détection d'un saut d'horloge, en écarts-types des résidus NTP.
pub const JUMP_SIGMAS: f64 = 5.0;
/// Dérive maximale admise de l'horloge monotone entre deux salves quand la
/// tendance n'est pas encore connue (sans unité : 500 ppm).
const MAX_MONO_DRIFT: f64 = 500e-6;
/// Incertitude plancher d'un écart NTP, en s (résolution des horodatages).
const MIN_NTP_SIGMA_S: f64 = 1e-4;
/// Intervalle initial entre deux points audio conservés, en s.
const AUDIO_DECIMATION_S: f64 = 1.0;
/// Nombre maximal de points audio conservés (au-delà, un sur deux est
/// éliminé et l'intervalle doublé).
const MAX_AUDIO_POINTS: usize = 8192;
/// Durée des fenêtres sur lesquelles on prend le retard minimal des
/// callbacks audio, en s.
pub const AUDIO_FLOOR_WINDOW_S: f64 = 10.0;
/// Saut du retard minimal des callbacks (deuxième différence entre
/// fenêtres) au-delà duquel on conclut à une perte d'échantillons, en s.
pub const AUDIO_STEP_S: f64 = 0.01;

/// Horodatage d'un bloc audio : trames reçues depuis le démarrage de la
/// capture, et instant monotone (s) du callback qui les a livrées.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioStamp {
    /// Trames cumulées depuis le démarrage, à la fin du bloc.
    pub frames_total: u64,
    /// Instant du callback dans la base monotone commune, en s.
    pub mono_s: f64,
}

/// Paramètres d'une session.
#[derive(Debug, Clone, PartialEq)]
pub struct NtpCalibConfig {
    /// Fréquence nominale de la carte, en Hz.
    pub nominal_rate: u32,
    /// Incertitude visée (95 %), en s/j.
    pub target_s_per_day: f64,
    /// Intervalle entre deux salves NTP, en s.
    pub burst_interval_s: f64,
    /// Nombre de requêtes par salve (pour [`crate::best_of_burst`]).
    pub burst_size: usize,
    /// Durée au-delà de laquelle une session non convergée est abandonnée, en s.
    pub max_duration_s: f64,
}

impl Default for NtpCalibConfig {
    /// 44 100 Hz, cible 0,3 s/j, salve de 8 requêtes toutes les 300 s, 2 h au plus.
    fn default() -> Self {
        NtpCalibConfig {
            nominal_rate: 44100,
            target_s_per_day: 0.3,
            burst_interval_s: 300.0,
            burst_size: 8,
            max_duration_s: 7200.0,
        }
    }
}

/// État d'une session.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionState {
    /// Mesure en cours.
    Running,
    /// Incertitude cible atteinte avec au moins [`MIN_BURSTS`] salves.
    Converged,
    /// Mesure inutilisable (raison) : perte d'échantillons, saut d'horloge,
    /// incohérence, paramètres invalides ou durée maximale dépassée.
    Invalid(String),
}

/// Estimation courante de l'erreur de la carte.
#[derive(Debug, Clone, PartialEq)]
pub struct Estimate {
    /// Erreur de la carte, en ppm (positive : la carte va trop vite).
    pub ppm: f64,
    /// Même erreur, en s/j.
    pub s_per_day: f64,
    /// Incertitude à 95 % (2σ), en ppm.
    pub uncertainty_ppm: f64,
    /// Incertitude à 95 % (2σ), en s/j.
    pub uncertainty_s_per_day: f64,
    /// Durée couverte par les données, en s.
    pub elapsed_s: f64,
    /// Avancement vers l'incertitude cible (0 à 1).
    pub progress: f64,
    /// Nombre de salves NTP retenues.
    pub ntp_points: usize,
    /// État de la session.
    pub state: SessionState,
}

/// Session de calibration NTP (voir la documentation du module).
#[derive(Debug, Clone)]
pub struct NtpCalibration {
    cfg: NtpCalibConfig,
    first: Option<AudioStamp>,
    last: Option<AudioStamp>,
    audio_t: Vec<f64>,
    audio_f: Vec<f64>,
    decim_s: f64,
    ntp: Vec<NtpSample>,
    invalid: Option<String>,
    /// Début de la fenêtre courante et retard minimal observé dedans.
    floor_window: Option<(f64, f64)>,
    /// Retards minimaux des dernières fenêtres closes (au plus 3).
    floors: Vec<f64>,
}

impl NtpCalibration {
    /// Nouvelle session. Des paramètres invalides (fréquence nulle, cible ou
    /// intervalle non strictement positifs) la rendent d'emblée
    /// [`SessionState::Invalid`].
    pub fn new(cfg: NtpCalibConfig) -> Self {
        let invalid = if cfg.nominal_rate == 0 {
            Some("fréquence nominale nulle")
        } else if !(cfg.target_s_per_day.is_finite() && cfg.target_s_per_day > 0.0) {
            Some("incertitude cible invalide")
        } else if !(cfg.burst_interval_s.is_finite() && cfg.burst_interval_s > 0.0) {
            Some("intervalle entre salves invalide")
        } else {
            None
        };
        NtpCalibration {
            cfg,
            first: None,
            last: None,
            audio_t: Vec::new(),
            audio_f: Vec::new(),
            decim_s: AUDIO_DECIMATION_S,
            ntp: Vec::new(),
            invalid: invalid.map(str::to_string),
            floor_window: None,
            floors: Vec::new(),
        }
    }

    /// Paramètres de la session.
    pub fn config(&self) -> &NtpCalibConfig {
        &self.cfg
    }

    fn fail(&mut self, reason: String) {
        if self.invalid.is_none() {
            self.invalid = Some(reason);
        }
    }

    /// Ajoute des horodatages de blocs audio, dans l'ordre. Un compteur de
    /// trames ou un temps monotone qui recule, ou un temps non fini, rend la
    /// session invalide.
    pub fn on_audio(&mut self, stamps: &[AudioStamp]) {
        for s in stamps {
            if self.invalid.is_some() {
                return;
            }
            if !s.mono_s.is_finite() {
                return self.fail("horodatage audio non fini".to_string());
            }
            if let Some(last) = self.last {
                if s.frames_total < last.frames_total {
                    return self.fail("le compteur de trames audio recule".to_string());
                }
                if s.mono_s < last.mono_s {
                    return self.fail("l'horodatage des blocs audio recule".to_string());
                }
            }
            let first = *self.first.get_or_insert(*s);
            self.last = Some(*s);
            if let Some(reason) = self.audio_step(s, first) {
                return self.fail(reason);
            }
            if self
                .audio_t
                .last()
                .is_none_or(|&t| s.mono_s >= t + self.decim_s)
            {
                self.audio_t.push(s.mono_s);
                self.audio_f
                    .push((s.frames_total - first.frames_total) as f64);
                if self.audio_t.len() > MAX_AUDIO_POINTS {
                    let mut i = 0;
                    self.audio_t.retain(|_| {
                        i += 1;
                        i % 2 == 1
                    });
                    let mut i = 0;
                    self.audio_f.retain(|_| {
                        i += 1;
                        i % 2 == 1
                    });
                    self.decim_s *= 2.0;
                }
            }
        }
    }

    /// Suit le retard minimal des callbacks (temps monotone moins temps
    /// audio nominal) par fenêtres de [`AUDIO_FLOOR_WINDOW_S`]. Un callback
    /// en retard ne relève que quelques points, pas le minimum d'une
    /// fenêtre ; une perte d'échantillons, elle, le décale durablement. La
    /// deuxième différence des minima élimine la dérive de la carte.
    fn audio_step(&mut self, s: &AudioStamp, first: AudioStamp) -> Option<String> {
        let lag = (s.mono_s - first.mono_s)
            - (s.frames_total - first.frames_total) as f64 / self.cfg.nominal_rate as f64;
        let (start, min) = self.floor_window.get_or_insert((s.mono_s, lag));
        if s.mono_s - *start < AUDIO_FLOOR_WINDOW_S {
            *min = min.min(lag);
            return None;
        }
        let closed = *min;
        self.floor_window = Some((s.mono_s, lag));
        self.floors.push(closed);
        if self.floors.len() > 3 {
            self.floors.remove(0);
        }
        if let [a, b, c] = self.floors[..] {
            let step = (c - b) - (b - a);
            if step.abs() > AUDIO_STEP_S {
                return Some(format!(
                    "perte d'échantillons audio d'environ {:.0} ms détectée dans les horodatages",
                    step.abs() * 1000.0
                ));
            }
        }
        None
    }

    /// Ajoute la meilleure mesure d'une salve NTP. Un écart qui s'éloigne de
    /// la tendance de plus de `max(5σ, 20 ms) + délai/2` est un saut
    /// d'horloge : la session devient invalide.
    pub fn on_ntp(&mut self, s: NtpSample) {
        if self.invalid.is_some() {
            return;
        }
        if !(s.mono_s.is_finite() && s.offset_s.is_finite() && s.delay_s.is_finite()) {
            return self.fail("mesure NTP non finie".to_string());
        }
        if self.ntp.last().is_some_and(|l| s.mono_s <= l.mono_s) {
            return self.fail("mesures NTP non chronologiques".to_string());
        }
        if let Some(reason) = self.jump(&s) {
            return self.fail(reason);
        }
        self.ntp.push(s);
    }

    /// Signale un problème d'intégrité du flux audio (perte d'échantillons,
    /// erreur du périphérique) : la session devient invalide.
    pub fn on_integrity_problem(&mut self, what: &str) {
        self.fail(format!("perte d'échantillons audio : {what}"));
    }

    /// Vrai s'il faut lancer une salve NTP à l'instant monotone `mono_now`
    /// (s) : au début, puis toutes les `burst_interval_s`. Faux si la session
    /// est invalide. Après une salve échouée, c'est à l'appelant d'attendre
    /// avant de réessayer.
    pub fn needs_burst(&self, mono_now: f64) -> bool {
        self.invalid.is_none()
            && self
                .ntp
                .last()
                .is_none_or(|l| mono_now >= l.mono_s + self.cfg.burst_interval_s)
    }

    /// Instant monotone (s) où la session devrait se terminer, prévu à
    /// l'instant `mono_now` : on simule les salves à venir jusqu'à ce que
    /// l'incertitude atteigne la cible, sans dépasser la durée maximale.
    /// `None` avant la première salve.
    pub fn expected_end(&self, mono_now: f64) -> Option<f64> {
        let (first, last) = (self.ntp.first()?, self.ntp.last()?);
        // U est proportionnelle à 1/√Sxx, Sxx = Σ(t − t̄)² sur les salves
        let (mut n, mut mean, mut sxx) = (0usize, 0.0, 0.0);
        let mut add = |t: f64| {
            n += 1;
            let d = t - mean;
            mean += d / n as f64;
            sxx += d * (t - mean);
            (n, sxx)
        };
        let (mut count, mut sum) = (0, 0.0);
        for s in &self.ntp {
            (count, sum) = add(s.mono_s);
        }
        let target_ppm = s_per_day_to_ppm(self.cfg.target_s_per_day);
        let needed = match self.estimate() {
            Some(e) => sum * (e.uncertainty_ppm / target_ppm).powi(2),
            None => (2e6 * Self::ntp_sigma(last.delay_s) / target_ppm).powi(2),
        };
        let start = self
            .audio_t
            .first()
            .map_or(first.mono_s, |a| a.min(first.mono_s));
        let limit = start + self.cfg.max_duration_s;
        let mut t = last.mono_s;
        while (count < MIN_BURSTS || sum < needed) && t < limit {
            t = (t + self.cfg.burst_interval_s).max(mono_now);
            (count, sum) = add(t);
        }
        Some(t.min(limit))
    }

    /// État courant, même quand il n'y a pas encore d'estimation.
    pub fn state(&self) -> SessionState {
        match self.estimate() {
            Some(e) => e.state,
            None => self
                .invalid
                .clone()
                .map_or(SessionState::Running, SessionState::Invalid),
        }
    }

    fn ntp_sigma(delay_s: f64) -> f64 {
        (delay_s.max(0.0) / 12f64.sqrt()).max(MIN_NTP_SIGMA_S)
    }

    fn ntp_fit(&self) -> Option<Fit> {
        let x: Vec<f64> = self.ntp.iter().map(|s| s.mono_s).collect();
        let y: Vec<f64> = self.ntp.iter().map(|s| s.offset_s).collect();
        let sigma: Vec<f64> = self
            .ntp
            .iter()
            .map(|s| Self::ntp_sigma(s.delay_s))
            .collect();
        weighted_fit(&x, &y, &sigma)
    }

    fn jump(&self, s: &NtpSample) -> Option<String> {
        let half = s.delay_s.max(0.0) / 2.0;
        let (pred, tol) = if let Some(fit) = self.ntp_fit() {
            let tol = (JUMP_SIGMAS * fit.rms_residual).max(JUMP_FLOOR_S) + half;
            (fit.predict(s.mono_s), tol)
        } else {
            let last = self.ntp.last()?;
            let drift = MAX_MONO_DRIFT * (s.mono_s - last.mono_s);
            let tol = JUMP_FLOOR_S + half + last.delay_s.max(0.0) / 2.0 + drift;
            (last.offset_s, tol)
        };
        let dev = s.offset_s - pred;
        (dev.abs() > tol)
            .then(|| format!("saut d'horloge de {dev:+.3} s détecté (tolérance {tol:.3} s)"))
    }

    /// Estimation courante, ou `None` tant qu'il manque des données (moins
    /// de 3 points audio ou de [`MIN_BURSTS`] salves NTP) ou si le calcul
    /// n'aboutit pas (fréquence nominale nulle…).
    pub fn estimate(&self) -> Option<Estimate> {
        let audio = linear_fit(&self.audio_t, &self.audio_f)?;
        if self.ntp.len() < MIN_BURSTS {
            return None;
        }
        let ntp = self.ntp_fit()?;
        let f = f64::from(self.cfg.nominal_rate);
        let ratio = audio.slope / (1.0 + ntp.slope) / f;
        let ppm = (ratio - 1.0) * 1e6;
        if !ppm.is_finite() {
            return None;
        }
        let rel_a = audio.slope_se / audio.slope.abs();
        let rel_o = ntp.slope_se / (1.0 + ntp.slope).abs();
        let u = 2.0 * 1e6 * ratio.abs() * (rel_a * rel_a + rel_o * rel_o).sqrt();
        let u = if u.is_nan() { f64::INFINITY } else { u };

        let (a0, a1) = (self.audio_t[0], self.audio_t[self.audio_t.len() - 1]);
        let a1 = self.last.map_or(a1, |l| l.mono_s);
        let (n0, n1) = (self.ntp[0].mono_s, self.ntp[self.ntp.len() - 1].mono_s);
        let elapsed_s = a1.max(n1) - a0.min(n0);

        let target_ppm = s_per_day_to_ppm(self.cfg.target_s_per_day);
        let state = if let Some(r) = &self.invalid {
            SessionState::Invalid(r.clone())
        } else if ppm.abs() > MAX_PLAUSIBLE_PPM {
            SessionState::Invalid(format!(
                "fréquence mesurée aberrante : {ppm:+.0} ppm du nominal (limite ±{MAX_PLAUSIBLE_PPM:.0} ppm)"
            ))
        } else if u <= target_ppm && self.ntp.len() >= MIN_BURSTS {
            SessionState::Converged
        } else if elapsed_s > self.cfg.max_duration_s {
            SessionState::Invalid(format!(
                "durée maximale ({:.0} s) dépassée sans atteindre la cible",
                self.cfg.max_duration_s
            ))
        } else {
            SessionState::Running
        };
        // U décroît comme T^(-3/2) : l'exposant 2/3 rend l'avancement ~linéaire en temps.
        let progress = if state == SessionState::Converged {
            1.0
        } else if u.is_finite() && u > 0.0 {
            (target_ppm / u).powf(2.0 / 3.0).min(0.99)
        } else {
            0.0
        };
        Some(Estimate {
            ppm,
            s_per_day: ppm_to_s_per_day(ppm),
            uncertainty_ppm: u,
            uncertainty_s_per_day: ppm_to_s_per_day(u),
            elapsed_s,
            progress,
            ntp_points: self.ntp.len(),
            state,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ntp(mono_s: f64, offset_s: f64) -> NtpSample {
        NtpSample {
            server: "test".into(),
            mono_s,
            offset_s,
            delay_s: 0.01,
        }
    }

    /// Session nourrie d'une carte à `ppm` (horloge monotone parfaite)
    /// pendant `duree` s, salve toutes les 300 s.
    fn session(cfg: NtpCalibConfig, ppm: f64, duree: u64) -> NtpCalibration {
        let f = f64::from(cfg.nominal_rate);
        let mut cal = NtpCalibration::new(cfg);
        for k in 0..=duree {
            let t = k as f64;
            let frames_total = (f * (1.0 + ppm * 1e-6) * t) as u64;
            cal.on_audio(&[AudioStamp {
                frames_total,
                mono_s: t,
            }]);
            if cal.needs_burst(t) {
                cal.on_ntp(ntp(t, 0.0));
            }
        }
        cal
    }

    #[test]
    fn converge_sur_une_heure() {
        // Préparation / Action
        let cal = session(NtpCalibConfig::default(), -25.0, 3600);
        let e = cal.estimate().unwrap();
        // Assertion
        assert!((e.ppm + 25.0).abs() < e.uncertainty_ppm, "{e:?}");
        assert!((e.s_per_day - ppm_to_s_per_day(e.ppm)).abs() < 1e-12);
        assert_eq!(e.state, SessionState::Converged);
        assert_eq!(cal.state(), SessionState::Converged);
        assert_eq!(e.progress, 1.0);
        assert_eq!(e.ntp_points, 13);
        assert!((e.elapsed_s - 3600.0).abs() < 1e-9);
        assert!(e.uncertainty_s_per_day <= 0.3);
        assert!(!cal.needs_burst(3601.0));
        assert!(cal.needs_burst(3900.0));
        assert_eq!(cal.config().burst_size, 8);
    }

    #[test]
    fn fin_prevue_des_la_premiere_salve() {
        let cfg = NtpCalibConfig::default;
        assert_eq!(NtpCalibration::new(cfg()).expected_end(0.0), None);
        // fin réelle : première salve après laquelle la session a convergé
        let fin = (0..=7200)
            .step_by(300)
            .find(|&d| session(cfg(), 5.0, d).state() == SessionState::Converged)
            .unwrap() as f64;
        for duree in [0, 10, 300, 600, 900, 1500] {
            let prevue = session(cfg(), 5.0, duree)
                .expected_end(duree as f64)
                .unwrap();
            assert!((prevue - fin).abs() <= 300.0, "{duree} : {prevue} / {fin}");
        }
        // salves en retard (réseau coupé) : la fin n'est jamais dans le passé
        let cal = session(cfg(), 5.0, 600);
        assert!(cal.expected_end(5000.0) >= Some(5000.0));
        // cible hors d'atteinte : bornée par la durée maximale
        let cfg = NtpCalibConfig {
            target_s_per_day: 1e-6,
            ..cfg()
        };
        assert_eq!(session(cfg, 5.0, 900).expected_end(900.0), Some(7200.0));
    }

    #[test]
    fn en_cours_puis_progression() {
        // 15 min : 4 salves, incertitude encore trop grande
        let cal = session(NtpCalibConfig::default(), 5.0, 900);
        let e = cal.estimate().unwrap();
        assert_eq!(e.state, SessionState::Running);
        assert!(e.progress > 0.1 && e.progress < 1.0, "{e:?}");
        assert!(e.uncertainty_s_per_day > 0.3);
    }

    #[test]
    fn pas_d_estimation_sans_donnees() {
        // Vide, durée nulle
        let mut cal = NtpCalibration::new(NtpCalibConfig::default());
        assert_eq!(cal.estimate(), None);
        assert_eq!(cal.state(), SessionState::Running);
        assert!(cal.needs_burst(0.0));
        cal.on_audio(&[]);
        cal.on_audio(&[AudioStamp {
            frames_total: 0,
            mono_s: 0.0,
        }]);
        cal.on_ntp(ntp(0.0, 0.0));
        assert_eq!(cal.estimate(), None);
        // Une heure d'audio mais deux salves seulement
        let cfg = NtpCalibConfig {
            burst_interval_s: 1800.0,
            ..NtpCalibConfig::default()
        };
        let cal = session(cfg, 0.0, 1800);
        assert_eq!(cal.estimate(), None);
    }

    #[test]
    fn parametres_invalides() {
        for cfg in [
            NtpCalibConfig {
                nominal_rate: 0,
                ..NtpCalibConfig::default()
            },
            NtpCalibConfig {
                target_s_per_day: f64::NAN,
                ..NtpCalibConfig::default()
            },
            NtpCalibConfig {
                target_s_per_day: 0.0,
                ..NtpCalibConfig::default()
            },
            NtpCalibConfig {
                burst_interval_s: f64::INFINITY,
                ..NtpCalibConfig::default()
            },
        ] {
            let cal = NtpCalibration::new(cfg);
            assert!(matches!(cal.state(), SessionState::Invalid(_)));
            assert!(!cal.needs_burst(0.0));
        }
        // Fréquence nulle : aucune estimation calculable, état invalide
        let cal = session(
            NtpCalibConfig {
                nominal_rate: 0,
                ..NtpCalibConfig::default()
            },
            0.0,
            1000,
        );
        assert_eq!(cal.estimate(), None);
        assert!(matches!(cal.state(), SessionState::Invalid(_)));
    }

    #[test]
    fn frequence_aberrante() {
        // Carte réellement à 48 kHz déclarée à 44,1 kHz
        let cfg = NtpCalibConfig::default();
        let cal = session(cfg, 1e6 * (48000.0 / 44100.0 - 1.0), 1000);
        let e = cal.estimate().unwrap();
        assert!(matches!(&e.state, SessionState::Invalid(r) if r.contains("aberrante")));
    }

    #[test]
    fn perte_d_echantillons() {
        let mut cal = session(NtpCalibConfig::default(), 0.0, 1000);
        cal.on_integrity_problem("trou de 120 ms");
        let SessionState::Invalid(r) = cal.state() else {
            panic!("état attendu : invalide");
        };
        assert!(r.contains("120 ms"));
        assert!(!cal.needs_burst(1e9));
        // Premier motif conservé
        cal.on_integrity_problem("autre");
        assert!(matches!(cal.state(), SessionState::Invalid(r) if r.contains("120 ms")));
    }

    #[test]
    fn trames_ou_temps_qui_reculent() {
        let stamp = |frames_total, mono_s| AudioStamp {
            frames_total,
            mono_s,
        };
        let mut a = NtpCalibration::new(NtpCalibConfig::default());
        a.on_audio(&[stamp(1000, 1.0), stamp(900, 2.0)]);
        assert!(matches!(a.state(), SessionState::Invalid(r) if r.contains("trames")));
        let mut b = NtpCalibration::new(NtpCalibConfig::default());
        b.on_audio(&[stamp(1000, 2.0), stamp(1100, 1.0)]);
        assert!(matches!(b.state(), SessionState::Invalid(_)));
        let mut c = NtpCalibration::new(NtpCalibConfig::default());
        c.on_audio(&[stamp(1000, f64::NAN)]);
        assert!(matches!(c.state(), SessionState::Invalid(_)));
        // Rien n'est plus accepté
        c.on_audio(&[stamp(2000, 3.0)]);
        c.on_ntp(ntp(3.0, 0.0));
        assert_eq!(c.estimate(), None);
    }

    #[test]
    fn mesures_ntp_incoherentes() {
        let mut a = NtpCalibration::new(NtpCalibConfig::default());
        a.on_ntp(ntp(f64::INFINITY, 0.0));
        assert!(matches!(a.state(), SessionState::Invalid(_)));
        let mut b = NtpCalibration::new(NtpCalibConfig::default());
        b.on_ntp(ntp(10.0, 0.0));
        b.on_ntp(ntp(5.0, 0.0));
        assert!(matches!(b.state(), SessionState::Invalid(r) if r.contains("chronologiques")));
    }

    #[test]
    fn saut_d_horloge_precoce_et_tardif() {
        // Dès la deuxième salve : comparaison au point précédent
        let mut a = NtpCalibration::new(NtpCalibConfig::default());
        a.on_ntp(ntp(0.0, 0.0));
        a.on_ntp(ntp(300.0, 0.5)); // au-delà de 50 ms + délais + 500 ppm × 300 s (0,21 s)
        assert!(matches!(a.state(), SessionState::Invalid(r) if r.contains("saut")));
        // Dérive lente acceptée
        let mut b = NtpCalibration::new(NtpCalibConfig::default());
        for k in 0..10 {
            let t = 300.0 * k as f64;
            b.on_ntp(ntp(t, -20e-6 * t));
        }
        assert_eq!(b.state(), SessionState::Running);
        // Saut de 1 s une fois la tendance connue
        b.on_ntp(ntp(3000.0, -20e-6 * 3000.0 + 1.0));
        assert!(matches!(b.state(), SessionState::Invalid(r) if r.contains("saut")));
    }

    #[test]
    fn duree_maximale_depassee() {
        // Cible inatteignable en 20 min
        let cfg = NtpCalibConfig {
            target_s_per_day: 0.001,
            max_duration_s: 1200.0,
            ..NtpCalibConfig::default()
        };
        let cal = session(cfg, 0.0, 1300);
        assert!(matches!(cal.state(), SessionState::Invalid(r) if r.contains("durée")));
    }

    #[test]
    fn decimation_bornee() {
        // 3 h à 100 blocs/s : la mémoire reste bornée, la mesure juste
        let mut cal = NtpCalibration::new(NtpCalibConfig {
            max_duration_s: 1e9,
            ..NtpCalibConfig::default()
        });
        let blocs: Vec<AudioStamp> = (0..=1_080_000u64)
            .map(|k| AudioStamp {
                frames_total: k * 441,
                mono_s: k as f64 * 0.01 / (1.0 + 12e-6),
            })
            .collect();
        for (i, chunk) in blocs.chunks(100).enumerate() {
            cal.on_audio(chunk);
            let t = i as f64;
            if cal.needs_burst(t) {
                cal.on_ntp(ntp(t, 0.0));
            }
        }
        assert!(cal.audio_t.len() <= MAX_AUDIO_POINTS);
        assert!(cal.decim_s > AUDIO_DECIMATION_S);
        let e = cal.estimate().unwrap();
        assert!((e.ppm - 12.0).abs() < 0.5, "{e:?}");
    }

    /// Horodatages de blocs de 10 ms à 48 kHz : retard des callbacks
    /// pseudo-aléatoire (quelques gros retards), temps monotone croissant,
    /// `perte` secondes de son perdues au bloc 10 000 (le temps avance sans
    /// que les trames arrivent).
    fn blocs(retard_max: f64, derive: f64, perte: f64) -> Vec<AudioStamp> {
        let mut frames = 0u64;
        let mut v: Vec<AudioStamp> = Vec::new();
        for k in 1..20000u64 {
            frames += 480;
            let decalage = if k >= 10000 { perte } else { 0.0 };
            let retard = 0.002 + retard_max * (((k * 7919) % 97) as f64 / 96.0).powi(8);
            let prec = v.last().map_or(0.0, |p| p.mono_s);
            let mono = (k as f64 * 0.01 * (1.0 + derive) + retard + decalage).max(prec);
            v.push(AudioStamp {
                frames_total: frames,
                mono_s: mono,
            });
        }
        v
    }

    #[test]
    fn perte_audio_non_signalee_detectee() {
        // préparation : 40 ms perdues à 100 s
        let mut c = NtpCalibration::new(NtpCalibConfig {
            nominal_rate: 48000,
            ..NtpCalibConfig::default()
        });
        // action
        c.on_audio(&blocs(0.03, 0.0, 0.04));
        // assertion
        assert!(
            matches!(c.state(), SessionState::Invalid(r) if r.contains("perte")),
            "{:?}",
            c.state()
        );
    }

    #[test]
    fn callbacks_en_retard_sans_perte_acceptes() {
        // préparation : retards jusqu'à 50 ms, carte à +300 ppm, aucune perte
        let mut c = NtpCalibration::new(NtpCalibConfig {
            nominal_rate: 48000,
            ..NtpCalibConfig::default()
        });
        // action
        c.on_audio(&blocs(0.05, 300e-6, 0.0));
        // assertion
        assert_eq!(c.state(), SessionState::Running);
    }
}
