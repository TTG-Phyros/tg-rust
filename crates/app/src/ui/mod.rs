// SPDX-License-Identifier: GPL-2.0-only
//! Interface egui. La logique est dans les modules testés du crate ; ce
//! module ne fait que l'afficher et transmettre les actions.

mod assistant;
mod calibration;
mod composants;
mod mesure;
mod montres;
mod parametres;
mod positions;
mod textes;

use crate::assistant::Assistant;
use crate::logique::calibres::BaseCalibres;
use crate::logique::diagnostic::{Seuils, Stabilite};
use crate::logique::historique::{Historique, Montre, Session};
use crate::logique::positions::Sequence;
use crate::moteur::{Commande, Etat, Mode, Moteur, Source};
use crate::ntp::ParametresNtp;
use crate::parametres::{Chemins, Parametres, Theme};
use eframe::egui;
use tg_audio::{list_input_devices, CaptureConfig, DeviceInfo};
use tg_calib::CalibrationStore;

/// Logo de l'application (PNG 256 × 256, produit par `assets/logo.py`).
const LOGO: &[u8] = include_bytes!("../../assets/logo.png");

/// Logo décodé ; `None` si le PNG est illisible (l'app s'en passe).
fn logo() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(LOGO).ok()
}

/// Vues principales.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vue {
    /// Mesure en direct.
    Mesure,
    /// Test multi-positions.
    Positions,
    /// Toutes les montres enregistrées.
    Montres,
    /// Montre choisie : fiche, mesure guidée et historique.
    Montre,
    /// Calibration de la carte son.
    Calibration,
    /// Paramètres.
    Parametres,
}

/// Instant présent, en secondes Unix.
pub fn unix_maintenant() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// État de l'application.
pub struct App {
    moteur: Moteur,
    chemins: Chemins,
    params: Parametres,
    edition: Parametres,
    store: CalibrationStore,
    calibres: BaseCalibres,
    /// Seuils et suivi de stabilité du diagnostic (absents si les seuils
    /// sont illisibles).
    diag: Option<(Seuils, Stabilite)>,
    contexte: crate::logique::diagnostic::Contexte,
    historique: Option<Historique>,
    peripheriques: Vec<DeviceInfo>,
    vue: Vue,
    mode: Mode,
    etat: Etat,
    source_fichier: bool,
    centrage: f64,
    message: Option<(String, bool)>,
    assistant: Option<Assistant>,
    chemin_wav: String,
    /// Déplie une fois le panneau « Fichier WAV ».
    ouvrir_fichier: bool,
    vitesse: f64,
    recherche: String,
    derniere_mesure_t: f64,
    sequence: Option<Sequence>,
    pos_instant: f64,
    pos_horodatage: u64,
    /// Angle de levée réglé au début du test multi-positions.
    positions_angle: f64,
    /// Montre dans la fiche de laquelle le test multi-positions a été enregistré.
    positions_montre: Option<i64>,
    /// Fiche en cours de saisie (`id` nul : nouvelle montre).
    fiche: Option<Montre>,
    /// Mesure montrée dans la fenêtre « Image à partager ».
    image: Option<(Montre, Session)>,
    reglages_envoyes: Option<tg_core::results::Settings>,
    /// Micro et fréquence pour lesquels la calibration en veille a été demandée.
    veille_ntp: Option<(String, u32)>,
    ntp_enregistre: Option<i64>,
    /// Logo affiché en tête de la barre latérale.
    logo: Option<egui::TextureHandle>,
}

impl App {
    /// Crée l'application : charge les fichiers et ouvre le micro choisi.
    pub fn new(cc: &eframe::CreationContext<'_>, demarrage: Demarrage) -> Self {
        let ctx = cc.egui_ctx.clone();
        let moteur = Moteur::lancer(Box::new(move || ctx.request_repaint()));
        let chemins = Chemins::standard();
        let mut erreurs = Vec::new();
        let params = Parametres::charger(&chemins.parametres).unwrap_or_else(|e| {
            erreurs.push(format!("{e} {}", mettre_de_cote(&chemins.parametres)));
            Parametres::default()
        });
        composants::appliquer_theme(&cc.egui_ctx, params.theme);
        let store = match CalibrationStore::load(&chemins.calibrations) {
            Ok(s) => s,
            Err(tg_calib::CalibError::StoreNotFound(_)) => CalibrationStore::default(),
            Err(e) => {
                erreurs.push(format!("{e} {}", mettre_de_cote(&chemins.calibrations)));
                CalibrationStore::default()
            }
        };
        let calibres = BaseCalibres::avec_surcharge(
            Some(chemins.calibres_utilisateur.as_path()).filter(|c| c.exists()),
        )
        .or_else(|e| {
            erreurs.push(e.to_string());
            BaseCalibres::integree()
        })
        .unwrap_or_default();
        let seuils = Seuils::charger(params.fichier_seuils.as_deref())
            .or_else(|e| {
                erreurs.push(e.to_string());
                Seuils::charger(None)
            })
            .ok();
        if let Some(d) = chemins.historique.parent() {
            if let Err(e) = std::fs::create_dir_all(d) {
                erreurs.push(e.to_string());
            }
        }
        let historique = match Historique::ouvrir(&chemins.historique) {
            Ok(h) => Some(h),
            Err(e) => {
                erreurs.push(e.to_string());
                None
            }
        };
        let diag = seuils.map(|s| {
            let st = Stabilite::nouvelle(&s);
            (s, st)
        });
        let assistant = (!params.assistant_termine && demarrage.wav.is_none())
            .then(|| Assistant::depuis(&params));
        let mut app = App {
            moteur,
            edition: params.clone(),
            params,
            chemins,
            store,
            calibres,
            diag,
            contexte: Default::default(),
            historique,
            peripheriques: list_input_devices().unwrap_or_default(),
            vue: Vue::Mesure,
            mode: Mode::Mesure,
            etat: Etat::default(),
            source_fichier: false,
            centrage: 0.0,
            message: (!erreurs.is_empty()).then(|| (erreurs.join("\n"), true)),
            assistant,
            chemin_wav: String::new(),
            ouvrir_fichier: false,
            vitesse: 1.0,
            recherche: String::new(),
            derniere_mesure_t: 0.0,
            sequence: None,
            pos_instant: tg_core::clock::mono_now_s(),
            pos_horodatage: 0,
            positions_angle: 0.0,
            positions_montre: None,
            fiche: None,
            image: None,
            reglages_envoyes: None,
            veille_ntp: None,
            ntp_enregistre: None,
            logo: logo().map(|i| {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [i.width as usize, i.height as usize],
                    &i.rgba,
                );
                // mipmaps : le logo est réduit de 256 à 28 px
                let options = egui::TextureOptions {
                    mipmap_mode: Some(egui::TextureFilter::Linear),
                    ..egui::TextureOptions::LINEAR
                };
                cc.egui_ctx.load_texture("logo", image, options)
            }),
        };
        if let Some(v) = demarrage.vue {
            app.vue = v;
        }
        match demarrage.wav {
            Some(w) => {
                app.chemin_wav = w.display().to_string();
                app.relire(w);
            }
            None => app.ouvrir_micro(),
        }
        app
    }

    fn reinitialiser_stabilite(&mut self) {
        if let Some((_, st)) = self.diag.as_mut() {
            st.reinitialiser();
        }
    }

    fn ouvrir_micro(&mut self) {
        self.source_fichier = false;
        self.reinitialiser_stabilite();
        self.moteur
            .envoyer(Commande::Demarrer(Source::Micro(CaptureConfig {
                device: self.params.peripherique.clone(),
                sample_rate: self.params.frequence,
            })));
        self.veille_ntp = None;
    }

    /// Paramètres de calibration NTP tirés des paramètres de l'appli.
    pub(crate) fn params_ntp(&self) -> ParametresNtp {
        ParametresNtp {
            serveurs: self.params.serveurs_ntp.clone(),
            cible_s_j: self.params.cible_ntp_s_j,
            intervalle_s: self.params.intervalle_salves_s,
            duree_max_s: self.params.duree_max_ntp_s,
        }
    }

    fn relire(&mut self, chemin: std::path::PathBuf) {
        self.source_fichier = true;
        self.veille_ntp = None;
        self.reinitialiser_stabilite();
        self.moteur.envoyer(Commande::Demarrer(Source::Fichier {
            chemin,
            vitesse: self.vitesse,
        }));
    }

    /// Calibration de la carte son en cours d'usage (ppm), si le micro est
    /// calibré.
    fn calibration_active(&self) -> Option<&tg_calib::CalibrationRecord> {
        if self.source_fichier {
            return None;
        }
        let nom = self.etat.source.as_deref()?;
        self.store.get(nom, self.etat.frequence)
    }

    /// Vrai si le micro ouvert n'a pas de calibration valable (absente ou
    /// trop ancienne) et qu'aucune correction manuelle ne la remplace.
    fn calibration_a_faire(&self) -> bool {
        !self.source_fichier
            && self.params.cal_manuelle_ppm.is_none()
            && self.etat.source.is_some()
            && self.calibration_active().is_none_or(|r| {
                tg_calib::CalibrationStore::needs_recalibration(
                    r,
                    unix_maintenant(),
                    self.params.age_max_calibration_jours,
                )
            })
    }

    /// Lance la calibration en veille une fois par micro ouvert, seulement
    /// s'il faut calibrer.
    fn preparer_ntp(&mut self) {
        let cle = self.etat.source.clone().map(|s| (s, self.etat.frequence));
        if self.calibration_a_faire() && self.veille_ntp != cle {
            self.moteur
                .envoyer(Commande::PreparerNtp(self.params_ntp()));
            self.veille_ntp = cle;
        }
    }

    fn reglages(&self) -> tg_core::results::Settings {
        let mut r = self
            .params
            .reglages(self.calibration_active().map_or(0.0, |r| r.ppm));
        if self.assistant.is_some() {
            // l'assistant doit montrer la cadence réellement détectée
            r.bph = None;
        }
        r
    }

    fn enregistrer_store(&mut self) {
        if let Err(e) = self.store.save(&self.chemins.calibrations) {
            self.message = Some((e.to_string(), true));
        }
    }

    fn enregistrer_params(&mut self) {
        match self.params.enregistrer(&self.chemins.parametres) {
            Ok(()) => self.message = Some((textes::P_ENREGISTRES.into(), false)),
            Err(e) => self.message = Some((e.to_string(), true)),
        }
    }

    fn barre_laterale(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("navigation")
            .resizable(false)
            .exact_width(210.0)
            .frame(
                egui::Frame::new()
                    .fill(composants::pal_ctx(ctx).lateral)
                    .inner_margin(egui::Margin::symmetric(12, 18)),
            )
            .show(ctx, |ui| {
                // serré : la liste des montres garde de la place dans une petite fenêtre
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::TopBottomPanel::bottom("source")
                    .frame(egui::Frame::new())
                    .show_separator_line(false)
                    .show_inside(ui, |ui| {
                        if composants::entree_nav(ui, false, textes::ASSISTANT) {
                            self.assistant = Some(Assistant::depuis(&self.params));
                        }
                        if composants::entree_nav(
                            ui,
                            self.vue == Vue::Parametres,
                            textes::VUE_PARAMETRES,
                        ) {
                            self.vue = Vue::Parametres;
                        }
                        ui.add_space(4.0);
                        ui.label(composants::doux(ui, "Thème").small());
                        let mut theme = self.params.theme;
                        // marges réduites : avec le padding par défaut (12), le sélecteur
                        // dépasse la largeur de la barre et élargit tout le bloc du bas
                        ui.spacing_mut().button_padding.x = 8.0;
                        if composants::segmente(
                            ui,
                            &mut theme,
                            &[
                                (Theme::Systeme, "Auto"),
                                (Theme::Clair, "Clair"),
                                (Theme::Sombre, "Sombre"),
                            ],
                        ) {
                            self.changer_theme(ui.ctx(), theme);
                        }
                        ui.add_space(4.0);
                        let ppm = self.calibration_active().map(|r| r.ppm);
                        if carte_source(ui, &self.etat, ppm) {
                            self.vue = Vue::Calibration;
                        }
                    });
                ui.horizontal(|ui| {
                    if let Some(t) = &self.logo {
                        ui.add(egui::Image::new((t.id(), egui::vec2(28.0, 28.0))));
                    }
                    ui.label(
                        egui::RichText::new("tg-rust")
                            .size(18.0)
                            .strong()
                            .color(composants::pal(ui).texte),
                    );
                });
                ui.add_space(10.0);
                for (v, t) in [
                    (Vue::Mesure, textes::VUE_MESURE),
                    (Vue::Positions, textes::VUE_POSITIONS),
                    (Vue::Calibration, textes::VUE_CALIBRATION),
                ] {
                    if composants::entree_nav(ui, self.vue == v, t) {
                        self.vue = v;
                    }
                }
                self.montres_laterales(ui);
            });
    }

    /// Applique et enregistre le thème, sans message en cas de succès.
    fn changer_theme(&mut self, ctx: &egui::Context, theme: Theme) {
        self.params.theme = theme;
        self.edition.theme = theme;
        composants::choisir_theme(ctx, theme);
        if let Err(e) = self.params.enregistrer(&self.chemins.parametres) {
            self.message = Some((e.to_string(), true));
        }
    }

    fn bandeau_message(&mut self, ui: &mut egui::Ui) {
        let mut fermer = false;
        if let Some((m, erreur)) = &self.message {
            let c = if *erreur {
                composants::pal(ui).rouge
            } else {
                composants::pal(ui).vert
            };
            ui.horizontal(|ui| {
                ui.colored_label(c, m);
                fermer = ui.small_button("✖").clicked();
            });
        }
        if let Some(e) = &self.etat.erreur {
            ui.colored_label(composants::pal(ui).rouge, e);
        }
        if fermer {
            self.message = None;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.etat = self.moteur.etat();
        let depose = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.path.clone()));
        if let Some(chemin) = depose {
            self.chemin_wav = chemin.display().to_string();
            self.relire(chemin);
        }
        let r = self.reglages();
        if self.reglages_envoyes != Some(r) {
            self.moteur.envoyer(Commande::Reglages(r));
            self.reglages_envoyes = Some(r);
        }
        self.moteur.envoyer(Commande::Mode(self.mode));
        self.preparer_ntp();
        self.suivre_stabilite();
        self.suivre_positions();
        self.suivre_ntp();
        self.barre_laterale(ctx);
        let marges = egui::Frame::new()
            .fill(composants::pal_ctx(ctx).fond)
            .inner_margin(egui::Margin::symmetric(32, 24));
        egui::CentralPanel::default().frame(marges).show(ctx, |ui| {
            self.bandeau_message(ui);
            egui::ScrollArea::vertical().show(ui, |ui| match self.vue {
                Vue::Mesure => self.vue_mesure(ui),
                Vue::Positions => self.vue_positions(ui),
                Vue::Montres => self.vue_montres(ui),
                Vue::Montre => self.vue_montre(ui),
                Vue::Calibration => self.vue_calibration(ui),
                Vue::Parametres => self.vue_parametres(ui),
            });
        });
        self.fenetre_assistant(ctx);
    }
}

/// Carte du bas de la barre latérale : source, signal, calibration, incident.
/// Toujours cinq lignes, tronquées si besoin (texte entier au survol), pour que
/// sa taille ne change pas. Renvoie vrai si « non calibrée » est cliqué.
fn carte_source(ui: &mut egui::Ui, etat: &Etat, calibration_ppm: Option<f64>) -> bool {
    let p = composants::pal(ui);
    egui::Frame::new()
        .fill(p.fond)
        .stroke(egui::Stroke::new(1.0_f32, p.bordure))
        .corner_radius(10)
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            let src = etat.source.as_deref().unwrap_or("aucune source");
            ui.horizontal(|ui| {
                // réserve la place des barres de signal (44 px) avant de tronquer le nom
                let reste = ui.available_width() - 44.0 - ui.spacing().item_spacing.x;
                ui.scope(|ui| {
                    ui.set_max_width(reste.max(0.0));
                    ui.add(egui::Label::new(egui::RichText::new(src).strong()).truncate());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    mesure::barres_signal(ui, etat.signal);
                });
            });
            let ligne = |ui: &mut egui::Ui, t: egui::RichText| {
                ui.add(egui::Label::new(t.small()).truncate());
            };
            let mut niveau = format!("{} Hz", etat.frequence);
            if let Some(n) = &etat.niveau {
                niveau += &format!(" · crête {:.0} dBFS", n.peak_dbfs);
            }
            ligne(ui, composants::doux(ui, niveau));
            ligne(ui, composants::doux(ui, textes::qualite(etat.qualite)));
            let mut calibrer = false;
            match calibration_ppm {
                Some(ppm) => {
                    let t = format!("{} : {ppm:+.2} ppm", textes::CALIBRE_AVEC).replace('.', ",");
                    ligne(ui, composants::doux(ui, t));
                }
                None => {
                    let lien = egui::RichText::new("Carte son non calibrée ›")
                        .small()
                        .strong()
                        .color(p.orange);
                    calibrer = ui.link(lien).clicked();
                }
            }
            ligne(
                ui,
                match etat.incidents.last() {
                    Some(i) => egui::RichText::new(i).color(p.orange),
                    None => composants::doux(ui, textes::AUCUN_INCIDENT),
                },
            );
            calibrer
        })
        .inner
}

/// Renomme un fichier illisible en `.bak` pour qu'une sauvegarde ne
/// l'écrase pas ; renvoie le texte à ajouter au message d'erreur.
fn mettre_de_cote(chemin: &std::path::Path) -> String {
    let bak = chemin.with_extension("toml.bak");
    match std::fs::rename(chemin, &bak) {
        Ok(()) => format!("(copie conservée : {})", bak.display()),
        Err(_) => String::new(),
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // une calibration NTP qui a abouti juste avant la fermeture est
        // enregistrée même si l'interface ne s'est pas redessinée
        self.etat = self.moteur.etat();
        self.suivre_ntp();
    }
}

/// Options de démarrage (ligne de commande).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Demarrage {
    /// Fichier WAV à relire au lieu d'ouvrir le micro.
    pub wav: Option<std::path::PathBuf>,
    /// Vue affichée au démarrage.
    pub vue: Option<Vue>,
}

impl Demarrage {
    /// Lit `[FICHIER.wav] [--vue mesure|positions|montres|calibration|parametres]`.
    pub fn depuis_arguments(args: impl IntoIterator<Item = String>) -> Self {
        let mut d = Demarrage::default();
        let mut it = args.into_iter();
        while let Some(a) = it.next() {
            if a == "--vue" {
                d.vue = match it.next().as_deref() {
                    Some("mesure") => Some(Vue::Mesure),
                    Some("positions") => Some(Vue::Positions),
                    Some("montres") => Some(Vue::Montres),
                    Some("calibration") => Some(Vue::Calibration),
                    Some("parametres") => Some(Vue::Parametres),
                    _ => None,
                };
            } else {
                d.wav = Some(a.into());
            }
        }
        d
    }
}

/// Lance l'application.
///
/// # Erreurs
/// Erreur d'eframe si la fenêtre ne peut pas être créée.
pub fn lancer(demarrage: Demarrage) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default();
    if let Some(icone) = logo() {
        viewport = viewport.with_icon(icone);
    }
    let options = eframe::NativeOptions {
        viewport: viewport
            .with_title(textes::TITRE)
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        textes::TITRE,
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc, demarrage)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_lisible() {
        let i = logo().expect("assets/logo.png doit être un PNG valide");
        assert_eq!((i.width, i.height), (256, 256));
    }

    /// La carte source garde la même taille quels que soient ses textes, et
    /// tient dans la barre latérale.
    #[test]
    fn carte_source_de_taille_fixe() {
        let taille = |etat: &Etat, ppm: Option<f64>| {
            let ctx = egui::Context::default();
            composants::appliquer_theme(&ctx, Theme::Sombre);
            let mut t = egui::Vec2::ZERO;
            let _ = ctx.run(Default::default(), |ctx| {
                let panneau = egui::SidePanel::left("test").exact_width(186.0);
                panneau.frame(egui::Frame::new()).show(ctx, |ui| {
                    t = ui
                        .scope(|ui| carte_source(ui, etat, ppm))
                        .response
                        .rect
                        .size();
                });
            });
            t
        };
        let vide = taille(&Etat::default(), None);
        assert!(vide.x <= 186.0, "{vide:?}");
        let charge = Etat {
            source: Some("Microphone (USB Audio Device) au nom très long".into()),
            frequence: 192_000,
            qualite: Some(tg_audio::SignalQuality::TooWeak),
            incidents: vec!["Perte d'environ 58 ms de son (l'ordinateur était occupé).".into()],
            ..Default::default()
        };
        assert_eq!(taille(&charge, None), vide);
        assert_eq!(taille(&charge, Some(-123.45)), vide);
    }

    #[test]
    fn arguments_de_demarrage() {
        let d = Demarrage::depuis_arguments([
            "a.wav".to_string(),
            "--vue".into(),
            "calibration".into(),
        ]);
        assert_eq!(d.wav, Some("a.wav".into()));
        assert_eq!(d.vue, Some(Vue::Calibration));
        assert_eq!(
            Demarrage::depuis_arguments(["--vue".to_string(), "x".into()]),
            Demarrage::default()
        );
        assert_eq!(
            Demarrage::depuis_arguments(Vec::new()),
            Demarrage::default()
        );
    }
}
