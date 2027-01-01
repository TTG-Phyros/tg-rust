// SPDX-License-Identifier: GPL-2.0-only
//! Vues « Montre à mesurer » : liste des montres, fiche, mesure guidée, historique, graphe, exports CSV, PDF et image.

use super::composants::{bouton_principal, carte, doux, entree_nav, pal, valeurs};
use super::mesure::{barres_signal, fr};
use super::parametres::{champ_angle, choix_calibre};
use super::{textes, unix_maintenant, App, Vue};
use crate::assistant::{etape_mesure, verifier_ecoute, EtapeMesure, CONSEILS_PLACEMENT};
use crate::logique::diagnostic::Diagnostic;
use crate::logique::export::{date_texte, ecrire_csv, ecrire_rapport_pdf};
use crate::logique::historique::{Mode as ModeSession, Montre, Session};
use crate::logique::positions::{EtatSequence, Position};
use crate::parametres::Parametres;
use eframe::egui::{self, RichText};
use eframe::icon_data::IconDataExt as _;
use egui_plot::{Line, Plot, PlotPoints, Points};
use tg_core::bph::PRESET_BPH;

/// Cadence et angle de levée en clair.
fn resume_reglages(p: &Parametres) -> String {
    let cadence = p
        .bph
        .map_or("cadence automatique".into(), |b| format!("{b} bph"));
    format!(
        "{cadence}, angle de levée {}°",
        p.angle_levee.to_string().replace('.', ",")
    )
}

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
    valeurs(
        ui,
        [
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
        ],
    );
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

    /// Montres enregistrées, dans la barre latérale : un clic règle
    /// l'application pour la montre.
    pub(super) fn montres_laterales(&mut self, ui: &mut egui::Ui) {
        let montres = self.montres().unwrap_or_default();
        let mut ajouter = false;
        ui.horizontal(|ui| {
            // réserve la place du bouton « + »
            let titre = egui::vec2(ui.available_width() - 40.0, 36.0);
            ui.allocate_ui_with_layout(titre, egui::Layout::top_down(egui::Align::Min), |ui| {
                if entree_nav(ui, self.vue == Vue::Montres, textes::VUE_MONTRES) {
                    self.vue = Vue::Montres;
                }
            });
            let bouton = ui.small_button("+");
            ajouter = bouton.on_hover_text(textes::AJOUTER_MONTRE).clicked();
        });
        let mut choix = None;
        egui::ScrollArea::vertical()
            .id_salt("montres")
            .min_scrolled_height(0.0)
            .show(ui, |ui| {
                // en retrait : les montres dépendent de l'entrée du dessus
                ui.indent("montres", |ui| {
                    for m in &montres {
                        if entree_nav(ui, self.params.montre == Some(m.id), &m.nom) {
                            choix = Some(m.id);
                        }
                    }
                });
            });
        if let Some(id) = choix {
            self.choisir_montre(id);
        }
        if ajouter {
            self.nouvelle_fiche();
        }
    }

    fn nouvelle_fiche(&mut self) {
        self.fiche = Some(Montre::default());
        self.vue = Vue::Montre;
    }

    /// Réglages de l'application une fois la montre `m` choisie.
    fn reglages_pour(&self, m: &Montre) -> Parametres {
        let mut p = self.params.clone();
        p.choisir_montre(m, &self.calibres);
        p
    }

    /// Choisit la montre à mesurer, applique ses réglages et ouvre sa page.
    fn choisir_montre(&mut self, id: i64) {
        let Some(m) = self
            .historique
            .as_ref()
            .and_then(|h| h.montre(id).ok().flatten())
        else {
            return;
        };
        if self.reglages_pour(&m) == self.params {
            // déjà réglé : la mesure en cours continue
            self.fiche = None;
            self.vue = Vue::Montre;
            return;
        }
        let test_en_cours = self.sequence.as_ref().is_some_and(|s| {
            matches!(
                s.etat(),
                EtatSequence::Stabilisation { .. } | EtatSequence::Mesure { .. }
            )
        });
        if test_en_cours {
            self.message = Some((
                "Terminez ou annulez le test multi-positions avant de changer de montre.".into(),
                true,
            ));
            return;
        }
        for p in [&mut self.params, &mut self.edition] {
            p.choisir_montre(&m, &self.calibres);
        }
        self.reinitialiser_stabilite();
        self.fiche = None;
        self.vue = Vue::Montre;
        let r = self.params.enregistrer(&self.chemins.parametres);
        self.message = r.err().map(|e| (e.to_string(), true));
    }

    /// Saisie d'une nouvelle fiche ou modification d'une fiche existante.
    fn formulaire_montre(&mut self, ui: &mut egui::Ui) {
        let Some(mut f) = self.fiche.take() else {
            return;
        };
        let (mut enregistrer, mut annuler) = (false, false);
        carte(ui, |ui| {
            let titre = if f.id == 0 {
                "Nouvelle montre"
            } else {
                "Modifier la fiche"
            };
            ui.label(RichText::new(titre).size(16.0).strong());
            ui.label(doux(ui, "Ces réglages seront appliqués à chaque fois que vous choisirez cette montre. Si vous ne connaissez pas le calibre, laissez les valeurs proposées."));
            egui::Grid::new("fiche").num_columns(2).show(ui, |ui| {
                ui.label("Nom");
                ui.add(
                    egui::TextEdit::singleline(&mut f.nom)
                        .hint_text("ex. Montre de papa")
                        .desired_width(240.0),
                );
                ui.end_row();

                ui.label(textes::P_CALIBRE);
                ui.horizontal(|ui| {
                    let mut nom = f.calibre.take().unwrap_or_default();
                    ui.add(
                        egui::TextEdit::singleline(&mut nom)
                            .hint_text("facultatif")
                            .desired_width(160.0),
                    );
                    let connu = self.calibres.trouver(&nom).map(|c| c.nom.as_str());
                    match choix_calibre(ui, &self.calibres, &mut self.recherche, connu) {
                        Some(Some(c)) => {
                            // le calibre choisi apporte ses propres valeurs
                            nom.clone_from(&c.nom);
                            f.bph = None;
                            f.angle_levee = None;
                        }
                        Some(None) => nom.clear(),
                        None => {}
                    }
                    f.calibre = (!nom.trim().is_empty()).then_some(nom);
                });
                ui.end_row();

                // ce que donnerait la fiche sans réglage propre à la montre
                let mut defaut = Parametres::default();
                let sans_reglage = Montre {
                    bph: None,
                    angle_levee: None,
                    ..f.clone()
                };
                defaut.choisir_montre(&sans_reglage, &self.calibres);
                ui.label(textes::P_BPH);
                let auto = defaut
                    .bph
                    .map_or(textes::P_BPH_AUTO.into(), |b| format!("{b} (calibre)"));
                egui::ComboBox::from_id_salt("bph_fiche")
                    .selected_text(f.bph.map_or(auto.clone(), |b| b.to_string()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut f.bph, None, auto);
                        for b in PRESET_BPH {
                            ui.selectable_value(&mut f.bph, Some(b), b.to_string());
                        }
                    });
                ui.end_row();

                ui.label(textes::P_ANGLE);
                ui.horizontal(|ui| {
                    let mut angle = f.angle_levee.unwrap_or(defaut.angle_levee);
                    champ_angle(ui, &mut angle, &self.calibres, defaut.calibre.as_deref());
                    f.angle_levee = (angle != defaut.angle_levee).then_some(angle);
                });
                ui.end_row();
            });
            ui.horizontal(|ui| {
                enregistrer = ui
                    .add_enabled(
                        !f.nom.trim().is_empty(),
                        bouton_principal(ui, "Enregistrer et utiliser ces réglages"),
                    )
                    .clicked();
                annuler = ui.button("Annuler").clicked();
            });
        });
        if annuler {
            return;
        }
        if enregistrer {
            if let Some(h) = self.historique.as_ref() {
                f.nom = f.nom.trim().to_string();
                f.calibre = f.calibre.map(|c| c.trim().to_string());
                let r = if f.id == 0 {
                    f.creee_le = unix_maintenant();
                    h.ajouter_montre(&f)
                } else {
                    h.modifier_montre(&f).map(|()| f.id)
                };
                match r {
                    Ok(id) => return self.choisir_montre(id),
                    Err(e) => self.message = Some((e.to_string(), true)),
                }
            }
        }
        self.fiche = Some(f);
    }

    /// Mesure guidée : seule l'étape en cours est affichée ; elle suit le
    /// signal et la stabilité de la mesure.
    fn guide_mesure(&mut self, ui: &mut egui::Ui, montre: &Montre, regles: bool) {
        let d = self.diagnostic();
        let stable = matches!(d, Some(Diagnostic::Verdicts(_))) && !self.etat.perime;
        let c = self.contexte_assistant();
        let etape = etape_mesure(regles, c.signal, stable);
        let titre = |ui: &mut egui::Ui, t: &str| {
            ui.label(RichText::new(t).size(20.0).strong().color(pal(ui).texte));
        };
        let attente = match &d {
            Some(Diagnostic::EnAttente { raison }) => raison,
            _ => "Écoute en cours…",
        };
        match etape {
            EtapeMesure::Regler => {
                titre(ui, "Les réglages ont changé");
                ui.label("Ils ne correspondent plus à cette montre.");
                let b = bouton_principal(ui, "Rétablir ses réglages");
                if ui.add(b).clicked() {
                    self.choisir_montre(montre.id);
                }
            }
            EtapeMesure::Resultat => {
                self.bandeau_verdict(ui, d.as_ref());
                if let Some(m) = self.etat.mesure {
                    ui.add_space(8.0);
                    let marche = format!("{:+.1} s/j", m.rate_s_per_day).replace('.', ",");
                    valeurs(
                        ui,
                        [
                            (textes::MARCHE, marche),
                            ("Beat error", format!("{} ms", fr(m.beat_error_ms, 1))),
                            (
                                "Amplitude",
                                m.amplitude_deg
                                    .map_or(textes::PAS_DE_MESURE.into(), |a| format!("{a:.0}°")),
                            ),
                        ],
                    );
                    ui.add_space(8.0);
                }
                self.choix_position(ui);
                self.enregistrer_mesure(ui);
            }
            _ if !self.etat.en_marche => {
                titre(ui, "L'écoute est arrêtée");
                if ui.add(bouton_principal(ui, textes::DEMARRER)).clicked() {
                    self.ouvrir_micro();
                }
            }
            EtapeMesure::Poser => {
                titre(ui, "Posez la montre contre le micro");
                ui.horizontal(|ui| {
                    barres_signal(ui, c.signal);
                    ui.label(verifier_ecoute(&c).err().unwrap_or(attente));
                });
                ui.collapsing("Besoin d'aide ?", |ui| {
                    for t in CONSEILS_PLACEMENT {
                        ui.label(format!("• {t}"));
                    }
                    if let Some(b) = self.params.bph {
                        ui.label(format!("• Si le tic-tac n'est jamais reconnu, la cadence de la fiche ({b} bph) n'est peut-être pas la bonne."));
                    }
                });
            }
            EtapeMesure::Stabiliser => {
                titre(ui, "Ne touchez plus la montre");
                ui.horizontal(|ui| {
                    barres_signal(ui, c.signal);
                    ui.label(attente);
                });
            }
        }
    }

    /// Toutes les montres enregistrées, avec leur dernière mesure.
    pub(super) fn vue_montres(&mut self, ui: &mut egui::Ui) {
        ui.heading(textes::VUE_MONTRES);
        let Some(h) = self.historique.as_ref() else {
            ui.label("Historique indisponible (base de données illisible).");
            return;
        };
        let montres = h.lister_montres().unwrap_or_default();
        if montres.is_empty() {
            ui.label("Ajoutez votre montre : l'application retient ses réglages, vous guide dans la mesure et garde l'historique des résultats.");
        }
        let mut choix = None;
        for m in &montres {
            carte(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        // réserve la place du bouton
                        ui.set_width(ui.available_width() - 110.0);
                        ui.label(RichText::new(&m.nom).size(16.0).strong());
                        ui.label(doux(
                            ui,
                            format!(
                                "Calibre : {} — {}",
                                m.calibre.as_deref().unwrap_or("inconnu"),
                                resume_reglages(&self.reglages_pour(m))
                            ),
                        ));
                        let serie = h.serie_marche(m.id).unwrap_or_default();
                        ui.label(serie.last().map_or("Pas encore mesurée".into(), |(d, r)| {
                            format!("Dernière mesure : {} s/j, le {}", fr(*r, 1), date_texte(*d))
                        }));
                    });
                    if ui.add(bouton_principal(ui, "Mesurer")).clicked() {
                        choix = Some(m.id);
                    }
                });
            });
        }
        if ui.button(textes::AJOUTER_MONTRE).clicked() {
            self.nouvelle_fiche();
        }
        if let Some(id) = choix {
            self.choisir_montre(id);
        }
    }

    /// Page de la montre choisie, ou saisie de sa fiche.
    pub(super) fn vue_montre(&mut self, ui: &mut egui::Ui) {
        if self.fiche.is_some() && self.historique.is_some() {
            self.formulaire_montre(ui);
            return;
        }
        let Some(montre) = self.montre_choisie() else {
            // plus de montre choisie (suppression, saisie annulée)
            self.vue = Vue::Montres;
            return self.vue_montres(ui);
        };
        let Some(h) = self.historique.as_ref() else {
            return;
        };
        let sessions = h.sessions(montre.id).unwrap_or_default();
        let attendus = self.reglages_pour(&montre);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&montre.nom)
                    .size(26.0)
                    .strong()
                    .color(pal(ui).texte),
            );
            ui.menu_button("Options", |ui| self.options_montre(ui, &montre, &sessions));
        });
        let calibre = montre.calibre.iter().map(|c| format!("{c} — "));
        ui.label(doux(
            ui,
            calibre.collect::<String>() + &resume_reglages(&attendus),
        ));
        ui.add_space(8.0);
        let regles = attendus == self.params;
        carte(ui, |ui| self.guide_mesure(ui, &montre, regles));
        if !sessions.is_empty() {
            ui.add_space(8.0);
            egui::CollapsingHeader::new(format!("Historique ({})", sessions.len()))
                .id_salt("historique")
                .show(ui, |ui| self.historique_montre(ui, &montre, &sessions));
        }
        self.fenetre_image(ui.ctx());
    }

    /// Menu « Options » de la page d'une montre.
    fn options_montre(&mut self, ui: &mut egui::Ui, montre: &Montre, sessions: &[Session]) {
        if ui.button("Modifier la fiche").clicked() {
            self.fiche = Some(montre.clone());
            ui.close_menu();
        }
        if !sessions.is_empty() {
            let dossier = self.dossier_exports();
            let base = nom_fichier(montre);
            if ui.button("Exporter en CSV (tableur)").clicked() {
                let chemin = dossier.join(format!("{base}.csv"));
                let r = std::fs::create_dir_all(&dossier)
                    .and_then(|_| ecrire_csv(&chemin, montre, sessions));
                self.message = Some(match r {
                    Ok(()) => (format!("Exporté : {}", chemin.display()), false),
                    Err(e) => (e.to_string(), true),
                });
                ui.close_menu();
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
                    ecrire_rapport_pdf(&chemin, montre, sessions, pos.as_ref(), unix_maintenant())
                });
                self.message = Some(match r {
                    Ok(()) => (format!("Rapport créé : {}", chemin.display()), false),
                    Err(e) => (e.to_string(), true),
                });
                ui.close_menu();
            }
        }
        // le sous-menu sert de confirmation
        ui.menu_button("Supprimer la montre", |ui| {
            if ui.button("Oui, avec tout son historique").clicked() {
                self.supprimer_montre(montre.id);
                ui.close_menu();
            }
        });
    }

    fn supprimer_montre(&mut self, id: i64) {
        if let Some(Err(e)) = self.historique.as_ref().map(|h| h.supprimer_montre(id)) {
            self.message = Some((e.to_string(), true));
            return;
        }
        self.params.montre = None;
        self.edition.montre = None;
        let r = self.params.enregistrer(&self.chemins.parametres);
        self.message = r.err().map(|e| (e.to_string(), true));
    }

    /// Évolution de la marche et mesures enregistrées, la plus récente en haut.
    fn historique_montre(&mut self, ui: &mut egui::Ui, montre: &Montre, sessions: &[Session]) {
        if sessions.len() >= 2 {
            let t0 = sessions[0].date;
            let pts: Vec<[f64; 2]> = sessions
                .iter()
                .map(|s| [(s.date - t0) as f64 / 86400.0, s.marche])
                .collect();
            Plot::new("evolution")
                .height(160.0)
                .x_axis_label("jours depuis la première mesure")
                .y_axis_label("marche (s/j)")
                .show(ui, |pu| {
                    pu.line(Line::new(PlotPoints::from(pts.clone())));
                    pu.points(Points::new(PlotPoints::from(pts)).radius(3.0_f32));
                });
        }
        let mut a_supprimer = None;
        egui::Grid::new("sessions")
            .striped(true)
            .spacing([24.0, 8.0])
            .show(ui, |ui| {
                for t in ["Date", "Position", "Marche", "Beat error", "Amplitude", ""] {
                    ui.label(RichText::new(t).strong());
                }
                ui.end_row();
                for s in sessions.iter().rev() {
                    ui.label(date_texte(s.date));
                    match s.mode {
                        ModeSession::Simple => ui.label(s.position.as_deref().unwrap_or_default()),
                        ModeSession::Multipositions => ui
                            .label("6 positions")
                            .on_hover_text(s.details.as_deref().unwrap_or_default()),
                    };
                    ui.label(format!("{} s/j", fr(s.marche, 1)));
                    ui.label(format!("{} ms", fr(s.beat_error, 1)));
                    ui.label(
                        s.amplitude
                            .map_or_else(|| textes::PAS_DE_MESURE.into(), |a| format!("{a:.0}°")),
                    );
                    ui.menu_button("…", |ui| {
                        if ui.button("Image à partager").clicked() {
                            self.image = Some((montre.clone(), s.clone()));
                            ui.close_menu();
                        }
                        if ui.button("Supprimer cette mesure").clicked() {
                            a_supprimer = Some(s.id);
                            ui.close_menu();
                        }
                    });
                    ui.end_row();
                }
            });
        if let (Some(id), Some(h)) = (a_supprimer, self.historique.as_ref()) {
            if let Err(e) = h.supprimer_session(id) {
                self.message = Some((e.to_string(), true));
            }
        }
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
