// SPDX-License-Identifier: GPL-2.0-only
//! Vue Mesure : valeurs, diagnostic, bande papier, formes d'onde, source.

use super::composants::{barre, bouton_principal, cadran, carte, doux, pal, segmente};
use super::{textes, unix_maintenant, App};
use crate::bande::{centrer, decaler, fenetre_onde, Bande};
use crate::logique::diagnostic::{
    diagnostiquer, voyant_de, Contexte, Diagnostic, Indicateur, Orientation, PointStabilite,
    Remontage, Verdict, Voyant,
};
use crate::logique::historique::{Mode as ModeSession, Session};
use crate::moteur::Commande;
use eframe::egui::{self, Color32, RichText};
use egui_plot::{Line, Plot, PlotPoints};
use tg_core::bph::PRESET_BPH;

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
        0 => pal(ui).rouge,
        1 | 2 => pal(ui).orange,
        _ => pal(ui).vert,
    };
    let (rep, p) = ui.allocate_painter(egui::vec2(44.0, 18.0), egui::Sense::hover());
    for i in 0..4 {
        let h = 5.0 + 3.0 * i as f32;
        let x = rep.rect.left() + 2.0 + 10.0 * i as f32;
        let r = egui::Rect::from_min_max(
            egui::pos2(x, rep.rect.bottom() - h),
            egui::pos2(x + 7.0, rep.rect.bottom()),
        );
        let fond = if i < n { c } else { pal(ui).barre_eteinte };
        p.rect_filled(r, 1.0, fond);
    }
    rep.on_hover_text(format!("{} : {n}/4", textes::SIGNAL));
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

    fn diagnostic(&self) -> Option<Diagnostic> {
        let (m, (seuils, st)) = (self.etat.mesure.as_ref()?, self.diag.as_ref()?);
        Some(diagnostiquer(m, &self.contexte_diagnostic(), st, seuils))
    }

    /// Zone (couleur du diagnostic) d'une valeur, pour dessiner les jauges.
    fn zone(&self, i: Indicateur) -> impl Fn(f64) -> Option<Voyant> + '_ {
        let ctx = self.contexte_diagnostic();
        move |x| self.diag.as_ref().map(|(s, _)| voyant_de(i, x, &ctx, s))
    }

    /// Plage affichée par la jauge de chaque indicateur, tirée des seuils.
    fn plage(&self, i: Indicateur) -> (f64, f64) {
        let Some((s, _)) = self.diag.as_ref() else {
            return match i {
                Indicateur::Marche => (-45.0, 45.0),
                Indicateur::BeatError => (0.0, 1.8),
                Indicateur::Amplitude => (150.0, 360.0),
            };
        };
        match i {
            Indicateur::Marche => (-1.5 * s.marche.orange, 1.5 * s.marche.orange),
            Indicateur::BeatError => (0.0, 1.5 * s.beat_error.orange),
            Indicateur::Amplitude => (s.amplitude.orange_min - 50.0, s.amplitude.max + 30.0),
        }
    }

    fn couleur_valeur(&self, ui: &egui::Ui) -> Color32 {
        if self.etat.perime {
            pal(ui).orange
        } else {
            pal(ui).texte
        }
    }

    fn entete(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Mesure")
                        .size(26.0)
                        .strong()
                        .color(pal(ui).texte),
                );
                let etat = if self.source_fichier {
                    if self.etat.fin_fichier {
                        textes::FIN_FICHIER
                    } else {
                        "Relecture d'un fichier WAV"
                    }
                } else if self.etat.en_marche {
                    "En direct depuis le micro"
                } else {
                    "À l'arrêt"
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(doux(ui, etat));
                    if let Some((chemin, duree)) = &self.etat.enregistrement {
                        ui.label(doux(
                            ui,
                            format!(
                                "· enregistrement {} s — {}",
                                fr(*duree, 0),
                                chemin.display()
                            ),
                        ));
                    }
                    if self.etat.perime {
                        ui.colored_label(pal(ui).orange, textes::PERIME);
                    }
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.boutons_source(ui);
            });
        });
    }

    fn bandeau_verdict(&self, ui: &mut egui::Ui, d: Option<&Diagnostic>) {
        let pa = pal(ui);
        let gris = (pa.bandeaux[0].0, pa.bandeaux[0].1, pa.repere);
        let (titre, detail, (fond, encre, pastille), attente) = match d {
            None => (
                "Diagnostic".to_string(),
                "En attente d'une mesure.".to_string(),
                gris,
                false,
            ),
            Some(Diagnostic::EnAttente { raison }) => (
                "La mesure se stabilise…".to_string(),
                raison.clone(),
                gris,
                true,
            ),
            Some(Diagnostic::Verdicts(v)) => {
                let pire = v.iter().map(|x| x.voyant).max().unwrap_or(Voyant::Vert);
                let actions: Vec<&str> = v
                    .iter()
                    .filter(|x| x.voyant != Voyant::Vert)
                    .map(|x| x.action.as_str())
                    .collect();
                match pire {
                    Voyant::Vert => (
                        "Votre montre est en bonne santé".into(),
                        "Marche, beat error et amplitude sont dans les repères. Rien à faire."
                            .into(),
                        (pa.bandeaux[1].0, pa.bandeaux[1].1, pa.vert),
                        false,
                    ),
                    Voyant::Orange => (
                        "À surveiller".into(),
                        actions.join(" "),
                        (pa.bandeaux[2].0, pa.bandeaux[2].1, pa.orange),
                        false,
                    ),
                    Voyant::Rouge => (
                        "Un réglage est conseillé".into(),
                        actions.join(" "),
                        (pa.bandeaux[3].0, pa.bandeaux[3].1, pa.rouge),
                        false,
                    ),
                }
            }
        };
        egui::Frame::new()
            .fill(fond)
            .corner_radius(14)
            .inner_margin(egui::Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if attente {
                        ui.add(egui::Spinner::new().size(28.0));
                    } else {
                        let (rep, p) =
                            ui.allocate_painter(egui::vec2(32.0, 32.0), egui::Sense::hover());
                        p.circle_filled(rep.rect.center(), 16.0, pastille);
                        let signe = match d {
                            Some(Diagnostic::Verdicts(_)) if pastille == pa.vert => "✔",
                            Some(Diagnostic::Verdicts(_)) => "!",
                            _ => "…",
                        };
                        p.text(
                            rep.rect.center(),
                            egui::Align2::CENTER_CENTER,
                            signe,
                            egui::FontId::proportional(17.0),
                            pa.fond,
                        );
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(titre).size(16.0).strong().color(encre));
                        ui.add(egui::Label::new(RichText::new(detail).color(encre)).wrap());
                    });
                });
            });
    }

    /// Libellé, puis valeur alignée à droite.
    fn titre_valeur(&self, ui: &mut egui::Ui, libelle: &str, valeur: String, unite: &str) {
        ui.horizontal(|ui| {
            ui.label(doux(ui, libelle));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(doux(ui, unite).size(15.0));
                ui.label(
                    RichText::new(valeur)
                        .size(26.0)
                        .strong()
                        .color(self.couleur_valeur(ui)),
                );
            });
        });
    }

    fn phrase(ui: &mut egui::Ui, v: Option<&Verdict>) {
        if let Some(v) = v {
            ui.add(egui::Label::new(RichText::new(&v.phrase).color(pal(ui).doux)).wrap());
        }
    }

    fn carte_marche(&self, ui: &mut egui::Ui, v: Option<&Verdict>) {
        carte(ui, |ui| {
            ui.vertical_centered(|ui| {
                let i = Indicateur::Marche;
                let r = self.etat.mesure.map(|m| m.rate_s_per_day);
                let repere = v.map_or(pal(ui).repere, |v| pal(ui).voyant(v.voyant));
                let rect = cadran(ui, r, self.plage(i), &self.zone(i), repere);
                let p = ui.painter();
                let c = rect.center_top() + egui::vec2(0.0, 116.0);
                let texte = r.filter(|r| r.is_finite()).map_or_else(
                    || textes::PAS_DE_MESURE.into(),
                    |r| format!("{r:+.1}").replace('.', ","),
                );
                p.text(
                    c - egui::vec2(0.0, 40.0),
                    egui::Align2::CENTER_CENTER,
                    textes::MARCHE,
                    egui::FontId::proportional(13.0),
                    pal(ui).doux,
                );
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    texte,
                    egui::FontId::proportional(50.0),
                    self.couleur_valeur(ui),
                );
                p.text(
                    c + egui::vec2(0.0, 36.0),
                    egui::Align2::CENTER_CENTER,
                    "secondes par jour",
                    egui::FontId::proportional(14.0),
                    pal(ui).doux,
                );
                Self::phrase(ui, v);
            });
        });
    }

    fn cartes_valeurs(&mut self, ui: &mut egui::Ui, d: Option<&Diagnostic>) {
        let m = self.etat.mesure;
        let verdict = |i: Indicateur| match d {
            Some(Diagnostic::Verdicts(v)) => v.iter().find(|x| x.indicateur == i),
            _ => None,
        };
        for (i, valeur, texte, unite) in [
            (
                Indicateur::BeatError,
                m.map(|m| m.beat_error_ms.abs()),
                m.map_or(textes::PAS_DE_MESURE.into(), |m| fr(m.beat_error_ms, 1)),
                textes::UNITE_BE,
            ),
            (
                Indicateur::Amplitude,
                m.and_then(|m| m.amplitude_deg),
                m.and_then(|m| m.amplitude_deg)
                    .map_or(textes::PAS_DE_MESURE.into(), |a| format!("{a:.0}")),
                "°",
            ),
        ] {
            let v = verdict(i);
            carte(ui, |ui| {
                self.titre_valeur(ui, i.libelle(), texte, unite);
                let repere = v.map_or(pal(ui).repere, |v| pal(ui).voyant(v.voyant));
                barre(ui, valeur, self.plage(i), &self.zone(i), repere);
                Self::phrase(ui, v);
            });
        }
        carte(ui, |ui| {
            let (bph, aide) = m.map_or((textes::PAS_DE_MESURE.into(), ""), |m| {
                (
                    m.bph.to_string(),
                    if m.bph_guessed {
                        textes::DEVINE
                    } else {
                        textes::IMPOSEE
                    },
                )
            });
            self.titre_valeur(ui, textes::CADENCE, bph, textes::UNITE_BPH);
            if !aide.is_empty() {
                ui.label(doux(ui, format!("Cadence {aide}")).small());
            }
            self.reglages_cadence(ui);
        });
        ui.horizontal(|ui| {
            ui.label(doux(ui, "Position"));
            segmente(
                ui,
                &mut self.contexte.orientation,
                &[
                    (Orientation::Horizontale, "À plat"),
                    (Orientation::Verticale, "Sur la tranche"),
                ],
            );
        });
        ui.horizontal(|ui| {
            ui.label(doux(ui, "Remontage"));
            segmente(
                ui,
                &mut self.contexte.remontage,
                &[
                    (Remontage::Complet, "complet"),
                    (Remontage::Partiel, "partiel"),
                    (Remontage::Inconnu, "je ne sais pas"),
                ],
            );
        });
    }

    fn reglages_cadence(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(doux(ui, textes::P_BPH));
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
            ui.label(doux(ui, textes::P_ANGLE));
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
    }

    fn bande(&mut self, ui: &mut egui::Ui) {
        let Some(m) = self.etat.mesure.as_ref() else {
            ui.label(textes::BANDE);
            return;
        };
        let b = Bande::mesure(self.etat.frequence_analyse as f64, m.bph, m.rate_s_per_day);
        ui.horizontal(|ui| {
            ui.label(RichText::new(textes::BANDE).strong().color(pal(ui).texte));
            ui.label(doux(ui, format!("· {} ms", fr(b.largeur_ms(), 1))));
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
        let largeur = ui.available_width();
        let (rep, p) = ui.allocate_painter(egui::vec2(largeur, 240.0), egui::Sense::hover());
        let r = rep.rect;
        p.rect_filled(r, 10.0, pal(ui).papier[0]);
        let lignes = r.height() as usize;
        for (l, minute) in b.lignes_horaires(lignes) {
            let y = r.top() + l as f32;
            let c = if minute {
                pal(ui).papier[2]
            } else {
                pal(ui).papier[1]
            };
            p.line_segment(
                [egui::pos2(r.left(), y), egui::pos2(r.right(), y)],
                egui::Stroke::new(1.0_f32, c),
            );
        }
        if let Some(pente) = b.pente {
            let bleu = egui::Stroke::new(1.5_f32, pal(ui).papier[3]);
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
            p.circle_filled(pos, 1.4, pal(ui).texte);
        }
    }

    fn formes_d_onde(&self, ui: &mut egui::Ui) {
        let Some(res) = self.etat.resultat.as_ref() else {
            return;
        };
        let f = res.sample_rate as f64;
        for (nom, centre) in [(textes::TIC, res.tic), (textes::TAC, res.toc)] {
            carte(ui, |ui| {
                ui.label(RichText::new(nom).strong().color(pal(ui).texte));
                let accent = pal(ui).accent;
                let pts = fenetre_onde(&res.waveform, centre, f, 25.0, 10.0, res.waveform_max);
                Plot::new(nom)
                    .width(ui.available_width())
                    .height(96.0)
                    .allow_drag(false)
                    .allow_zoom(false)
                    .allow_scroll(false)
                    .include_y(0.0)
                    .include_y(1.0)
                    .x_axis_label("ms")
                    .show(ui, |pu| {
                        pu.line(Line::new(PlotPoints::from(pts)).color(accent))
                    });
            });
        }
    }

    /// Boutons de l'en-tête (dans une mise en page de droite à gauche).
    fn boutons_source(&mut self, ui: &mut egui::Ui) {
        {
            match &self.etat.enregistrement {
                Some((chemin, _)) => {
                    if ui.button(textes::ARRETER_ENREGISTREMENT).clicked() {
                        self.moteur.envoyer(Commande::Enregistrer(None));
                        self.chemin_wav = chemin.display().to_string();
                    }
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
            if self.etat.en_marche {
                if ui.button(textes::ARRETER).clicked() {
                    self.moteur.envoyer(Commande::Arreter);
                }
            } else if ui.button(textes::DEMARRER).clicked() {
                self.ouvrir_micro();
            }
            let mut fichier = self.source_fichier;
            if segmente(
                ui,
                &mut fichier,
                // mise en page de droite à gauche : ordre inversé à l'écran
                &[
                    (true, textes::SOURCE_FICHIER),
                    (false, textes::SOURCE_MICRO),
                ],
            ) {
                if fichier {
                    self.ouvrir_fichier = true;
                } else {
                    self.ouvrir_micro();
                }
            }
        }
    }

    fn panneau_fichier(&mut self, ui: &mut egui::Ui) {
        let ouvrir = std::mem::take(&mut self.ouvrir_fichier);
        egui::CollapsingHeader::new(textes::SOURCE_FICHIER)
            .open(ouvrir.then_some(true))
            .show(ui, |ui| {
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
                            .filter(|p| {
                                p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav"))
                            })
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
                ui.colored_label(pal(ui).orange, t);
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
                    bouton_principal(ui, "Enregistrer cette mesure dans la fiche"),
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
        self.entete(ui);
        self.panneau_fichier(ui);
        self.bandeau_calibration(ui);
        let d = self.diagnostic();
        self.bandeau_verdict(ui, d.as_ref());
        self.enregistrer_mesure(ui);
        let marche = match &d {
            Some(Diagnostic::Verdicts(v)) => v.iter().find(|x| x.indicateur == Indicateur::Marche),
            _ => None,
        };
        ui.columns(2, |c| {
            self.carte_marche(&mut c[0], marche);
            self.cartes_valeurs(&mut c[1], d.as_ref());
        });
        // côte à côte si la place suffit, sinon l'un sous l'autre
        let large = ui.available_width() > 760.0;
        let sens = if large {
            egui::Layout::left_to_right(egui::Align::Min)
        } else {
            egui::Layout::top_down(egui::Align::Min)
        };
        ui.with_layout(sens, |ui| {
            let l = if large {
                ui.available_width() - 316.0
            } else {
                ui.available_width()
            };
            ui.allocate_ui(egui::vec2(l, 0.0), |ui| {
                carte(ui, |ui| {
                    self.bande(ui);
                    ui.add(egui::Label::new(doux(ui, textes::LEGENDE_BANDE).small()).wrap());
                });
            });
            ui.vertical(|ui| self.formes_d_onde(ui));
        });
    }
}
