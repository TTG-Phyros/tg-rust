// SPDX-License-Identifier: GPL-2.0-only
//! # tg-app
//!
//! Application graphique du timegrapher pour débutants. La logique testable
//! (paramètres, bande papier, assistant, diagnostic, calibres,
//! multi-positions, historique, exports) est séparée de l'interface egui.
//!
//! ```
//! use tg_app::bande::Bande;
//! let b = Bande::mesure(44100.0, 21600, 0.0);
//! assert!((b.largeur_ms() - 16.666).abs() < 0.01);
//! ```

pub mod assistant;
pub mod bande;
pub mod logique;
pub mod moteur;
pub mod ntp;
pub mod parametres;
pub mod ui;
