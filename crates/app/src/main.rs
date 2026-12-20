// SPDX-License-Identifier: GPL-2.0-only
//! Point d'entrée de l'application graphique.
//!
//! Usage : `tg-rust [FICHIER.wav] [--vue mesure|positions|montres|calibration|parametres]`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    tg_app::ui::lancer(tg_app::ui::Demarrage::depuis_arguments(
        std::env::args().skip(1),
    ))
}
