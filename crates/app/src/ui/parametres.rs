// SPDX-License-Identifier: GPL-2.0-only
//! Vue Paramètres : micro, fréquence, cadence, calibre, NTP, durées.

use super::{textes, App};
use crate::assistant::Assistant;
use crate::logique::calibres::{BaseCalibres, Calibre};
use eframe::egui::{self, RichText};
use tg_audio::devices::STANDARD_SAMPLE_RATES;
use tg_audio::list_input_devices;
use tg_core::bph::PRESET_BPH;

/// Liste déroulante du catalogue de calibres, groupé par marque et filtrable.
/// Renvoie le choix fait : un calibre, ou `Some(None)` pour « hors catalogue ».
pub(super) fn choix_calibre<'a>(
    ui: &mut egui::Ui,
    base: &'a BaseCalibres,
    recherche: &mut String,
    actuel: Option<&str>,
) -> Option<Option<&'a Calibre>> {
    let mut choix = None;
    egui::ComboBox::from_id_salt("calibre")
        .selected_text(actuel.unwrap_or(textes::HORS_CATALOGUE))
        .height(420.0)
        // le champ de recherche doit pouvoir être cliqué sans fermer la liste
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.add(egui::TextEdit::singleline(recherche).hint_text(textes::RECHERCHE));
            if ui
                .selectable_label(actuel.is_none(), textes::HORS_CATALOGUE)
                .clicked()
            {
                choix = Some(None);
            }
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    let mut marque = "";
                    for c in base.lister(recherche) {
                        // « ETA (Valjoux) » est rangé avec « ETA »
                        let m = c.fabricant.split(" (").next().unwrap_or_default();
                        if m != marque {
                            ui.label(RichText::new(m).strong());
                            marque = m;
                        }
                        let mut t = c.nom.clone();
                        if let Some(a) = c.angle_levee {
                            t.push_str(&format!(" — {a}°"));
                        }
                        t.push_str(&format!(" — {} bph", c.bph));
                        if c.statut != "sourcé" {
                            t.push_str(" (à vérifier)");
                        }
                        if ui
                            .selectable_label(actuel == Some(c.nom.as_str()), t)
                            .on_hover_text(c.source.join("\n"))
                            .clicked()
                        {
                            choix = Some(Some(c));
                        }
                    }
                });
            if choix.is_some() {
                recherche.clear();
                ui.memory_mut(|m| m.close_popup());
            }
        });
    choix
}

/// Angle de levée modifiable ; signale un angle différent du catalogue.
pub(super) fn champ_angle(
    ui: &mut egui::Ui,
    angle: &mut f64,
    base: &BaseCalibres,
    calibre: Option<&str>,
) -> egui::Response {
    let rep = ui
        .add(
            egui::DragValue::new(angle)
                .range(10.0..=90.0)
                .speed(0.5)
                .suffix("°"),
        )
        .on_hover_text(textes::P_ANGLE_AIDE);
    let catalogue = base
        .calibres()
        .iter()
        .find(|c| Some(c.nom.as_str()) == calibre)
        .and_then(|c| c.angle_levee);
    if let Some(a) = catalogue.filter(|a| a != angle) {
        ui.label(RichText::new(format!("personnalisé (catalogue : {a}°)")).small());
    }
    rep
}

impl App {
    pub(super) fn vue_parametres(&mut self, ui: &mut egui::Ui) {
        let e = &mut self.edition;
        ui.heading(textes::P_MICRO);
        ui.horizontal(|ui| {
            let txt = e
                .peripherique
                .clone()
                .unwrap_or_else(|| textes::P_MICRO_DEFAUT.into());
            egui::ComboBox::from_id_salt("micro")
                .width(360.0)
                .selected_text(txt)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut e.peripherique, None, textes::P_MICRO_DEFAUT);
                    for d in &self.peripheriques {
                        let l = if d.is_default {
                            format!("{} (par défaut)", d.name)
                        } else {
                            d.name.clone()
                        };
                        ui.selectable_value(&mut e.peripherique, Some(d.name.clone()), l);
                    }
                });
            if ui.button(textes::P_ACTUALISER).clicked() {
                match list_input_devices() {
                    Ok(l) => self.peripheriques = l,
                    Err(err) => self.message = Some((err.to_string(), true)),
                }
            }
        });
        if self.peripheriques.is_empty() {
            ui.colored_label(
                super::composants::pal(ui).rouge,
                "Aucun micro détecté : branchez-en un puis actualisez la liste.",
            );
        }
        let frequences: Vec<u32> = e
            .peripherique
            .as_ref()
            .and_then(|n| self.peripheriques.iter().find(|d| &d.name == n))
            .or_else(|| self.peripheriques.iter().find(|d| d.is_default))
            .map_or_else(
                || STANDARD_SAMPLE_RATES.to_vec(),
                |d| d.sample_rates.clone(),
            );
        ui.horizontal(|ui| {
            ui.label(textes::P_FREQUENCE);
            let txt = e
                .frequence
                .map_or(textes::P_AUTO.to_string(), |f| format!("{f} Hz"));
            egui::ComboBox::from_id_salt("frequence")
                .selected_text(txt)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut e.frequence, None, textes::P_AUTO);
                    for f in &frequences {
                        ui.selectable_value(&mut e.frequence, Some(*f), format!("{f} Hz"));
                    }
                });
        });

        ui.separator();
        ui.heading("Mesure");
        egui::Grid::new("p_mesure").num_columns(2).show(ui, |ui| {
            ui.label(textes::P_CALIBRE);
            if let Some(c) = choix_calibre(
                ui,
                &self.calibres,
                &mut self.recherche,
                e.calibre.as_deref(),
            ) {
                e.choisir_calibre(c);
            }
            ui.end_row();
            ui.label(textes::P_BPH);
            let txt = e
                .bph
                .map_or(textes::P_BPH_AUTO.to_string(), |b| b.to_string());
            egui::ComboBox::from_id_salt("p_bph")
                .selected_text(txt)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut e.bph, None, textes::P_BPH_AUTO);
                    for b in PRESET_BPH {
                        ui.selectable_value(&mut e.bph, Some(b), b.to_string());
                    }
                });
            ui.end_row();
            ui.label(textes::P_ANGLE)
                .on_hover_text(textes::P_ANGLE_AIDE);
            ui.horizontal(|ui| {
                champ_angle(ui, &mut e.angle_levee, &self.calibres, e.calibre.as_deref());
            });
            ui.end_row();
            ui.label(textes::P_LIGHT);
            ui.checkbox(&mut e.light, "");
            ui.end_row();
            ui.label(textes::P_CAL_MANUELLE);
            ui.horizontal(|ui| {
                let mut actif = e.cal_manuelle_ppm.is_some();
                ui.checkbox(&mut actif, "");
                if actif {
                    let mut v = e.cal_manuelle_ppm.unwrap_or(0.0);
                    ui.add(
                        egui::DragValue::new(&mut v)
                            .range(-1000.0..=1000.0)
                            .speed(0.1)
                            .suffix(" ppm"),
                    );
                    e.cal_manuelle_ppm = Some(v);
                } else {
                    e.cal_manuelle_ppm = None;
                }
            });
            ui.end_row();
        });

        ui.separator();
        ui.heading("Calibration NTP");
        ui.label(textes::P_SERVEURS);
        let mut serveurs = e.serveurs_ntp.join("\n");
        if ui
            .add(egui::TextEdit::multiline(&mut serveurs).desired_rows(2))
            .changed()
        {
            e.serveurs_ntp = serveurs
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
        }
        egui::Grid::new("p_ntp").num_columns(2).show(ui, |ui| {
            ui.label(textes::P_CIBLE);
            ui.add(
                egui::DragValue::new(&mut e.cible_ntp_s_j)
                    .range(0.01..=10.0)
                    .speed(0.01),
            );
            ui.end_row();
            ui.label(textes::P_INTERVALLE);
            ui.add(egui::DragValue::new(&mut e.intervalle_salves_s).range(10.0..=3600.0));
            ui.end_row();
            ui.label(textes::P_DUREE_MAX);
            ui.add(egui::DragValue::new(&mut e.duree_max_ntp_s).range(60.0..=86400.0));
            ui.end_row();
            ui.label(textes::P_AGE_MAX);
            ui.add(egui::DragValue::new(&mut e.age_max_calibration_jours).range(1.0..=3650.0));
            ui.end_row();
        });
        ui.separator();
        ui.heading(textes::VUE_POSITIONS);
        egui::Grid::new("p_pos").num_columns(2).show(ui, |ui| {
            ui.label(textes::P_STABILISATION);
            ui.add(egui::DragValue::new(&mut e.stabilisation_s).range(0.0..=600.0));
            ui.end_row();
            ui.label(textes::P_MESURE_POSITION);
            ui.add(egui::DragValue::new(&mut e.mesure_position_s).range(5.0..=3600.0));
            ui.end_row();
        });

        ui.separator();
        let modifie = self.edition != self.params;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(modifie, egui::Button::new(textes::P_ENREGISTRER))
                .clicked()
            {
                let source_changee = self.edition.peripherique != self.params.peripherique
                    || self.edition.frequence != self.params.frequence;
                self.params = self.edition.clone().valider();
                self.edition = self.params.clone();
                self.enregistrer_params();
                self.reinitialiser_stabilite();
                if source_changee && !self.source_fichier {
                    self.ouvrir_micro();
                }
            }
            if ui
                .add_enabled(modifie, egui::Button::new(textes::P_ANNULER))
                .clicked()
            {
                self.edition = self.params.clone();
            }
        });
        if ui.button(textes::P_RELANCER_ASSISTANT).clicked() {
            self.assistant = Some(Assistant::depuis(&self.params));
        }
        ui.label(
            RichText::new(format!(
                "{} {}",
                textes::P_DOSSIER,
                self.chemins.parametres.display()
            ))
            .small(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Position à l'écran du premier texte affiché contenant `t`.
    fn position(s: &egui::Shape, t: &str) -> Option<egui::Pos2> {
        match s {
            egui::Shape::Vec(v) => v.iter().find_map(|s| position(s, t)),
            egui::Shape::Text(x) if x.galley.text().contains(t) => {
                Some(x.pos + egui::vec2(4.0, 4.0))
            }
            _ => None,
        }
    }

    /// Clique sur le texte `t` ; renvoie le nom du calibre choisi.
    fn cliquer(ctx: &egui::Context, recherche: &mut String, t: &str) -> Option<Option<String>> {
        let base = BaseCalibres::integree().unwrap();
        let mut choix = None;
        let mut image = |events| {
            let entree = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 700.0),
                )),
                events,
                ..Default::default()
            };
            ctx.run(entree, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(c) = choix_calibre(ui, &base, recherche, None) {
                        choix = Some(c.map(|c| c.nom.clone()));
                    }
                });
            })
            .shapes
        };
        image(vec![]);
        let formes = image(vec![]);
        let pos = formes
            .iter()
            .find_map(|s| position(&s.shape, t))
            .unwrap_or_else(|| panic!("« {t} » n'est pas affiché"));
        image(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            image(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        choix
    }

    #[test]
    fn catalogue_visible_et_filtrable() {
        let ctx = egui::Context::default();
        let mut r = String::new();
        // sans rien taper, la liste montre le catalogue
        assert_eq!(cliquer(&ctx, &mut r, textes::HORS_CATALOGUE), None);
        assert_eq!(
            cliquer(&ctx, &mut r, "NH35A —"),
            Some(Some("NH35A".to_string()))
        );
        // cliquer dans la recherche ne ferme pas la liste
        assert_eq!(cliquer(&ctx, &mut r, textes::HORS_CATALOGUE), None);
        assert_eq!(cliquer(&ctx, &mut r, textes::RECHERCHE), None);
        r.push_str("9015");
        assert_eq!(
            cliquer(&ctx, &mut r, "9015 —"),
            Some(Some("9015".to_string()))
        );
        assert!(r.is_empty(), "la recherche est vidée après un choix");
    }
}
