// SPDX-License-Identifier: GPL-2.0-only
//! Vue « Mes montres » : fiches, historique, graphe, exports CSV et PDF.

use super::mesure::fr;
use super::{textes, unix_maintenant, App};
use crate::logique::export::{date_texte, ecrire_csv, ecrire_rapport_pdf};
use crate::logique::historique::{Mode as ModeSession, Montre};
use eframe::egui::{self, RichText};
use egui_plot::{Line, Plot, PlotPoints, Points};

impl App {
    fn dossier_exports(&self) -> std::path::PathBuf {
        dirs::document_dir()
            .unwrap_or_else(|| self.chemins.enregistrements.clone())
            .join("tg-rust")
    }

    pub(super) fn vue_montres(&mut self, ui: &mut egui::Ui) {
        let Some(h) = self.historique.as_ref() else {
            ui.label("Historique indisponible (base de données illisible).");
            return;
        };
        let montres = h.lister_montres().unwrap_or_default();
        ui.heading(textes::VUE_MONTRES);
        ui.horizontal(|ui| {
            ui.label("Nouvelle montre :");
            ui.add(
                egui::TextEdit::singleline(&mut self.nouvelle_montre.0)
                    .hint_text("nom")
                    .desired_width(180.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.nouvelle_montre.1)
                    .hint_text("calibre (facultatif)")
                    .desired_width(160.0),
            );
            if ui
                .add_enabled(
                    !self.nouvelle_montre.0.trim().is_empty(),
                    egui::Button::new("Ajouter"),
                )
                .clicked()
            {
                let calibre = self.nouvelle_montre.1.trim();
                let m = Montre {
                    id: 0,
                    nom: self.nouvelle_montre.0.trim().to_string(),
                    calibre: (!calibre.is_empty()).then(|| calibre.to_string()),
                    notes: String::new(),
                    creee_le: unix_maintenant(),
                };
                match h.ajouter_montre(&m) {
                    Ok(id) => {
                        self.montre_choisie = Some(id);
                        self.nouvelle_montre = (String::new(), String::new());
                    }
                    Err(e) => self.message = Some((e.to_string(), true)),
                }
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for w in &montres {
                ui.selectable_value(&mut self.montre_choisie, Some(w.id), &w.nom);
            }
        });
        let Some(montre) = self
            .montre_choisie
            .and_then(|id| montres.iter().find(|w| w.id == id))
            .cloned()
        else {
            if montres.is_empty() {
                ui.label("Aucune montre : ajoutez-en une pour garder l'historique de ses mesures.");
            }
            return;
        };
        let sessions = h.sessions(montre.id).unwrap_or_default();
        ui.label(RichText::new(&montre.nom).size(20.0).strong());
        ui.label(format!(
            "Calibre : {} — fiche créée le {}",
            montre.calibre.as_deref().unwrap_or("inconnu"),
            date_texte(montre.creee_le)
        ));

        let serie = h.serie_marche(montre.id).unwrap_or_default();
        if serie.len() >= 2 {
            let t0 = serie[0].0;
            let pts: Vec<[f64; 2]> = serie
                .iter()
                .map(|(d, m)| [(d - t0) as f64 / 86400.0, *m])
                .collect();
            Plot::new("evolution")
                .height(180.0)
                .x_axis_label("jours depuis la première mesure")
                .y_axis_label("marche (s/j)")
                .show(ui, |pu| {
                    pu.line(Line::new(PlotPoints::from(pts.clone())));
                    pu.points(Points::new(PlotPoints::from(pts)).radius(3.0_f32));
                });
        }

        let mut a_supprimer = None;
        egui::Grid::new("sessions").striped(true).show(ui, |ui| {
            for t in [
                "Date",
                "Mode",
                "Position",
                "Marche",
                "Beat error",
                "Amplitude",
                "bph",
                "",
            ] {
                ui.label(RichText::new(t).strong());
            }
            ui.end_row();
            for s in sessions.iter().rev() {
                ui.label(date_texte(s.date));
                ui.label(match s.mode {
                    ModeSession::Simple => "simple",
                    ModeSession::Multipositions => "6 positions",
                })
                .on_hover_text(s.details.clone().unwrap_or_default());
                ui.label(s.position.clone().unwrap_or_default());
                ui.label(format!("{} s/j", fr(s.marche, 1)));
                ui.label(format!("{} ms", fr(s.beat_error, 1)));
                ui.label(
                    s.amplitude
                        .map_or_else(|| textes::PAS_DE_MESURE.into(), |a| format!("{a:.0}°")),
                );
                ui.label(s.bph.to_string());
                if ui
                    .small_button("🗑")
                    .on_hover_text("Supprimer cette mesure")
                    .clicked()
                {
                    a_supprimer = Some(s.id);
                }
                ui.end_row();
            }
        });
        if let Some(id) = a_supprimer {
            if let Err(e) = h.supprimer_session(id) {
                self.message = Some((e.to_string(), true));
            }
        }
        ui.horizontal(|ui| {
            let dossier = self.dossier_exports();
            let base = montre
                .nom
                .chars()
                .map(|c| if c.is_alphanumeric() { c } else { '_' })
                .collect::<String>();
            if ui.button("Exporter en CSV (tableur)").clicked() {
                let chemin = dossier.join(format!("{base}.csv"));
                let r = std::fs::create_dir_all(&dossier)
                    .and_then(|_| ecrire_csv(&chemin, &montre, &sessions));
                self.message = Some(match r {
                    Ok(()) => (format!("Exporté : {}", chemin.display()), false),
                    Err(e) => (e.to_string(), true),
                });
            }
            if ui.button("Rapport PDF").clicked() {
                let chemin = dossier.join(format!("{base}.pdf"));
                // le détail par position n'est joint qu'à la fiche de la montre testée
                let pos = self
                    .sequence
                    .as_ref()
                    .filter(|_| self.positions_montre == Some(montre.id))
                    .map(|s| s.resultats());
                let r = std::fs::create_dir_all(&dossier).and_then(|_| {
                    ecrire_rapport_pdf(&chemin, &montre, &sessions, pos.as_ref(), unix_maintenant())
                });
                self.message = Some(match r {
                    Ok(()) => (format!("Rapport créé : {}", chemin.display()), false),
                    Err(e) => (e.to_string(), true),
                });
            }
            ui.separator();
            ui.checkbox(&mut self.confirmer_suppression, "confirmer");
            if ui
                .add_enabled(
                    self.confirmer_suppression,
                    egui::Button::new("Supprimer la montre et son historique"),
                )
                .clicked()
            {
                if let Some(h) = self.historique.as_ref() {
                    if let Err(e) = h.supprimer_montre(montre.id) {
                        self.message = Some((e.to_string(), true));
                    }
                }
                self.montre_choisie = None;
                self.confirmer_suppression = false;
            }
        });
    }
}
