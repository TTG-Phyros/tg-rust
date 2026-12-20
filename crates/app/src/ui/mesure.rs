// SPDX-License-Identifier: GPL-2.0-only
//! Vue Mesure : valeurs, diagnostic, bande papier, formes d'onde, source.

use super::{textes, unix_maintenant, App};
use crate::bande::{centrer, decaler, fenetre_onde, Bande};
use crate::logique::diagnostic::{
    diagnostiquer, Contexte, Diagnostic, Orientation, PointStabilite, Remontage, Voyant,
};
use crate::logique::historique::{Mode as ModeSession, Session};
use crate::moteur::Commande;
use eframe::egui::{self, Color32, RichText};
use egui_plot::{Line, Plot, PlotPoints};
use tg_core::bph::PRESET_BPH;

pub(super) const VERT: Color32 = Color32::from_rgb(40, 160, 70);
pub(super) const ORANGE: Color32 = Color32::from_rgb(230, 140, 0);
pub(super) const ROUGE: Color32 = Color32::from_rgb(210, 40, 40);

pub(super) fn couleur(v: Voyant) -> Color32 {
    match v {
        Voyant::Vert => VERT,
        Voyant::Orange => ORANGE,
        Voyant::Rouge => ROUGE,
    }
}

/// Nombre à la française.
pub(super) fn fr(x: f64, dec: usize) -> String {
    if x.is_finite() {
        format!("{x:.dec$}").replace('.', ",")
    } else {
        textes::PAS_DE_MESURE.into()
    }
}

/// Indicateur de signal (barres 0 à 4, comme l'icône de tg).
pub(super) fn barres_signal(ui: &mut egui::Ui, signal: i32) {
    let n = signal.clamp(0, 4);
    let c = match n {
        0 => ROUGE,
        1 | 2 => ORANGE,
        _ => VERT,
    };
    let (rep, p) = ui.allocate_painter(egui::vec2(44.0, 18.0), egui::Sense::hover());
    for i in 0..4 {
        let h = 5.0 + 3.0 * i as f32;
        let x = rep.rect.left() + 2.0 + 10.0 * i as f32;
        let r = egui::Rect::from_min_max(
            egui::pos2(x, rep.rect.bottom() - h),
            egui::pos2(x + 7.0, rep.rect.bottom()),
        );
        let fond = if i < n { c } else { Color32::from_gray(90) };
        p.rect_filled(r, 1.0, fond);
    }
    rep.on_hover_text(format!("{} : {n}/4", textes::SIGNAL));
}

/// Voyant rond de couleur.
pub(super) fn voyant(ui: &mut egui::Ui, c: Color32) {
    let (rep, p) = ui.allocate_painter(egui::vec2(18.0, 18.0), egui::Sense::hover());
    p.circle_filled(rep.rect.center(), 7.0, c);
}

impl App {
    /// Alimente le suivi de stabilité à chaque nouvelle analyse.
    pub(super) fn suivre_stabilite(&mut self) {
        let Some(m) = self.etat.mesure.as_ref() else {
            return;
        };
        let t = self.etat.horodatage as f64 / self.etat.frequence_analyse.max(1) as f64;
        if t <= self.derniere_mesure_t {
            if t + 1.0 < self.derniere_mesure_t {
                // nouvelle source : le temps repart de zéro
                self.derniere_mesure_t = 0.0;
                self.reinitialiser_stabilite();
            }
            return;
        }
        self.derniere_mesure_t = t;
        let signal = if self.etat.perime {
            0
        } else {
            self.etat.signal.clamp(0, 4) as u8
        };
        if let Some((_, st)) = self.diag.as_mut() {
            st.ajouter(PointStabilite {
                t_s: t,
                marche_s_j: m.rate_s_per_day,
                beat_error_ms: m.beat_error_ms,
                amplitude_deg: m.amplitude_deg,
                signal,
            });
        }
    }

    fn contexte_diagnostic(&self) -> Contexte {
        let tolerance = self
            .params
            .calibre
            .as_deref()
            .and_then(|n| {
                self.calibres
                    .rechercher(n, 1)
                    .first()
                    .map(|(c, _)| c.tolerance())
            })
            .flatten();
        Contexte {
            tolerance_marche: tolerance,
            ..self.contexte
        }
    }

    fn valeurs(&mut self, ui: &mut egui::Ui) {
        let m = self.etat.mesure;
        let couleur_valeur = if self.etat.perime {
            ORANGE
        } else {
            ui.visuals().strong_text_color()
        };
        let grand = |t: String| RichText::new(t).size(34.0).strong().color(couleur_valeur);
        ui.horizontal(|ui| {
            barres_signal(ui, self.etat.signal);
            if !self.etat.en_marche {
                ui.label("à l'arrêt");
            }
            if self.etat.perime {
                ui.colored_label(ORANGE, textes::PERIME);
            }
        });
        egui::Grid::new("valeurs")
            .num_columns(4)
            .spacing([40.0, 4.0])
            .show(ui, |ui| {
                for t in [
                    textes::MARCHE,
                    textes::BEAT_ERROR,
                    textes::AMPLITUDE,
                    textes::CADENCE,
                ] {
                    ui.label(t);
                }
                ui.end_row();
                match &m {
                    Some(m) => {
                        let marche = if m.rate_s_per_day.is_finite() {
                            format!("{:+.1}", m.rate_s_per_day).replace('.', ",")
                        } else {
                            textes::PAS_DE_MESURE.into()
                        };
                        ui.label(grand(format!("{marche} {}", textes::UNITE_MARCHE)));
                        ui.label(grand(format!(
                            "{} {}",
                            fr(m.beat_error_ms, 1),
                            textes::UNITE_BE
                        )));
                        ui.label(grand(m.amplitude_deg.map_or_else(
                            || textes::PAS_DE_MESURE.into(),
                            |a| format!("{a:.0}°"),
                        )));
                        ui.label(grand(format!("{} {}", m.bph, textes::UNITE_BPH)))
                            .on_hover_text(if m.bph_guessed {
                                textes::DEVINE
                            } else {
                                textes::IMPOSEE
                            });
                    }
                    None => {
                        for _ in 0..4 {
                            ui.label(grand(textes::PAS_DE_MESURE.into()));
                        }
                    }
                }
                ui.end_row();
            });
    }

    fn panneau_diagnostic(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Position :");
            ui.selectable_value(
                &mut self.contexte.orientation,
                Orientation::Horizontale,
                "à plat",
            );
            ui.selectable_value(
                &mut self.contexte.orientation,
                Orientation::Verticale,
                "sur la tranche",
            );
            ui.separator();
            ui.label("Remontage :");
            ui.selectable_value(&mut self.contexte.remontage, Remontage::Complet, "complet");
            ui.selectable_value(&mut self.contexte.remontage, Remontage::Partiel, "partiel");
            ui.selectable_value(
                &mut self.contexte.remontage,
                Remontage::Inconnu,
                "je ne sais pas",
            );
        });
        let ctx = self.contexte_diagnostic();
        let (Some(m), Some((seuils, st))) = (self.etat.mesure.as_ref(), self.diag.as_ref()) else {
            ui.label("Diagnostic : en attente d'une mesure.");
            return;
        };
        match diagnostiquer(m, &ctx, st, seuils) {
            Diagnostic::EnAttente { raison } => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(raison);
                });
            }
            Diagnostic::Verdicts(v) => {
                for d in v {
                    ui.horizontal_wrapped(|ui| {
                        voyant(ui, couleur(d.voyant));
                        ui.label(RichText::new(d.indicateur.libelle()).strong());
                        ui.label(&d.phrase);
                        ui.label(RichText::new(&d.action).italics());
                    });
                }
            }
        }
    }

    fn bande(&mut self, ui: &mut egui::Ui) {
        let Some(m) = self.etat.mesure.as_ref() else {
            ui.label(textes::BANDE);
            return;
        };
        let b = Bande::mesure(self.etat.frequence_analyse as f64, m.bph, m.rate_s_per_day);
        ui.horizontal(|ui| {
            ui.label(RichText::new(textes::BANDE).strong());
            ui.label(format!("largeur {} ms", fr(b.largeur_ms(), 1)));
            if ui.button(textes::GAUCHE).clicked() {
                self.centrage = decaler(self.centrage, b.largeur(), true);
            }
            if ui.button(textes::DROITE).clicked() {
                self.centrage = decaler(self.centrage, b.largeur(), false);
            }
            if ui.button(textes::CENTRER).clicked() {
                self.centrage = centrer(self.etat.evenements.last().copied(), b.largeur());
            }
            if ui.button(textes::EFFACER).clicked() {
                self.moteur.envoyer(Commande::EffacerBande);
            }
        });
        let largeur = ui.available_width().min(500.0);
        let (rep, p) = ui.allocate_painter(egui::vec2(largeur, 300.0), egui::Sense::hover());
        let r = rep.rect;
        p.rect_filled(r, 2.0, Color32::from_gray(250));
        let lignes = r.height() as usize;
        for (l, minute) in b.lignes_horaires(lignes) {
            let y = r.top() + l as f32;
            let c = if minute {
                Color32::from_rgb(230, 150, 150)
            } else {
                Color32::from_gray(215)
            };
            p.line_segment(
                [egui::pos2(r.left(), y), egui::pos2(r.right(), y)],
                egui::Stroke::new(1.0_f32, c),
            );
        }
        if let Some(pente) = b.pente {
            let bleu = egui::Stroke::new(1.0_f32, Color32::from_rgb(120, 150, 230));
            for x0 in [0.25f32, 0.75] {
                let x1 = x0 + pente as f32 * r.height();
                p.line_segment(
                    [
                        egui::pos2(r.left() + x0 * r.width(), r.top()),
                        egui::pos2(r.left() + x1 * r.width(), r.bottom()),
                    ],
                    bleu,
                );
            }
        }
        for pt in b.points(
            &self.etat.evenements,
            self.etat.horodatage,
            self.centrage,
            lignes,
        ) {
            let pos = egui::pos2(
                r.left() + pt.x as f32 * r.width(),
                r.top() + pt.ligne as f32,
            );
            p.circle_filled(pos, 1.3, Color32::BLACK);
        }
    }

    fn formes_d_onde(&self, ui: &mut egui::Ui) {
        let Some(res) = self.etat.resultat.as_ref() else {
            return;
        };
        let f = res.sample_rate as f64;
        ui.vertical(|ui| {
            for (nom, centre) in [(textes::TIC, res.tic), (textes::TAC, res.toc)] {
                ui.vertical(|ui| {
                    ui.label(nom);
                    let pts = fenetre_onde(&res.waveform, centre, f, 25.0, 10.0, res.waveform_max);
                    Plot::new(nom)
                        .width(260.0)
                        .height(120.0)
                        .allow_drag(false)
                        .allow_zoom(false)
                        .allow_scroll(false)
                        .include_y(0.0)
                        .include_y(1.0)
                        .x_axis_label("ms")
                        .show(ui, |pu| pu.line(Line::new(PlotPoints::from(pts))));
                });
            }
        });
    }

    fn panneau_source(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui
                .selectable_label(!self.source_fichier, textes::SOURCE_MICRO)
                .clicked()
            {
                self.ouvrir_micro();
            }
            if self.etat.en_marche {
                if ui.button(textes::ARRETER).clicked() {
                    self.moteur.envoyer(Commande::Arreter);
                }
            } else if ui.button(textes::DEMARRER).clicked() {
                self.ouvrir_micro();
            }
            ui.separator();
            match &self.etat.enregistrement {
                Some((chemin, duree)) => {
                    if ui.button(textes::ARRETER_ENREGISTREMENT).clicked() {
                        self.moteur.envoyer(Commande::Enregistrer(None));
                        self.chemin_wav = chemin.display().to_string();
                    }
                    ui.label(format!("{} s — {}", fr(*duree, 0), chemin.display()));
                }
                None => {
                    if ui
                        .add_enabled(
                            self.etat.en_marche,
                            egui::Button::new(textes::ENREGISTRER_WAV),
                        )
                        .clicked()
                    {
                        let dossier = self
                            .params
                            .dossier_enregistrements
                            .clone()
                            .unwrap_or_else(|| self.chemins.enregistrements.clone());
                        let nom = format!("tg-{}.wav", unix_maintenant());
                        self.moteur
                            .envoyer(Commande::Enregistrer(Some(dossier.join(nom))));
                    }
                }
            }
        });
        ui.collapsing(textes::SOURCE_FICHIER, |ui| {
            ui.horizontal(|ui| {
                ui.label(textes::CHEMIN_WAV);
                ui.text_edit_singleline(&mut self.chemin_wav);
            });
            ui.horizontal(|ui| {
                ui.label(textes::VITESSE);
                for v in [1.0, 4.0, 16.0] {
                    ui.selectable_value(&mut self.vitesse, v, format!("×{v}"));
                }
                if ui.button(textes::RELIRE).clicked() && !self.chemin_wav.trim().is_empty() {
                    self.relire(self.chemin_wav.trim().into());
                }
            });
            if self.source_fichier && self.etat.fin_fichier {
                ui.label(textes::FIN_FICHIER);
            }
            let dossier = self
                .params
                .dossier_enregistrements
                .clone()
                .unwrap_or_else(|| self.chemins.enregistrements.clone());
            let mut wavs: Vec<_> = std::fs::read_dir(&dossier)
                .map(|d| {
                    d.filter_map(|e| e.ok().map(|e| e.path()))
                        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")))
                        .collect()
                })
                .unwrap_or_default();
            wavs.sort();
            if !wavs.is_empty() {
                ui.label(textes::ENREGISTREMENTS);
                for w in wavs.iter().rev().take(10) {
                    if ui
                        .link(
                            w.file_name()
                                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                        )
                        .clicked()
                    {
                        self.chemin_wav = w.display().to_string();
                    }
                }
            }
        });
    }

    fn bandeau_calibration(&mut self, ui: &mut egui::Ui) {
        if self.source_fichier
            || self.params.cal_manuelle_ppm.is_some()
            || self.etat.source.is_none()
        {
            return;
        }
        let texte = match self.calibration_active() {
            None => Some(textes::NON_CALIBRE.to_string()),
            Some(r)
                if tg_calib::CalibrationStore::needs_recalibration(
                    r,
                    unix_maintenant(),
                    self.params.age_max_calibration_jours,
                ) =>
            {
                let jours = (unix_maintenant() - r.date_unix) as f64 / 86400.0;
                Some(format!(
                    "{} {} jours.",
                    textes::CALIBRATION_ANCIENNE,
                    fr(jours, 0)
                ))
            }
            Some(_) => None,
        };
        if let Some(t) = texte {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ORANGE, t);
                if ui.button(textes::CALIBRER).clicked() {
                    self.vue = super::Vue::Calibration;
                }
            });
        }
    }

    fn enregistrer_mesure(&mut self, ui: &mut egui::Ui) {
        let (Some(montres), Some(m)) = (self.montres(), self.etat.mesure) else {
            return;
        };
        if montres.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            let nom = self
                .montre_choisie
                .and_then(|id| montres.iter().find(|w| w.id == id))
                .map_or("choisir une montre…".to_string(), |w| w.nom.clone());
            egui::ComboBox::from_id_salt("montre_mesure")
                .selected_text(nom)
                .show_ui(ui, |ui| {
                    for w in &montres {
                        ui.selectable_value(&mut self.montre_choisie, Some(w.id), &w.nom);
                    }
                });
            let ok =
                self.montre_choisie.is_some() && m.rate_s_per_day.is_finite() && !self.etat.perime;
            if ui
                .add_enabled(
                    ok,
                    egui::Button::new("Enregistrer cette mesure dans la fiche"),
                )
                .clicked()
            {
                let s = Session {
                    id: 0,
                    montre_id: self.montre_choisie.unwrap_or_default(),
                    date: unix_maintenant(),
                    mode: ModeSession::Simple,
                    position: Some(match self.contexte.orientation {
                        Orientation::Horizontale => "à plat".into(),
                        Orientation::Verticale => "sur la tranche".into(),
                    }),
                    bph: m.bph,
                    angle_levee: self.params.angle_levee,
                    marche: m.rate_s_per_day,
                    beat_error: m.beat_error_ms,
                    amplitude: m.amplitude_deg,
                    cal_ppm: self.reglages().cal_ppm,
                    notes: String::new(),
                    details: None,
                };
                self.ajouter_session(&s, "Mesure enregistrée.");
            }
        });
    }

    /// Fiches de montres (None si l'historique est indisponible).
    pub(super) fn montres(&self) -> Option<Vec<crate::logique::historique::Montre>> {
        self.historique
            .as_ref()
            .map(|h| h.lister_montres().unwrap_or_default())
    }

    /// Ajoute une session à l'historique et affiche le résultat.
    pub(super) fn ajouter_session(&mut self, s: &Session, ok: &str) {
        let r = self.historique.as_ref().map(|h| h.ajouter_session(s));
        self.message = match r {
            Some(Ok(_)) => Some((ok.to_string(), false)),
            Some(Err(e)) => Some((e.to_string(), true)),
            None => None,
        };
    }

    pub(super) fn vue_mesure(&mut self, ui: &mut egui::Ui) {
        self.bandeau_calibration(ui);
        self.panneau_source(ui);
        ui.separator();
        self.valeurs(ui);
        ui.horizontal(|ui| {
            ui.label(textes::P_BPH);
            let txt = self
                .params
                .bph
                .map_or(textes::P_BPH_AUTO.to_string(), |b| b.to_string());
            let avant = self.params.bph;
            egui::ComboBox::from_id_salt("bph_mesure")
                .selected_text(txt)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.params.bph, None, textes::P_BPH_AUTO);
                    for b in PRESET_BPH {
                        ui.selectable_value(&mut self.params.bph, Some(b), b.to_string());
                    }
                });
            ui.label(textes::P_ANGLE);
            let a = self.params.angle_levee;
            let glisse = ui.add(
                egui::DragValue::new(&mut self.params.angle_levee)
                    .range(10.0..=90.0)
                    .speed(0.5)
                    .suffix("°"),
            );
            let change = avant != self.params.bph || a != self.params.angle_levee;
            if change {
                self.edition.bph = self.params.bph;
                self.edition.angle_levee = self.params.angle_levee;
                self.reinitialiser_stabilite();
            }
            // pendant un glissement, on n'écrit le fichier qu'une fois relâché
            if (change && !glisse.dragged()) || glisse.drag_stopped() {
                self.enregistrer_params();
            }
        });
        ui.separator();
        self.panneau_diagnostic(ui);
        self.enregistrer_mesure(ui);
        ui.separator();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| self.bande(ui));
            ui.vertical(|ui| self.formes_d_onde(ui));
        });
        ui.label(RichText::new(textes::LEGENDE_BANDE).small());
    }
}
