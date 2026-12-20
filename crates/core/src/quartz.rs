// SPDX-License-Identifier: GPL-2.0-only
//! Calibration de la carte son par une montre à quartz (méthode de tg).
//!
//! Port de `test_cal()`, `process_cal()`, `prepare_waveform_cal()`,
//! `add_sample_cal()` et `compute_cal()` (`legacy/src/algo.c`) et de
//! `analyze_pa_data_cal()` (`legacy/src/audio.c`). Une montre à quartz bat
//! exactement une fois par seconde ; on mesure la phase de ses tics dans la
//! seconde « vue » par la carte son, une fois par cycle, et la pente de cette
//! phase en fonction du temps est l'erreur de la carte.
//!
//! ```
//! use tg_core::quartz::{QuartzCalibrator, QuartzState};
//! let cal = QuartzCalibrator::new(44100, false).unwrap();
//! assert_eq!(cal.state(), QuartzState::Acquiring);
//! ```

use crate::analyzer::NSTEPS;
use crate::dsp::{DspError, StepProcessor};
use crate::results::s_per_day_to_ppm;
use crate::stats::vmax;

/// Nombre de points de phase avant le calcul (`CAL_DATA_SIZE`, ≈ 15 min).
pub const CAL_DATA_SIZE: usize = 900;
/// Incertitude maximale acceptée, en s/j (critère de tg).
pub const MAX_UNCERTAINTY_S_PER_DAY: f64 = 0.1;

/// État de la calibration (`cal_state` de tg : 0, 1, −1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuartzState {
    /// Acquisition en cours.
    Acquiring,
    /// Terminée avec une incertitude suffisante.
    Done,
    /// Terminée, mais trop imprécise.
    Failed,
}

/// État affichable après un cycle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuartzStatus {
    /// Niveau de signal (0 à 4) : 4 = verrouillé sur la montre.
    pub signal: i32,
    /// Avancement de l'acquisition, en pourcents (0 à 100).
    pub percent: u32,
    /// État.
    pub state: QuartzState,
    /// Erreur mesurée de la carte, en s/j (si terminée).
    pub result_s_per_day: Option<f64>,
    /// Incertitude (erreur-type de la pente), en s/j (si terminée).
    pub uncertainty_s_per_day: Option<f64>,
}

impl QuartzStatus {
    /// Erreur mesurée en ppm (si terminée avec succès).
    pub fn result_ppm(&self) -> Option<f64> {
        match self.state {
            QuartzState::Done => self.result_s_per_day.map(s_per_day_to_ppm),
            _ => None,
        }
    }
}

/// Calibrateur à montre à quartz (`struct calibration_data` + fenêtres).
#[derive(Debug)]
pub struct QuartzCalibrator {
    steps: Vec<StepProcessor>,
    sample_rate: usize,
    size: usize,
    times: Vec<f64>,
    phases: Vec<f64>,
    events: Vec<u64>,
    start_time: u64,
    state: QuartzState,
    calibration: f64,
    delta: f64,
    last_signal: i32,
}

impl QuartzCalibrator {
    /// Calibrateur standard (900 points, comme tg).
    ///
    /// # Erreurs
    /// [`DspError`] si la fréquence est hors limites.
    pub fn new(sample_rate: u32, light: bool) -> Result<Self, DspError> {
        Self::with_size(sample_rate, light, CAL_DATA_SIZE)
    }

    /// Calibrateur avec `size` points (au moins 3) ; utile pour les tests.
    ///
    /// # Erreurs
    /// [`DspError`] si la fréquence est hors limites.
    pub fn with_size(sample_rate: u32, light: bool, size: usize) -> Result<Self, DspError> {
        let first_step = if light { 0 } else { 1 };
        let steps = (0..NSTEPS)
            .map(|i| {
                StepProcessor::new(sample_rate, sample_rate as usize * (1 << (i + first_step)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let size = size.max(3);
        Ok(QuartzCalibrator {
            steps,
            sample_rate: sample_rate as usize,
            size,
            times: Vec::with_capacity(size),
            phases: Vec::with_capacity(size),
            events: Vec::with_capacity(size),
            start_time: 0,
            state: QuartzState::Acquiring,
            calibration: 0.0,
            delta: 0.0,
            last_signal: 0,
        })
    }

    /// Recommence l'acquisition.
    pub fn reset(&mut self) {
        self.times.clear();
        self.phases.clear();
        self.events.clear();
        self.state = QuartzState::Acquiring;
        self.calibration = 0.0;
        self.delta = 0.0;
    }

    /// État courant.
    pub fn state(&self) -> QuartzState {
        self.state
    }

    /// Instants (échantillons) des tics retenus, pour la bande papier.
    pub fn events(&self) -> &[u64] {
        &self.events
    }

    /// Taille de la plus longue fenêtre, en échantillons.
    pub fn max_window(&self) -> usize {
        self.steps.last().map_or(0, |s| s.sample_count())
    }

    /// Un cycle d'analyse (tg en fait un par seconde).
    /// cf. `analyze_pa_data_cal()`.
    pub fn analyze(&mut self, recent: &[f32], timestamp: u64) -> QuartzStatus {
        self.last_signal = self.cycle(recent, timestamp);
        self.status()
    }

    fn cycle(&mut self, recent: &[f32], timestamp: u64) -> i32 {
        let sr = self.sample_rate;
        let j = self
            .steps
            .iter()
            .position(|s| s.sample_count() >= 2 * sr)
            .unwrap_or(NSTEPS - 1);
        let mut i = 0;
        while i + j < NSTEPS - 1 {
            let step = &mut self.steps[i + j];
            step.load(recent);
            step.timestamp = timestamp;
            step.prepare_data(false);
            if !step.compute_period(Some(7200)) {
                return if i > 0 { (i + j) as i32 } else { 0 };
            }
            i += 1;
        }
        if !self.process_cal(recent, timestamp) {
            return NSTEPS as i32 - 1;
        }
        NSTEPS as i32
    }

    /// `process_cal()` sur la plus longue fenêtre.
    fn process_cal(&mut self, recent: &[f32], timestamp: u64) -> bool {
        let sr = self.sample_rate;
        let Some(step) = self.steps.last_mut() else {
            return false;
        };
        step.load(recent);
        step.timestamp = timestamp;
        step.prepare_data(false);
        if !step.compute_period(Some(7200)) {
            return false;
        }
        step.compute_phase(sr as f64);
        step.compute_waveform(sr, sr as f64);
        // add_sample_cal()
        let wmi = step.waveform_max_i;
        if wmi < sr * 4 / 10 || wmi > sr * 6 / 10 {
            return false;
        }
        let wf = &step.waveform;
        let maxa = vmax(wf, 0, sr / 4).map_or(0.0, |m| m.0) as f64;
        let maxb = vmax(wf, sr * 3 / 4, sr).map_or(0.0, |m| m.0) as f64;
        let max = maxa.max(maxb);
        let thd = max + (step.waveform_max - max) * 0.05;
        let mut phase = -1.0;
        for (i, &v) in wf.iter().enumerate().take(wmi + 1).skip(sr / 4) {
            if v as f64 > thd {
                if i > sr * 4 / 10 {
                    phase = ((step.timestamp as f64 + step.phase + i as f64) / sr as f64) % 1.0;
                }
                break;
            }
        }
        if phase < 0.0 {
            return false;
        }
        let wp = self.times.len();
        if wp < self.size {
            if wp == 0 {
                self.start_time = timestamp;
            }
            let time = timestamp.saturating_sub(self.start_time) as f64 / sr as f64;
            if wp == 0 || time > self.times[wp - 1] + 0.9 {
                self.times.push(time);
                self.phases.push(phase);
                self.events
                    .push(timestamp - timestamp % sr as u64 + (phase * sr as f64).floor() as u64);
            }
        }
        if self.times.len() == self.size && self.state == QuartzState::Acquiring {
            self.compute_cal();
        }
        true
    }

    /// Régression de la phase en fonction du temps (`compute_cal()`).
    fn compute_cal(&mut self) {
        let n = self.size as f64;
        let tau = 2.0 * std::f64::consts::PI;
        let (x, y) = self.phases.iter().fold((0.0, 0.0), |(x, y), p| {
            (x + (p * tau).cos(), y + (p * tau).sin())
        });
        let c = (y.atan2(x) - std::f64::consts::PI) / tau;
        for p in self.phases.iter_mut() {
            *p = (*p - c) % 1.0;
        }
        let x_av = self.times.iter().sum::<f64>() / n;
        let y_av = self.phases.iter().sum::<f64>() / n;
        let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
        for (t, p) in self.times.iter().zip(&self.phases) {
            let (dx, dy) = (t - x_av, p - y_av);
            xx += dx * dx;
            xy += dx * dy;
            yy += dy * dy;
        }
        self.calibration = xy * 86400.0 / xx;
        self.delta = ((xx * yy - xy * xy) / (n - 2.0)).max(0.0).sqrt() / xx;
        self.state = if self.delta * 86400.0 < MAX_UNCERTAINTY_S_PER_DAY {
            QuartzState::Done
        } else {
            QuartzState::Failed
        };
    }

    /// État courant (sans nouvelle analyse).
    pub fn status(&self) -> QuartzStatus {
        let finished = self.state != QuartzState::Acquiring;
        QuartzStatus {
            signal: self.last_signal,
            percent: (100 * self.times.len() / self.size) as u32,
            state: self.state,
            result_s_per_day: finished.then_some(self.calibration),
            uncertainty_s_per_day: finished.then_some(self.delta * 86400.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::generate_quartz;

    /// Rejoue `sig` par pas d'une seconde, comme tg en calibration.
    fn rejouer(cal: &mut QuartzCalibrator, sig: &[f32], sr: usize) -> QuartzStatus {
        let mut st = cal.status();
        let mut fin = 2 * sr;
        while fin <= sig.len() {
            let debut = fin.saturating_sub(cal.max_window());
            st = cal.analyze(&sig[debut..fin], fin as u64);
            fin += sr;
        }
        st
    }

    #[test]
    fn retrouve_une_carte_decalee() {
        // Préparation : carte à +37 ppm (3,2 s/j), 60 points
        let sr = 16000;
        let sig = generate_quartz(sr, 80.0, 37.0, 0.01, 3).unwrap();
        let mut cal = QuartzCalibrator::with_size(sr, false, 60).unwrap();
        // Action
        let st = rejouer(&mut cal, &sig, sr as usize);
        // Assertion
        assert_eq!(st.state, QuartzState::Done, "{st:?}");
        assert_eq!(st.percent, 100);
        let ppm = st.result_ppm().unwrap();
        assert!((ppm - 37.0).abs() < 3.0, "{ppm} ppm");
        assert!(st.uncertainty_s_per_day.unwrap() < 0.1);
        assert_eq!(cal.events().len(), 60);
        cal.reset();
        assert_eq!(cal.state(), QuartzState::Acquiring);
        assert_eq!(cal.status().percent, 0);
    }

    #[test]
    fn silence_ne_progresse_pas() {
        let sr = 16000;
        let mut cal = QuartzCalibrator::with_size(sr, false, 10).unwrap();
        let st = cal.analyze(&vec![0.0; 32 * sr as usize], 32 * sr as u64);
        assert_eq!(st.signal, 0);
        assert_eq!(st.percent, 0);
        assert_eq!(st.result_ppm(), None);
        assert!(QuartzCalibrator::new(5, false).is_err());
    }

    #[test]
    fn mode_light() {
        let sr = 16000;
        let sig = generate_quartz(sr, 20.0, 0.0, 0.0, 1).unwrap();
        let mut cal = QuartzCalibrator::with_size(sr, true, 5).unwrap();
        assert_eq!(cal.max_window(), 8 * sr as usize);
        let st = rejouer(&mut cal, &sig, sr as usize);
        assert!(st.percent > 0, "{st:?}");
    }
}
