// SPDX-License-Identifier: GPL-2.0-only
//! Fenêtre de l'assistant de première utilisation.

use super::composants::pal;
use super::mesure::{barres_signal, fr};
use super::parametres::{champ_angle, choix_calibre};
use super::{textes, App, Vue};
use crate::assistant::{Assistant, Contexte, Etape, CONSEILS_PLACEMENT};
use crate::moteur::Commande;
use eframe::egui::{self, RichText};
use tg_core::bph::PRESET_BPH;

impl App {
    pub(super) fn contexte_assistant(&self) -> Contexte {
        Contexte {
            micro_ouvert: self.etat.en_marche && !self.source_fichier,
            qualite: self.etat.qualite,
            signal: if self.etat.perime {
                0
            } else {
                self.etat.signal
            },
            bph_detecte: self.etat.mesure.as_ref().map(|m| m.bph),
            calibration_existante: self.calibration_active().is_some(),
        }
    }

    fn terminer_assistant(&mut self, a: &Assistant) {
        self.params.assistant_termine = true;
        if a.bph_confirme.is_some() {
            self.params.bph = a.bph_confirme;
        }
        self.params.calibre = a.calibre.clone();
        if let Some(l) = a.angle_levee {
            self.params.angle_levee = l;
        }
        self.edition = self.params.clone();
        self.enregistrer_params();
        if a.lancer_calibration {
            self.vue = Vue::Calibration;
            self.moteur
                .envoyer(Commande::DemarrerNtp(self.params_ntp()));
        } else {
            self.vue = Vue::Mesure;
        }
    }

    fn contenu_etape(&mut self, ui: &mut egui::Ui, a: &mut Assistant, c: &Contexte) {
        match a.etape() {
            Etape::Bienvenue => {
                ui.label(textes::A_BIENVENUE);
            }
            Etape::Micro => {
                let avant = self.edition.peripherique.clone();
                let txt = avant
                    .clone()
                    .unwrap_or_else(|| textes::P_MICRO_DEFAUT.into());
                egui::ComboBox::from_id_salt("a_micro")
                    .width(340.0)
                    .selected_text(txt)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.edition.peripherique,
                            None,
                            textes::P_MICRO_DEFAUT,
                        );
                        for d in &self.peripheriques {
                            ui.selectable_value(
                                &mut self.edition.peripherique,
                                Some(d.name.clone()),
                                &d.name,
                            );
                        }
                    });
                if self.edition.peripherique != avant {
                    self.params.peripherique = self.edition.peripherique.clone();
                    self.ouvrir_micro();
                }
                if let Some(n) = &self.etat.niveau {
                    let x = ((n.peak_dbfs + 60.0) / 60.0).clamp(0.0, 1.0) as f32;
                    ui.add(
                        egui::ProgressBar::new(x)
                            .text(format!("niveau : {} dBFS", fr(n.peak_dbfs, 0))),
                    );
                }
                ui.label("Tapotez doucement près du micro : la barre doit bouger.");
            }
            Etape::Placement => {
                for t in CONSEILS_PLACEMENT {
                    ui.label(format!("• {t}"));
                }
            }
            Etape::Ecoute => {
                ui.horizontal(|ui| {
                    barres_signal(ui, c.signal);
                    ui.label(textes::qualite(c.qualite));
                });
            }
            Etape::Cadence => {
                match c.bph_detecte {
                    Some(b) => {
                        ui.label(
                            RichText::new(format!(
                                "Cadence détectée : {b} bph ({} alternances par seconde)",
                                fr(b as f64 / 3600.0, 1)
                            ))
                            .strong(),
                        );
                        if ui.button(textes::A_CONFIRMER).clicked() {
                            a.confirmer_cadence(b);
                        }
                    }
                    None => {
                        ui.label(textes::A_CADENCE_ATTENTE);
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(textes::A_AUTRE_CADENCE);
                    for b in PRESET_BPH {
                        if ui
                            .selectable_label(a.bph_confirme == Some(b), b.to_string())
                            .clicked()
                        {
                            a.confirmer_cadence(b);
                        }
                    }
                });
            }
            Etape::Calibre => {
                ui.label(textes::P_CALIBRE);
                match choix_calibre(
                    ui,
                    &self.calibres,
                    &mut self.recherche,
                    a.calibre.as_deref(),
                ) {
                    Some(Some(c)) => a.choisir_calibre(&c.nom, c.bph, c.angle_levee),
                    Some(None) => a.calibre = None,
                    None => {}
                }
                ui.label(textes::P_ANGLE);
                let mut angle = a.angle_levee.unwrap_or(self.params.angle_levee);
                champ_angle(ui, &mut angle, &self.calibres, a.calibre.as_deref());
                a.angle_levee = Some(angle);
            }
            Etape::Calibration => {
                ui.label(Assistant::conseil_calibration(c));
                if !c.calibration_existante {
                    ui.checkbox(&mut a.lancer_calibration, textes::A_LANCER_CALIB);
                }
            }
            Etape::Fin => {
                ui.label(textes::A_FIN);
            }
        }
    }

    pub(super) fn fenetre_assistant(&mut self, ctx: &egui::Context) {
        let Some(mut a) = self.assistant.take() else {
            return;
        };
        let c = self.contexte_assistant();
        let mut ouvert = true;
        let mut fini = false;
        egui::Window::new(format!("{} — {}", textes::ASSISTANT, a.etape().titre()))
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut ouvert)
            .show(ctx, |ui| {
                ui.add(egui::ProgressBar::new(a.progression()));
                ui.add_space(6.0);
                self.contenu_etape(ui, &mut a, &c);
                ui.add_space(8.0);
                if let Err(r) = a.peut_avancer(&c) {
                    if a.etape() != Etape::Fin {
                        ui.colored_label(pal(ui).orange, r);
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            a.etape() != Etape::Bienvenue,
                            egui::Button::new(textes::A_PRECEDENT),
                        )
                        .clicked()
                    {
                        a.precedente();
                    }
                    if a.etape() == Etape::Fin {
                        fini = ui.button(textes::A_TERMINER).clicked();
                    } else if ui
                        .add_enabled(
                            a.peut_avancer(&c).is_ok(),
                            egui::Button::new(textes::A_SUIVANT),
                        )
                        .clicked()
                    {
                        a.suivante(&c);
                    }
                    if ui.button(textes::A_QUITTER).clicked() {
                        fini = true;
                    }
                });
            });
        if fini {
            self.terminer_assistant(&a);
        } else if !ouvert {
            self.params.assistant_termine = true;
            self.edition.assistant_termine = true;
            self.enregistrer_params();
        } else {
            self.assistant = Some(a);
        }
    }
}
