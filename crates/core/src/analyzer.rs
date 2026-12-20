// SPDX-License-Identifier: GPL-2.0-only
//! Analyse multi-fenêtres et bande papier.
//!
//! Port de `analyze_pa_data()` (`legacy/src/audio.c`) et de
//! `compute_update()` / `compute_events()` (`legacy/src/computer.c`) :
//! quatre fenêtres de 2, 4, 8 et 16 s (1, 2, 4, 8 s en mode light) sont
//! analysées de la plus courte à la plus longue ; on garde la plus longue
//! dont l'écart-type de période est ≤ période/10 000.
//!
//! ```
//! use tg_core::analyzer::Analyzer;
//! use tg_core::results::Settings;
//! use tg_core::synth::{generate, SynthParams};
//!
//! let p = SynthParams { duration_s: 5.0, ..SynthParams::default() };
//! let sig = generate(&p).unwrap();
//! let mut a = Analyzer::new(p.sample_rate, false).unwrap();
//! let r = a.analyze(&sig, sig.len() as u64, &Settings::default());
//! assert!(r.signal >= 2); // fenêtres de 2 et 4 s réussies
//! ```

use crate::dsp::{DspError, StepInput, StepProcessor, StepResult};
use crate::results::{compute, Measurement, Settings};
use std::collections::VecDeque;

/// Nombre de fenêtres d'analyse (`NSTEPS`).
pub const NSTEPS: usize = 4;
/// Capacité de l'historique des battements (`EVENTS_COUNT`).
pub const EVENTS_COUNT: usize = 10_000;

/// Résultat d'un cycle d'analyse.
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    /// Niveau de signal comme tg : nombre de fenêtres réussies (0 à 4),
    /// diminué de 1 si la plus longue est retenue sans amplitude, et
    /// **négatif** si aucune fenêtre n'est assez précise (résultat périmé).
    pub signal: i32,
    /// Vrai si `result` provient d'un cycle précédent (affiché en jaune).
    pub is_old: bool,
    /// Dernier résultat retenu (éventuellement périmé).
    pub result: Option<StepResult>,
    /// Index (0 à 3) de la fenêtre retenue à ce cycle.
    pub step_used: Option<usize>,
}

impl Analysis {
    /// Mesure affichable, ou `None` s'il n'y a encore aucun résultat.
    pub fn measurement(&self, settings: &Settings) -> Option<Measurement> {
        self.result.as_ref().map(|r| compute(r, settings))
    }
}

/// Analyseur continu : fenêtres, continuité tic/tac et anneau d'événements.
#[derive(Debug)]
pub struct Analyzer {
    sample_rate: u32,
    light: bool,
    steps: Vec<StepProcessor>,
    last_tic: u64,
    events_from: u64,
    events: VecDeque<u64>,
    last: Option<StepResult>,
}

impl Analyzer {
    /// Crée un analyseur pour des échantillons à `sample_rate` Hz (la
    /// fréquence **après** décimation en mode light).
    ///
    /// # Erreurs
    /// [`DspError`] si la fréquence est hors limites.
    pub fn new(sample_rate: u32, light: bool) -> Result<Self, DspError> {
        let first_step = if light { 0 } else { 1 };
        let steps = (0..NSTEPS)
            .map(|i| {
                StepProcessor::new(sample_rate, sample_rate as usize * (1 << (i + first_step)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Analyzer {
            sample_rate,
            light,
            steps,
            last_tic: 0,
            events_from: 0,
            events: VecDeque::with_capacity(EVENTS_COUNT),
            last: None,
        })
    }

    /// Fréquence d'échantillonnage des fenêtres, en Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Vrai en mode light.
    pub fn is_light(&self) -> bool {
        self.light
    }

    /// Taille de la plus longue fenêtre, en échantillons : l'historique doit
    /// en garder au moins autant.
    pub fn max_window(&self) -> usize {
        self.steps.last().map_or(0, |s| s.sample_count())
    }

    /// Analyse les échantillons les plus récents.
    ///
    /// `recent` contient les derniers échantillons (au moins
    /// [`Analyzer::max_window`] pour exploiter toutes les fenêtres) et
    /// `timestamp` le nombre total d'échantillons reçus.
    pub fn analyze(&mut self, recent: &[f32], timestamp: u64, settings: &Settings) -> Analysis {
        let mut ready = 0;
        for step in self.steps.iter_mut() {
            step.load(recent);
            let ok = step.process(&StepInput {
                timestamp,
                last_tic: self.last_tic,
                events_from: self.events_from,
                bph: settings.bph.filter(|&b| b > 0),
                lift_angle_deg: settings.lift_angle_deg,
                light: self.light,
            });
            if !ok {
                break;
            }
            ready += 1;
        }
        if ready > 0 {
            self.last_tic = self.steps[ready - 1].last_tic();
        }
        // compute_update() : la plus longue fenêtre assez précise
        let chosen = (0..ready).rev().find_map(|i| {
            self.steps[i]
                .result()
                .filter(|r| r.sigma <= r.period / 10000.0)
                .map(|r| (i, r))
        });
        let signal = ready as i32;
        let (signal, is_old, step_used) = match chosen {
            Some((i, r)) => {
                let s = if i == NSTEPS - 1 && r.amp < 0.0 {
                    signal - 1
                } else {
                    signal
                };
                self.add_events(&r);
                self.events_from = r.timestamp.saturating_sub(r.period.ceil() as u64);
                self.last = Some(r);
                (s, false, Some(i))
            }
            None => {
                self.events_from = timestamp;
                (-signal, true, None)
            }
        };
        Analysis {
            signal,
            is_old: is_old && self.last.is_some(),
            result: self.last.clone(),
            step_used,
        }
    }

    /// `compute_events()` : ajoute les battements nouveaux (au-delà du
    /// dernier + période/4).
    fn add_events(&mut self, r: &StepResult) {
        let gap = (r.period / 4.0).floor() as u64;
        // comme tg, la référence est le dernier événement avant ce lot
        let last = self.events.back().copied().unwrap_or(0);
        for &e in &r.events {
            if e > last + gap {
                if self.events.len() == EVENTS_COUNT {
                    self.events.pop_front();
                }
                self.events.push_back(e);
            }
        }
    }

    /// Instants des battements (échantillons), du plus ancien au plus
    /// récent, pour la bande papier.
    pub fn events(&self) -> &VecDeque<u64> {
        &self.events
    }

    /// Efface la bande papier (bouton « Effacer » de tg).
    pub fn clear_events(&mut self) {
        self.events.clear();
    }

    /// Oublie tout l'état (nouvelle session de mesure).
    pub fn reset(&mut self) {
        self.events.clear();
        self.last = None;
        self.last_tic = 0;
        self.events_from = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{generate, SynthParams};

    #[test]
    fn tailles_des_fenetres() {
        let a = Analyzer::new(8000, false).unwrap();
        assert_eq!(a.max_window(), 16 * 8000);
        assert!(!a.is_light());
        assert_eq!(a.sample_rate(), 8000);
        let l = Analyzer::new(8000, true).unwrap();
        assert_eq!(l.max_window(), 8 * 8000);
        assert!(l.is_light());
        assert!(Analyzer::new(10, false).is_err());
    }

    #[test]
    fn silence_signal_nul() {
        let mut a = Analyzer::new(8000, false).unwrap();
        let r = a.analyze(&[0.0; 8000], 8000, &Settings::default());
        assert_eq!(r.signal, 0);
        assert!(r.result.is_none());
        assert!(!r.is_old);
        assert!(r.measurement(&Settings::default()).is_none());
    }

    #[test]
    fn suivi_continu_et_bande_papier() {
        // Préparation : 20 s de signal, analysé toutes les 0,5 s
        let p = SynthParams {
            duration_s: 20.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        let mut a = Analyzer::new(p.sample_rate, false).unwrap();
        let s = Settings::default();
        let pas = p.sample_rate as usize / 2;
        let mut derniere = None;
        // Action
        let mut fin = 4 * p.sample_rate as usize;
        while fin <= sig.len() {
            let debut = fin.saturating_sub(a.max_window());
            derniere = Some(a.analyze(&sig[debut..fin], fin as u64, &s));
            fin += pas;
        }
        // Assertion
        let r = derniere.unwrap();
        assert_eq!(r.signal, 4);
        assert_eq!(r.step_used, Some(3));
        let m = r.measurement(&s).unwrap();
        assert!(m.rate_s_per_day.abs() < 1.0, "{}", m.rate_s_per_day);
        // environ 6 battements par seconde sur ~16 s d'analyse continue
        let n = a.events().len();
        assert!(n > 80, "{n} événements");
        let ev: Vec<u64> = a.events().iter().copied().collect();
        assert!(ev.windows(2).all(|w| w[1] > w[0]));
        a.clear_events();
        assert!(a.events().is_empty());
        a.reset();
        assert!(a.analyze(&[0.0; 10], 10, &s).result.is_none());
    }

    #[test]
    fn resultat_perime_apres_coupure() {
        let p = SynthParams {
            duration_s: 5.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        let mut a = Analyzer::new(p.sample_rate, false).unwrap();
        let s = Settings::default();
        assert!(a.analyze(&sig, sig.len() as u64, &s).result.is_some());
        let silence = vec![0.0f32; a.max_window()];
        let r = a.analyze(&silence, (sig.len() + silence.len()) as u64, &s);
        assert!(r.is_old);
        assert!(r.signal <= 0);
        assert!(r.result.is_some(), "l'ancien résultat reste affiché");
    }
}
