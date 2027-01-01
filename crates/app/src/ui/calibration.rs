// SPDX-License-Identifier: GPL-2.0-only
//! Vue Calibration : NTP (sans appareil), montre à quartz, calibrations
//! enregistrées.

use super::composants::{doux, pal};
use super::mesure::{barres_signal, fr};
use super::{textes, unix_maintenant, App};
use crate::moteur::{Commande, Mode};
use crate::ntp::{resume, temps_restant, EtatNtp};
use eframe::egui::{self, RichText};
use std::cmp::Ordering;
use tg_calib::quartz::QuartzState;
use tg_calib::CalibMethod;

fn methode(m: CalibMethod) -> &'static str {
    match m {
        CalibMethod::Ntp => "NTP",
        CalibMethod::SystemClock => "horloge système",
        CalibMethod::Quartz => "montre à quartz",
        CalibMethod::Manual => "manuelle",
    }
}

/// Barre d'avancement avec le temps restant, puis la liste des étapes.
fn etapes_ntp(ui: &mut egui::Ui, n: &EtatNtp) {
    let x = n.avancement();
    let texte = n.reste_s.map_or(textes::NTP_RESTE_INCONNU.into(), |r| {
        format!("{:.0} % — {}", x * 100.0, temps_restant(r))
    });
    ui.add(egui::ProgressBar::new(x).text(texte));
    let courante = n.etape();
    for (i, t) in textes::NTP_ETAPES.iter().enumerate() {
        match i.cmp(&courante) {
            Ordering::Less => ui.colored_label(pal(ui).vert, format!("✔ {t}")),
            Ordering::Equal => ui.label(RichText::new(format!("⏳ {t}")).strong()),
            Ordering::Greater => ui.label(doux(ui, format!("• {t}"))),
        };
    }
}

impl App {
    /// Enregistre le résultat NTP dès qu'il arrive (une seule fois).
    pub(super) fn suivre_ntp(&mut self) {
        let Some(r) = self.etat.ntp.as_ref().and_then(|n| n.resultat.clone()) else {
            return;
        };
        if self.ntp_enregistre == Some(r.date_unix) {
            return;
        }
        self.ntp_enregistre = Some(r.date_unix);
        self.store.set(r);
        self.enregistrer_store();
        self.reglages_envoyes = None;
        self.message = Some((textes::NTP_REUSSIE.into(), false));
    }

    fn section_ntp(&mut self, ui: &mut egui::Ui) {
        ui.heading(textes::NTP_TITRE);
        ui.label(textes::NTP_EXPLICATION);
        ui.colored_label(pal(ui).orange, textes::NTP_TEMPERATURE);
        let micro = self.etat.en_marche && !self.source_fichier;
        let en_cours = self.etat.ntp.as_ref().is_some_and(|n| !n.termine);
        ui.horizontal(|ui| {
            if en_cours {
                if ui.button(textes::NTP_ARRETER).clicked() {
                    self.moteur.envoyer(Commande::ArreterNtp);
                }
            } else if ui
                .add_enabled(micro, egui::Button::new(textes::NTP_LANCER))
                .clicked()
            {
                self.moteur
                    .envoyer(Commande::DemarrerNtp(self.params_ntp()));
            }
            if !micro {
                ui.label(textes::NTP_MICRO_REQUIS);
            }
        });
        let Some(n) = self.etat.ntp.clone() else {
            return;
        };
        ui.label(format!(
            "{} {} — {} min écoulées{}",
            textes::NTP_SOURCE,
            n.source,
            fr(n.duree_s / 60.0, 0),
            if n.salve_en_cours {
                " — interrogation en cours…"
            } else {
                ""
            }
        ));
        if !n.termine {
            etapes_ntp(ui, &n);
        }
        if let Some(e) = &n.estimation {
            ui.label(RichText::new(resume(e)).strong());
            ui.label(format!(
                "Cible : ± {} s/j ; {} salves NTP retenues.",
                fr(self.params.cible_ntp_s_j, 2),
                e.ntp_points
            ));
        }
        if let Some(a) = &n.avertissement {
            ui.colored_label(pal(ui).orange, a);
        }
        if let Some(e) = &n.erreur {
            ui.colored_label(
                pal(ui).orange,
                format!("Dernière erreur réseau : {e} (nouvel essai dans 30 s)"),
            );
        }
        if let Some(e) = &n.echec {
            ui.colored_label(pal(ui).rouge, format!("Calibration interrompue : {e}"));
        }
        if n.resultat.is_some() {
            ui.colored_label(pal(ui).vert, textes::NTP_REUSSIE);
        }
    }

    fn section_quartz(&mut self, ui: &mut egui::Ui) {
        ui.heading(textes::QUARTZ_TITRE);
        ui.label(textes::QUARTZ_EXPLICATION);
        if self.mode == Mode::Mesure {
            if ui.button(textes::QUARTZ_LANCER).clicked() {
                self.mode = Mode::Quartz;
            }
            return;
        }
        if ui.button(textes::QUARTZ_ARRETER).clicked() {
            self.mode = Mode::Mesure;
        }
        let Some(q) = self.etat.quartz else {
            ui.spinner();
            return;
        };
        ui.horizontal(|ui| {
            barres_signal(ui, q.signal);
            ui.add(egui::ProgressBar::new(q.percent as f32 / 100.0).show_percentage());
        });
        match q.state {
            QuartzState::Acquiring => {}
            QuartzState::Failed => {
                ui.colored_label(pal(ui).rouge, textes::QUARTZ_ECHEC);
            }
            QuartzState::Done => {
                if let Some(ppm) = q.result_ppm() {
                    ui.label(
                        RichText::new(format!("Erreur de la carte son : {} ppm", fr(ppm, 2)))
                            .strong(),
                    );
                }
                let nom = self.etat.source.clone().unwrap_or_default();
                if ui
                    .add_enabled(
                        !self.source_fichier,
                        egui::Button::new(textes::QUARTZ_ENREGISTRER),
                    )
                    .clicked()
                {
                    if let Some(r) = tg_calib::quartz::record_from_quartz(
                        &q,
                        &nom,
                        self.etat.frequence,
                        unix_maintenant(),
                    ) {
                        self.store.set(r);
                        self.enregistrer_store();
                        self.reglages_envoyes = None;
                        self.message = Some(("Calibration enregistrée.".into(), false));
                        self.mode = Mode::Mesure;
                    }
                }
            }
        }
    }

    fn section_enregistrees(&mut self, ui: &mut egui::Ui) {
        ui.heading(textes::CALIBRATIONS_ENREGISTREES);
        let maintenant = unix_maintenant();
        egui::Grid::new("calibrations")
            .striped(true)
            .show(ui, |ui| {
                for t in [
                    "Micro",
                    "Fréquence",
                    "Correction",
                    "Incertitude (95 %)",
                    "Méthode",
                    "Âge",
                ] {
                    ui.label(RichText::new(t).strong());
                }
                ui.end_row();
                for r in self.store.records() {
                    ui.label(&r.device);
                    ui.label(format!("{} Hz", r.sample_rate));
                    ui.label(format!(
                        "{} ppm ({} s/j)",
                        fr(r.ppm, 2),
                        fr(r.ppm * 0.0864, 3)
                    ));
                    ui.label(format!("± {} ppm", fr(r.uncertainty_ppm, 2)));
                    ui.label(methode(r.method));
                    ui.label(format!(
                        "{} j",
                        fr((maintenant - r.date_unix) as f64 / 86400.0, 0)
                    ));
                    ui.end_row();
                }
            });
        if self.store.records().is_empty() {
            ui.label("Aucune calibration enregistrée.");
        }
    }

    pub(super) fn vue_calibration(&mut self, ui: &mut egui::Ui) {
        self.section_ntp(ui);
        ui.separator();
        self.section_quartz(ui);
        ui.separator();
        self.section_enregistrees(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un caractère absent de la police s'afficherait comme un carré vide.
    #[test]
    fn signes_des_etapes_dans_la_police() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            let police = egui::FontId::proportional(14.0);
            assert!(ctx.fonts(|f| f.has_glyphs(&police, "✔⏳•")));
        });
    }
}
