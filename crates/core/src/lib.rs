// SPDX-License-Identifier: GPL-2.0-only
//! # tg-core
//!
//! Cœur de traitement du signal du timegrapher, porté de
//! [tg](https://github.com/vacaboja/tg) (`legacy/src/algo.c` et
//! `legacy/src/computer.c`). Ce crate ne dépend ni de l'audio ni de
//! l'interface : il prend des échantillons et rend des mesures.
//!
//! Vocabulaire :
//! - **période** : durée de deux battements (tic + tac), en échantillons ;
//! - **marche** : avance ou retard en secondes par jour (s/j) ;
//! - **beat error** : dissymétrie entre tic et tac, en millisecondes (ms) ;
//! - **amplitude** : angle maximal du balancier, en degrés (°) ;
//! - **BPH** : battements par heure.
//!
//! ```
//! use tg_core::analyzer::Analyzer;
//! use tg_core::results::Settings;
//! use tg_core::synth::{generate, SynthParams};
//!
//! let params = SynthParams { duration_s: 20.0, ..SynthParams::default() };
//! let signal = generate(&params).unwrap();
//! let mut analyzer = Analyzer::new(params.sample_rate, false).unwrap();
//! let analysis = analyzer.analyze(&signal, signal.len() as u64, &Settings::default());
//! let mesure = analysis.measurement(&Settings::default()).unwrap();
//! assert!((mesure.rate_s_per_day - params.rate_s_per_day).abs() < 1.0);
//! ```

pub mod analyzer;
pub mod bph;
pub mod clock;
pub mod dsp;
pub mod filter;
pub mod quartz;
pub mod results;
pub mod stats;
pub mod stream;
pub mod synth;
pub mod wav;
