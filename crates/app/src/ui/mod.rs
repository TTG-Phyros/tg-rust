// SPDX-License-Identifier: GPL-2.0-only
//! Interface egui. La logique est dans les modules testés du crate ; ce
//! module ne fait que l'afficher et transmettre les actions.

mod assistant;
mod calibration;
mod mesure;
mod montres;
mod parametres;
mod positions;
mod textes;

use crate::assistant::Assistant;
use crate::logique::calibres::BaseCalibres;
use crate::logique::diagnostic::{Seuils, Stabilite};
use crate::logique::historique::Historique;
use crate::logique::positions::Sequence;
use crate::moteur::{Commande, Etat, Mode, Moteur, Source};
use crate::parametres::{Chemins, Parametres};
use eframe::egui;
use tg_audio::{list_input_devices, CaptureConfig, DeviceInfo};
use tg_calib::CalibrationStore;

/// Vues principales.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vue {
    /// Mesure en direct.
    Mesure,
    /// Test multi-positions.
    Positions,
    /// Fiches de montres et historique.
    Montres,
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
    vitesse: f64,
    recherche: String,
    derniere_mesure_t: f64,
    sequence: Option<Sequence>,
    pos_instant: f64,
    pos_horodatage: u64,
    confirmer_suppression: bool,
    montre_choisie: Option<i64>,
    /// Montre dans la fiche de laquelle le test multi-positions a été enregistré.
    positions_montre: Option<i64>,
    nouvelle_montre: (String, String),
    reglages_envoyes: Option<tg_core::results::Settings>,
    ntp_enregistre: Option<i64>,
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
        let assistant =
            (!params.assistant_termine && demarrage.wav.is_none()).then(Assistant::default);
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
            vitesse: 1.0,
            recherche: String::new(),
            derniere_mesure_t: 0.0,
            sequence: None,
            pos_instant: tg_core::clock::mono_now_s(),
            pos_horodatage: 0,
            confirmer_suppression: false,
            montre_choisie: None,
            positions_montre: None,
            nouvelle_montre: (String::new(), String::new()),
            reglages_envoyes: None,
            ntp_enregistre: None,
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
    }

    fn relire(&mut self, chemin: std::path::PathBuf) {
        self.source_fichier = true;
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

    fn barre_haute(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("onglets").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("tg-rust");
                ui.separator();
                for (v, t) in [
                    (Vue::Mesure, textes::VUE_MESURE),
                    (Vue::Positions, textes::VUE_POSITIONS),
                    (Vue::Montres, textes::VUE_MONTRES),
                    (Vue::Calibration, textes::VUE_CALIBRATION),
                    (Vue::Parametres, textes::VUE_PARAMETRES),
                ] {
                    ui.selectable_value(&mut self.vue, v, t);
                }
                ui.separator();
                if ui.button(textes::ASSISTANT).clicked() {
                    self.assistant = Some(Assistant::default());
                }
            });
        });
        egui::TopBottomPanel::bottom("etat").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let src = self
                    .etat
                    .source
                    .clone()
                    .unwrap_or_else(|| "aucune source".into());
                ui.label(format!("{src} — {} Hz", self.etat.frequence));
                ui.separator();
                ui.label(textes::qualite(self.etat.qualite));
                if let Some(n) = &self.etat.niveau {
                    ui.separator();
                    ui.label(format!("crête {:.0} dBFS", n.peak_dbfs));
                }
                ui.separator();
                match self.calibration_active() {
                    Some(r) => ui.label(
                        format!("{} : {:+.2} ppm", textes::CALIBRE_AVEC, r.ppm).replace('.', ","),
                    ),
                    None => ui.label("carte son non calibrée"),
                };
                if let Some(i) = self.etat.incidents.last() {
                    ui.separator();
                    ui.colored_label(egui::Color32::from_rgb(200, 120, 0), i);
                }
            });
        });
    }

    fn bandeau_message(&mut self, ui: &mut egui::Ui) {
        let mut fermer = false;
        if let Some((m, erreur)) = &self.message {
            let c = if *erreur {
                egui::Color32::from_rgb(200, 40, 40)
            } else {
                egui::Color32::from_rgb(30, 130, 60)
            };
            ui.horizontal(|ui| {
                ui.colored_label(c, m);
                fermer = ui.small_button("✖").clicked();
            });
        }
        if let Some(e) = &self.etat.erreur {
            ui.colored_label(egui::Color32::from_rgb(200, 40, 40), e);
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
        self.suivre_stabilite();
        self.suivre_positions();
        self.suivre_ntp();
        self.barre_haute(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            self.bandeau_message(ui);
            egui::ScrollArea::vertical().show(ui, |ui| match self.vue {
                Vue::Mesure => self.vue_mesure(ui),
                Vue::Positions => self.vue_positions(ui),
                Vue::Montres => self.vue_montres(ui),
                Vue::Calibration => self.vue_calibration(ui),
                Vue::Parametres => self.vue_parametres(ui),
            });
        });
        self.fenetre_assistant(ctx);
    }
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
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(textes::TITRE)
            .with_inner_size([1100.0, 780.0])
            .with_min_inner_size([700.0, 500.0]),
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
