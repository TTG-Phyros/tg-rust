// SPDX-License-Identifier: GPL-2.0-only
//! Vue du test multi-positions (6 positions).

use super::composants::pal;
use super::mesure::{barres_signal, fr};
use super::{textes, unix_maintenant, App};
use crate::logique::historique::{Mode as ModeSession, Session};
use crate::logique::positions::{EtatSequence, Position, Resultats, Sequence};
use eframe::egui::{self, RichText};
use tg_core::clock::mono_now_s;

fn opt(x: Option<f64>, dec: usize) -> String {
    x.map_or_else(|| textes::PAS_DE_MESURE.into(), |v| fr(v, dec))
}

/// Résumé texte des résultats (stocké dans la session, champ `details`).
pub(super) fn resume_positions(r: &Resultats) -> String {
    let mut s = String::new();
    for p in &r.par_position {
        s.push_str(&format!(
            "{} : {} s/j, {} ms, {}°\n",
            p.position.abreviation(),
            opt(p.marche, 1),
            opt(p.beat_error, 1),
            opt(p.amplitude, 0)
        ));
    }
    s.push_str(&format!(
        "Moyenne {} s/j ; écart max {} s/j ; H−V {} s/j ; chute d'amplitude H→V {}°",
        opt(r.marche_moyenne, 1),
        opt(r.ecart_max, 1),
        opt(r.ecart_horizontal_vertical, 1),
        opt(r.chute_amplitude, 0)
    ));
    s
}

impl App {
    /// Fait avancer la séquence en cours avec le temps et les nouvelles
    /// mesures.
    pub(super) fn suivre_positions(&mut self) {
        let maintenant = mono_now_s();
        let dt = maintenant - self.pos_instant;
        self.pos_instant = maintenant;
        let Some(seq) = self.sequence.as_mut() else {
            return;
        };
        let nouvelle = self.etat.horodatage != self.pos_horodatage
            && !self.etat.perime
            && self.etat.signal >= 3;
        self.pos_horodatage = self.etat.horodatage;
        let m = if nouvelle {
            self.etat.mesure.as_ref()
        } else {
            None
        };
        seq.avancer(dt.clamp(0.0, 1.0), m);
    }

    fn resultats_positions(&mut self, ui: &mut egui::Ui, r: &Resultats) {
        egui::Grid::new("res_pos").striped(true).show(ui, |ui| {
            for t in [
                "Position",
                "Marche (s/j)",
                "Beat error (ms)",
                "Amplitude (°)",
                "Mesures",
            ] {
                ui.label(RichText::new(t).strong());
            }
            ui.end_row();
            for p in &r.par_position {
                ui.label(format!(
                    "{} ({})",
                    p.position.libelle(),
                    p.position.abreviation()
                ));
                ui.label(opt(p.marche, 1));
                ui.label(opt(p.beat_error, 1));
                ui.label(opt(p.amplitude, 0));
                ui.label(p.nb_mesures.to_string());
                ui.end_row();
            }
        });
        ui.label(format!("Marche moyenne : {} s/j", opt(r.marche_moyenne, 1)));
        ui.label(format!(
            "Écart maximal entre positions : {} s/j",
            opt(r.ecart_max, 1)
        ));
        ui.label(format!(
            "Écart à plat / sur la tranche : {} s/j",
            opt(r.ecart_horizontal_vertical, 1)
        ));
        ui.label(format!(
            "Chute d'amplitude à plat → sur la tranche : {}°",
            opt(r.chute_amplitude, 0)
        ));
    }

    pub(super) fn vue_positions(&mut self, ui: &mut egui::Ui) {
        ui.heading(textes::VUE_POSITIONS);
        ui.label("La montre est mesurée dans six positions. À chaque étape, posez-la comme indiqué et ne la touchez plus : une période de stabilisation précède la mesure.");
        let Some(seq) = self.sequence.clone() else {
            if ui.button("▶ Commencer le test").clicked() {
                let ordre: Vec<Position> = Position::TOUTES.to_vec();
                self.positions_montre = None;
                self.sequence = Some(Sequence::nouvelle(
                    ordre,
                    self.params.stabilisation_s,
                    self.params.mesure_position_s,
                ));
            }
            return;
        };
        ui.horizontal(|ui| barres_signal(ui, self.etat.signal));
        match seq.etat() {
            EtatSequence::Stabilisation {
                position,
                restant_s,
            } => {
                ui.label(
                    RichText::new(format!("Posez la montre : {}", position.libelle()))
                        .size(22.0)
                        .strong(),
                );
                ui.label(position.description_pose());
                ui.label(format!(
                    "Stabilisation : encore {} s",
                    fr(restant_s.max(0.0), 0)
                ));
            }
            EtatSequence::Mesure {
                position,
                restant_s,
            } => {
                ui.label(
                    RichText::new(format!("Mesure : {}", position.libelle()))
                        .size(22.0)
                        .strong(),
                );
                ui.label(format!(
                    "Encore {} s — {} mesures gardées",
                    fr(restant_s.max(0.0), 0),
                    seq.mesures(position).len()
                ));
                if self.etat.signal < 3 {
                    ui.colored_label(pal(ui).orange, "Signal trop faible : les mesures ne sont pas gardées. Vérifiez le contact du micro.");
                }
            }
            EtatSequence::Terminee => {
                ui.label(RichText::new("Test terminé").size(22.0).strong());
            }
            EtatSequence::Annulee => {
                ui.label("Test annulé.");
            }
        }
        let r = seq.resultats();
        self.resultats_positions(ui, &r);
        ui.horizontal_wrapped(|ui| {
            ui.label("Refaire :");
            for p in Position::TOUTES {
                if ui
                    .small_button(p.abreviation())
                    .on_hover_text(p.libelle())
                    .clicked()
                {
                    if let Some(s) = self.sequence.as_mut() {
                        s.refaire(p);
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Annuler le test").clicked() {
                if let Some(s) = self.sequence.as_mut() {
                    s.annuler();
                }
            }
            if ui.button("Nouveau test").clicked() {
                self.sequence = None;
            }
        });
        if seq.etat() == EtatSequence::Terminee {
            self.enregistrer_positions(ui, &r);
        }
    }

    fn enregistrer_positions(&mut self, ui: &mut egui::Ui, r: &Resultats) {
        let Some(montres) = self.montres() else {
            return;
        };
        if montres.is_empty() {
            ui.label("Créez une fiche de montre (onglet « Mes montres ») pour garder ce résultat.");
            return;
        }
        ui.horizontal(|ui| {
            let nom = self
                .montre_choisie
                .and_then(|id| montres.iter().find(|w| w.id == id))
                .map_or("choisir une montre…".to_string(), |w| w.nom.clone());
            egui::ComboBox::from_id_salt("montre_pos")
                .selected_text(nom)
                .show_ui(ui, |ui| {
                    for w in &montres {
                        ui.selectable_value(&mut self.montre_choisie, Some(w.id), &w.nom);
                    }
                });
            let be: Vec<f64> = r.par_position.iter().filter_map(|p| p.beat_error).collect();
            let amp: Vec<f64> = r.par_position.iter().filter_map(|p| p.amplitude).collect();
            let moy = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
            let ok = self.montre_choisie.is_some() && r.marche_moyenne.is_some();
            if ui
                .add_enabled(ok, egui::Button::new("Enregistrer dans la fiche"))
                .clicked()
            {
                let s = Session {
                    id: 0,
                    montre_id: self.montre_choisie.unwrap_or_default(),
                    date: unix_maintenant(),
                    mode: ModeSession::Multipositions,
                    position: None,
                    bph: self.etat.mesure.as_ref().map_or(0, |m| m.bph),
                    angle_levee: self.params.angle_levee,
                    marche: r.marche_moyenne.unwrap_or(f64::NAN),
                    beat_error: moy(&be).unwrap_or(f64::NAN),
                    amplitude: moy(&amp),
                    cal_ppm: self.reglages().cal_ppm,
                    notes: String::new(),
                    details: Some(resume_positions(r)),
                };
                self.positions_montre = self.montre_choisie;
                self.ajouter_session(&s, "Résultat multi-positions enregistré.");
            }
        });
    }
}
