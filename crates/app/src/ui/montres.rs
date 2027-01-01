// SPDX-License-Identifier: GPL-2.0-only
//! Vue « Mes montres » : fiches, historique, graphe, exports CSV, PDF et image.

use super::composants::{bouton_principal, doux, pal};
use super::mesure::fr;
use super::{textes, unix_maintenant, App};
use crate::logique::export::{date_texte, ecrire_csv, ecrire_rapport_pdf};
use crate::logique::historique::{Mode as ModeSession, Montre, Session};
use crate::logique::positions::Position;
use eframe::egui::{self, RichText};
use eframe::icon_data::IconDataExt as _;
use egui_plot::{Line, Plot, PlotPoints, Points};

/// Nom de fichier tiré du nom de la montre.
fn nom_fichier(montre: &Montre) -> String {
    montre
        .nom
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect()
}

/// PNG de la partie `zone` (en points) d'une capture de la fenêtre.
fn png_zone(capture: &egui::ColorImage, zone: egui::Rect, ppp: f32) -> Result<Vec<u8>, String> {
    let taille = egui::vec2(capture.width() as f32, capture.height() as f32) / ppp;
    let fenetre = egui::Rect::from_min_size(egui::Pos2::ZERO, taille);
    let image = capture.region(&zone.intersect(fenetre), Some(ppp));
    egui::IconData {
        rgba: image.as_raw().to_vec(),
        width: image.width() as u32,
        height: image.height() as u32,
    }
    .to_png_bytes()
}

/// Résultat d'une mesure, présenté pour un lecteur extérieur (annonce, forum).
fn fiche_mesure(ui: &mut egui::Ui, montre: &Montre, s: &Session) {
    ui.label(
        RichText::new(&montre.nom)
            .size(26.0)
            .strong()
            .color(pal(ui).texte),
    );
    if let Some(c) = &montre.calibre {
        ui.label(doux(ui, format!("Calibre {c}")).size(16.0));
    }
    ui.add_space(12.0);
    let absent = || textes::PAS_DE_MESURE.to_string();
    let signe = if s.marche > 0.0 { "+" } else { "" };
    ui.columns(4, |c| {
        for (ui, (libelle, valeur)) in c.iter_mut().zip([
            (textes::MARCHE, format!("{signe}{} s/j", fr(s.marche, 1))),
            ("Beat error", format!("{} ms", fr(s.beat_error, 1))),
            (
                "Amplitude",
                s.amplitude.map_or_else(absent, |a| format!("{a:.0}°")),
            ),
            (
                textes::CADENCE,
                if s.bph > 0 {
                    format!("{} bph", s.bph)
                } else {
                    absent()
                },
            ),
        ]) {
            ui.label(doux(ui, libelle));
            ui.label(
                RichText::new(valeur)
                    .size(22.0)
                    .strong()
                    .color(pal(ui).texte),
            );
        }
    });
    ui.add_space(12.0);
    match s.mode {
        ModeSession::Simple => {
            if let Some(p) = &s.position {
                ui.label(format!("Montre mesurée {p}."));
            }
        }
        ModeSession::Multipositions => {
            ui.label(RichText::new("Moyennes d'un test en 6 positions :").strong());
            for ligne in s.details.iter().flat_map(|d| d.lines()) {
                // les abréviations de position ne parlent pas à un acheteur
                let en_clair = ligne.split_once(" : ").and_then(|(a, reste)| {
                    let p = Position::TOUTES.iter().find(|p| p.abreviation() == a)?;
                    Some(format!("{} : {reste}", p.libelle()))
                });
                ui.label(en_clair.unwrap_or_else(|| {
                    ligne
                        .replace("amplitude H→V", "amplitude sur la tranche")
                        .replace("H−V", "écart à plat / sur la tranche")
                }));
            }
        }
    }
    ui.add_space(8.0);
    let calibration = if s.cal_ppm == 0.0 {
        "non calibrée (marche à quelques s/j près)"
    } else {
        "calibrée"
    };
    ui.label(
        doux(
            ui,
            format!(
                "Mesuré le {} avec tg-rust · angle de levée {}° · carte son {calibration}",
                &date_texte(s.date)[..10],
                fr(s.angle_levee, 0),
            ),
        )
        .size(12.0),
    );
}

impl App {
    /// Aperçu de l'image à partager. L'image est une capture de l'aperçu.
    // shortcut: la définition du PNG suit celle de l'écran (648 px de large à 100 %) ; passer à un rendu hors écran s'il faut plus.
    fn fenetre_image(&mut self, ctx: &egui::Context) {
        let Some((montre, s)) = self.image.clone() else {
            return;
        };
        let mut ouverte = true;
        egui::Window::new("Image à partager")
            .open(&mut ouverte)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                let zone = egui::Frame::new()
                    .fill(pal(ui).fond)
                    .inner_margin(24)
                    .show(ui, |ui| {
                        ui.set_width(600.0);
                        fiche_mesure(ui, &montre, &s);
                    })
                    .response
                    .rect;
                if ui
                    .add(bouton_principal(ui, "Enregistrer l'image (PNG)"))
                    .clicked()
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                    ctx.request_repaint();
                }
                // la capture demandée arrive à l'image suivante
                let capture = ctx.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Screenshot { image, .. } => Some(image.clone()),
                        _ => None,
                    })
                });
                if let Some(capture) = capture {
                    let dossier = self.dossier_exports();
                    let chemin = dossier.join(format!("{}-{}.png", nom_fichier(&montre), s.id));
                    let r = png_zone(&capture, zone, ctx.pixels_per_point()).and_then(|png| {
                        std::fs::create_dir_all(&dossier)
                            .and_then(|_| std::fs::write(&chemin, png))
                            .map_err(|e| e.to_string())
                    });
                    self.message = Some(match r {
                        Ok(()) => (format!("Image créée : {}", chemin.display()), false),
                        Err(e) => (e, true),
                    });
                    self.image = None;
                }
            });
        if !ouverte {
            self.image = None;
        }
    }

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
                    .small_button("Image")
                    .on_hover_text("Image de ce résultat, à joindre à une annonce ou à un message")
                    .clicked()
                {
                    self.image = Some((montre.clone(), s.clone()));
                }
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
            let base = nom_fichier(&montre);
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
        self.fenetre_image(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_recadre_a_la_zone() {
        let mut capture = egui::ColorImage::new([8, 6], egui::Color32::WHITE);
        for (x, y) in [(2, 2), (3, 2), (2, 3), (3, 3)] {
            capture[(x, y)] = egui::Color32::RED;
        }
        let lire = |zone| {
            let png = png_zone(&capture, zone, 2.0).unwrap();
            eframe::icon_data::from_png_bytes(&png).unwrap()
        };
        let p = egui::pos2;
        let i = lire(egui::Rect::from_min_max(p(1.0, 1.0), p(2.0, 2.0)));
        assert_eq!((i.width, i.height), (2, 2));
        assert_eq!(i.rgba, [255, 0, 0, 255].repeat(4));
        // une zone qui dépasse de la fenêtre est rognée
        let i = lire(egui::Rect::from_min_max(p(3.0, 1.0), p(9.0, 9.0)));
        assert_eq!((i.width, i.height), (2, 4));
    }
}
