// SPDX-License-Identifier: GPL-2.0-only
//! Vue Paramètres : micro, fréquence, cadence, calibre, NTP, durées.

use super::{textes, App};
use crate::assistant::Assistant;
use eframe::egui::{self, RichText};
use tg_audio::devices::STANDARD_SAMPLE_RATES;
use tg_audio::list_input_devices;
use tg_core::bph::PRESET_BPH;

impl App {
    /// Liste de calibres correspondant à la recherche ; renvoie le calibre
    /// cliqué (nom, bph, angle de levée).
    pub(super) fn choix_calibre(
        &mut self,
        ui: &mut egui::Ui,
    ) -> Option<(String, u32, Option<f64>)> {
        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.add(egui::TextEdit::singleline(&mut self.recherche).hint_text(textes::RECHERCHE));
        });
        let mut choisi = None;
        for (c, _) in self.calibres.rechercher(&self.recherche, 8) {
            let mut t = format!("{} {} — {} bph", c.fabricant, c.nom, c.bph);
            if let Some(a) = c.angle_levee {
                t.push_str(&format!(", levée {a}°"));
            }
            if c.statut != "sourcé" {
                t.push_str(" (à vérifier)");
            }
            if ui.link(t).on_hover_text(c.source.join("\n")).clicked() {
                choisi = Some((c.nom.clone(), c.bph, c.angle_levee));
            }
        }
        choisi
    }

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
                egui::Color32::from_rgb(210, 40, 40),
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
            ui.add(
                egui::DragValue::new(&mut e.angle_levee)
                    .range(10.0..=90.0)
                    .speed(0.5)
                    .suffix("°"),
            );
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
        ui.heading(textes::P_CALIBRE);
        ui.label(format!(
            "Calibre actuel : {}",
            self.edition.calibre.as_deref().unwrap_or("aucun")
        ));
        if let Some((nom, bph, angle)) = self.choix_calibre(ui) {
            self.edition.calibre = Some(nom);
            self.edition.bph = Some(bph);
            if let Some(a) = angle {
                self.edition.angle_levee = a;
            }
        }
        if self.edition.calibre.is_some() && ui.button("Oublier le calibre").clicked() {
            self.edition.calibre = None;
        }

        let e = &mut self.edition;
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
                .add_enabled(
                    modifie,
                    egui::Button::new(textes::P_ENREGISTRER),
                )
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
            self.assistant = Some(Assistant::default());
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
