// SPDX-License-Identifier: GPL-2.0-only
//! Moteur temps réel : capture (ou relecture d'un WAV), analyse toutes les
//! 100 ms, calibration quartz, enregistrement, calibration NTP.
//!
//! Équivalent du thread de calcul de tg (`computing_thread()`,
//! `legacy/src/computer.c`) et de la cadence de `kick_computer()`
//! (`legacy/src/interface.c`) : l'interface envoie des [`Commande`]s et lit
//! un [`Etat`] publié après chaque cycle.
//!
//! La partie testable sans carte son est [`Traitement`] : elle reçoit des
//! blocs d'échantillons et produit l'état, quelle que soit la source.
//!
//! ```
//! use tg_app::moteur::{Mode, Traitement};
//! use tg_core::results::Settings;
//! use tg_core::synth::{generate, SynthParams};
//! let p = SynthParams { duration_s: 6.0, ..SynthParams::default() };
//! let sig = generate(&p).unwrap();
//! let mut t = Traitement::new(p.sample_rate, 2).unwrap();
//! for bloc in sig.chunks(4410) {
//!     t.recevoir(bloc);
//!     t.cycle(&Settings::default(), Mode::Mesure, 0.1);
//! }
//! assert!(t.etat().mesure.is_some());
//! ```

use crate::ntp::{EtatNtp, PiloteNtp};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tg_audio::{
    assess, Capture, CaptureConfig, IntegrityEvent, LevelMeter, LevelStats, SignalQuality,
};
use tg_core::analyzer::Analyzer;
use tg_core::dsp::{DspError, StepResult};
use tg_core::quartz::{QuartzCalibrator, QuartzStatus};
use tg_core::results::{Measurement, Settings};
use tg_core::stream::{Decimator, SampleHistory};
use tg_core::wav::{read_wav, WavRecorder};

/// Période d'analyse en mesure, en secondes (100 ms comme tg).
pub const PERIODE_ANALYSE_S: f64 = 0.1;
/// Période d'analyse en calibration quartz, en secondes (1 s comme tg).
pub const PERIODE_QUARTZ_S: f64 = 1.0;
/// Nombre maximal d'événements transmis à l'interface (bande papier).
pub const EVENEMENTS_AFFICHES: usize = 4000;
/// Nombre d'incidents gardés.
pub const INCIDENTS_MAX: usize = 50;

/// Mode de fonctionnement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Mesure d'une montre mécanique.
    Mesure,
    /// Calibration de la carte son avec une montre à quartz (tg).
    Quartz,
}

/// Source du son.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Micro (périphérique et fréquence).
    Micro(CaptureConfig),
    /// Relecture d'un fichier WAV ; `vitesse` = 1 pour le temps réel.
    Fichier {
        /// Chemin du WAV.
        chemin: PathBuf,
        /// Facteur de vitesse (1 = temps réel).
        vitesse: f64,
    },
}

/// Commandes envoyées au moteur.
#[derive(Debug, Clone, PartialEq)]
pub enum Commande {
    /// Ouvre une source (ferme la précédente).
    Demarrer(Source),
    /// Ferme la source.
    Arreter,
    /// Change les réglages de mesure.
    Reglages(Settings),
    /// Change de mode.
    Mode(Mode),
    /// Efface la bande papier.
    EffacerBande,
    /// Commence (`Some`) ou termine (`None`) l'enregistrement WAV.
    Enregistrer(Option<PathBuf>),
    /// Lance une calibration NTP sur la source micro courante (reprend celle
    /// en veille si elle a les mêmes paramètres).
    DemarrerNtp(crate::ntp::ParametresNtp),
    /// Lance, sans l'afficher, une calibration NTP en veille sur la source
    /// micro courante, pour que [`Commande::DemarrerNtp`] parte avec de l'avance.
    PreparerNtp(crate::ntp::ParametresNtp),
    /// Arrête la calibration NTP.
    ArreterNtp,
    /// Termine le thread.
    Quitter,
}

/// État publié après chaque cycle.
#[derive(Debug, Clone, Default)]
pub struct Etat {
    /// Nom de la source (micro ou fichier).
    pub source: Option<String>,
    /// Fréquence d'échantillonnage de la source, en Hz.
    pub frequence: u32,
    /// Fréquence des fenêtres d'analyse (divisée par 2 en mode light).
    pub frequence_analyse: u32,
    /// Vrai si une source est ouverte.
    pub en_marche: bool,
    /// Dernière erreur à afficher.
    pub erreur: Option<String>,
    /// Niveau de signal (0 à 4, négatif si résultat périmé).
    pub signal: i32,
    /// Vrai si le résultat affiché est périmé.
    pub perime: bool,
    /// Mesure courante.
    pub mesure: Option<Measurement>,
    /// Résultat brut de la fenêtre retenue (formes d'onde).
    pub resultat: Option<StepResult>,
    /// Derniers battements (échantillons, fréquence d'analyse).
    pub evenements: Vec<u64>,
    /// Nombre total d'échantillons analysés (fréquence d'analyse).
    pub horodatage: u64,
    /// Niveau sonore de la dernière seconde.
    pub niveau: Option<LevelStats>,
    /// Qualité du signal de la dernière seconde.
    pub qualite: Option<SignalQuality>,
    /// État de la calibration quartz (mode Quartz).
    pub quartz: Option<QuartzStatus>,
    /// Battements du quartz (bande papier en calibration).
    pub evenements_quartz: Vec<u64>,
    /// Calibration NTP en cours ou terminée.
    pub ntp: Option<EtatNtp>,
    /// Enregistrement en cours : (fichier, durée en s).
    pub enregistrement: Option<(PathBuf, f64)>,
    /// Incidents (pertes d'échantillons, erreurs de flux).
    pub incidents: Vec<String>,
    /// La relecture du fichier est terminée.
    pub fin_fichier: bool,
    /// Temps écoulé depuis l'ouverture de la source, en s.
    pub duree_s: f64,
}

/// Traitement indépendant de la source : historique, analyse, niveau.
#[derive(Debug)]
pub struct Traitement {
    frequence: u32,
    canaux: u16,
    light: bool,
    analyseur: Analyzer,
    quartz: QuartzCalibrator,
    historique: SampleHistory,
    decimateur: Decimator,
    niveau: LevelMeter,
    niveau_n: u64,
    depuis_analyse: f64,
    depuis_quartz: f64,
    mode: Mode,
    etat: Etat,
}

impl Traitement {
    /// Traitement pour une source à `frequence` Hz et `canaux` canaux (pour
    /// la pleine échelle du vumètre).
    ///
    /// # Erreurs
    /// [`DspError`] si la fréquence est inutilisable.
    pub fn new(frequence: u32, canaux: u16) -> Result<Self, DspError> {
        let analyseur = Analyzer::new(frequence, false)?;
        let quartz = QuartzCalibrator::new(frequence, false)?;
        let historique = SampleHistory::new(analyseur.max_window());
        Ok(Traitement {
            frequence,
            canaux,
            light: false,
            analyseur,
            quartz,
            historique,
            decimateur: Decimator::default(),
            niveau: LevelMeter::for_channels(canaux),
            niveau_n: 0,
            depuis_analyse: 0.0,
            depuis_quartz: 0.0,
            mode: Mode::Mesure,
            etat: Etat {
                frequence,
                frequence_analyse: frequence,
                en_marche: true,
                ..Etat::default()
            },
        })
    }

    /// État courant.
    pub fn etat(&self) -> &Etat {
        &self.etat
    }

    /// État courant, modifiable (source, erreurs, NTP…).
    pub fn etat_mut(&mut self) -> &mut Etat {
        &mut self.etat
    }

    /// Reçoit un bloc mono à la fréquence de la source.
    pub fn recevoir(&mut self, bloc: &[f32]) {
        self.niveau.push(bloc);
        self.niveau_n += bloc.len() as u64;
        if self.niveau_n >= self.frequence as u64 {
            let s = self.niveau.stats();
            self.etat.qualite = Some(assess(&s));
            self.etat.niveau = Some(s);
            self.niveau.reset();
            self.niveau_n = 0;
        }
        if self.light {
            let d = self.decimateur.process(bloc);
            self.historique.push(&d);
        } else {
            self.historique.push(bloc);
        }
        self.etat.duree_s += bloc.len() as f64 / self.frequence as f64;
    }

    fn reconfigurer(&mut self, light: bool) {
        let f = if light {
            self.frequence / 2
        } else {
            self.frequence
        };
        if let (Ok(a), Ok(q)) = (Analyzer::new(f, light), QuartzCalibrator::new(f, light)) {
            self.light = light;
            self.historique = SampleHistory::new(a.max_window());
            self.analyseur = a;
            self.quartz = q;
            self.decimateur = Decimator::default();
            self.etat.frequence_analyse = f;
            self.etat.mesure = None;
            self.etat.resultat = None;
            self.etat.evenements.clear();
        }
    }

    /// Efface la bande papier.
    pub fn effacer_bande(&mut self) {
        self.analyseur.clear_events();
        self.etat.evenements.clear();
    }

    /// Change de mode (remet la calibration quartz à zéro en y entrant,
    /// comme tg).
    pub fn changer_mode(&mut self, mode: Mode) {
        if mode != self.mode && mode == Mode::Quartz {
            self.quartz.reset();
            self.etat.quartz = Some(self.quartz.status());
        }
        if mode == Mode::Mesure {
            self.etat.quartz = None;
            self.etat.evenements_quartz.clear();
        }
        self.mode = mode;
    }

    /// Un cycle : `dt_s` secondes se sont écoulées depuis le précédent ;
    /// l'analyse a lieu si sa période est atteinte. Renvoie vrai si une
    /// analyse a eu lieu.
    pub fn cycle(&mut self, reglages: &Settings, mode: Mode, dt_s: f64) -> bool {
        if reglages.light != self.light {
            self.reconfigurer(reglages.light);
        }
        self.changer_mode(mode);
        self.depuis_analyse += dt_s;
        self.depuis_quartz += dt_s;
        let total = self.historique.total();
        if total < 2 * self.etat.frequence_analyse as u64 {
            return false;
        }
        match mode {
            Mode::Mesure => {
                if self.depuis_analyse + 1e-9 < PERIODE_ANALYSE_S {
                    return false;
                }
                self.depuis_analyse = 0.0;
                let a = self
                    .analyseur
                    .analyze(self.historique.contiguous(), total, reglages);
                self.etat.signal = a.signal;
                self.etat.perime = a.is_old;
                self.etat.mesure = a.measurement(reglages);
                self.etat.resultat = a.result;
                let ev = self.analyseur.events();
                let skip = ev.len().saturating_sub(EVENEMENTS_AFFICHES);
                self.etat.evenements = ev.iter().skip(skip).copied().collect();
                self.etat.horodatage = total;
                true
            }
            Mode::Quartz => {
                if self.depuis_quartz + 1e-9 < PERIODE_QUARTZ_S {
                    return false;
                }
                self.depuis_quartz = 0.0;
                let st = self.quartz.analyze(self.historique.contiguous(), total);
                self.etat.signal = st.signal;
                self.etat.quartz = Some(st);
                self.etat.evenements_quartz = self.quartz.events().to_vec();
                self.etat.horodatage = total;
                true
            }
        }
    }

    /// Ajoute un incident (borné à [`INCIDENTS_MAX`]).
    pub fn incident(&mut self, texte: String) {
        if self.etat.incidents.len() == INCIDENTS_MAX {
            self.etat.incidents.remove(0);
        }
        self.etat.incidents.push(texte);
    }

    /// Nombre de canaux de la source.
    pub fn canaux(&self) -> u16 {
        self.canaux
    }
}

/// Texte français d'un incident d'intégrité.
pub fn texte_incident(e: &IntegrityEvent) -> String {
    match e {
        IntegrityEvent::Gap { missing_s, .. } => {
            format!(
                "Perte d'environ {:.0} ms de son (l'ordinateur était occupé).",
                missing_s * 1000.0
            )
        }
        IntegrityEvent::StreamError(m) => format!("Erreur du flux audio : {m}"),
    }
}

/// Source de relecture d'un WAV, débitée au rythme du temps écoulé.
#[derive(Debug)]
pub struct Lecteur {
    echantillons: Vec<f32>,
    position: usize,
    frequence: u32,
    vitesse: f64,
    reste: f64,
}

impl Lecteur {
    /// Lecteur sur des échantillons en mémoire.
    pub fn new(echantillons: Vec<f32>, frequence: u32, vitesse: f64) -> Self {
        let vitesse = if vitesse > 0.0 && vitesse.is_finite() {
            vitesse
        } else {
            1.0
        };
        Lecteur {
            echantillons,
            position: 0,
            frequence,
            vitesse,
            reste: 0.0,
        }
    }

    /// Échantillons correspondant à `dt_s` secondes écoulées.
    pub fn lire(&mut self, dt_s: f64) -> &[f32] {
        let voulu = dt_s.max(0.0) * self.frequence as f64 * self.vitesse + self.reste;
        let n = voulu.floor() as usize;
        self.reste = voulu - n as f64;
        let debut = self.position;
        self.position = (self.position + n).min(self.echantillons.len());
        &self.echantillons[debut..self.position]
    }

    /// Vrai quand tout a été lu.
    pub fn fini(&self) -> bool {
        self.position >= self.echantillons.len()
    }
}

enum Entree {
    Micro(Capture),
    Fichier(Lecteur),
}

/// Le moteur et son thread.
pub struct Moteur {
    commandes: Sender<Commande>,
    etat: Arc<Mutex<Etat>>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Moteur {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Moteur").finish_non_exhaustive()
    }
}

impl Moteur {
    /// Lance le thread. `reveil` est appelé après chaque cycle (pour
    /// redessiner l'interface).
    pub fn lancer(reveil: Box<dyn Fn() + Send>) -> Self {
        let (tx, rx) = channel();
        let etat = Arc::new(Mutex::new(Etat::default()));
        let partage = Arc::clone(&etat);
        let thread = std::thread::Builder::new()
            .name("tg-moteur".into())
            .spawn(move || boucle(rx, partage, reveil))
            .ok();
        Moteur {
            commandes: tx,
            etat,
            thread,
        }
    }

    /// Envoie une commande (ignorée si le thread est arrêté).
    pub fn envoyer(&self, c: Commande) {
        let _ = self.commandes.send(c);
    }

    /// Copie de l'état courant.
    pub fn etat(&self) -> Etat {
        match self.etat.lock() {
            Ok(e) => e.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }
}

impl Drop for Moteur {
    fn drop(&mut self) {
        let _ = self.commandes.send(Commande::Quitter);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn ouvrir(source: &Source) -> Result<(Entree, String, u32, u16), String> {
    match source {
        Source::Micro(cfg) => {
            let c = Capture::start(cfg).map_err(|e| e.to_string())?;
            let (nom, f, ch) = (c.device_name().to_string(), c.sample_rate(), c.channels());
            Ok((Entree::Micro(c), nom, f, ch))
        }
        Source::Fichier { chemin, vitesse } => {
            let w = read_wav(chemin).map_err(|e| e.to_string())?;
            let nom = chemin.file_name().map_or_else(
                || chemin.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            Ok((
                Entree::Fichier(Lecteur::new(w.samples, w.sample_rate, *vitesse)),
                nom,
                w.sample_rate,
                1,
            ))
        }
    }
}

fn publier(partage: &Arc<Mutex<Etat>>, e: &Etat) {
    match partage.lock() {
        Ok(mut g) => *g = e.clone(),
        Err(p) => *p.into_inner() = e.clone(),
    }
}

/// Termine l'enregistrement en cours ; renvoie l'erreur éventuelle.
fn finir_enregistrement(e: &mut Option<(WavRecorder, PathBuf)>) -> Option<String> {
    e.take()
        .and_then(|(r, _)| r.finish().err())
        .map(|e| e.to_string())
}

/// Arrête la calibration NTP en cours ; renvoie son dernier état, marqué
/// interrompu, pour que l'interface explique pourquoi elle a disparu.
fn interrompre_ntp(ntp: &mut Option<PiloteNtp>) -> Option<EtatNtp> {
    let n = ntp.take().filter(|n| !n.veille)?;
    let mut e = n.etat();
    if !e.termine {
        e.termine = true;
        e.echec = Some("la source audio a changé ou a été arrêtée.".into());
    }
    Some(e)
}

fn boucle(rx: Receiver<Commande>, partage: Arc<Mutex<Etat>>, reveil: Box<dyn Fn() + Send>) {
    let mut entree: Option<Entree> = None;
    let mut traitement: Option<Traitement> = None;
    let mut reglages = Settings::default();
    let mut mode = Mode::Mesure;
    let mut enregistreur: Option<(WavRecorder, PathBuf)> = None;
    let mut ntp: Option<PiloteNtp> = None;
    let mut erreur: Option<String> = None;
    let mut ntp_precedent: Option<EtatNtp> = None;
    let mut dernier = Instant::now();
    loop {
        // commandes
        loop {
            match rx.try_recv() {
                Ok(Commande::Quitter) | Err(TryRecvError::Disconnected) => return,
                Ok(Commande::Demarrer(s)) => {
                    entree = None;
                    traitement = None;
                    ntp_precedent = interrompre_ntp(&mut ntp).or(ntp_precedent);
                    let fin = finir_enregistrement(&mut enregistreur);
                    match ouvrir(&s) {
                        Ok((e, nom, f, ch)) => match Traitement::new(f, ch) {
                            Ok(mut t) => {
                                t.etat_mut().source = Some(nom);
                                entree = Some(e);
                                traitement = Some(t);
                                erreur = None;
                            }
                            Err(e) => erreur = Some(e.to_string()),
                        },
                        Err(e) => erreur = Some(e),
                    }
                    if fin.is_some() {
                        erreur = fin;
                    }
                    dernier = Instant::now();
                }
                Ok(Commande::Arreter) => {
                    entree = None;
                    traitement = None;
                    ntp_precedent = interrompre_ntp(&mut ntp).or(ntp_precedent);
                    if let Some(e) = finir_enregistrement(&mut enregistreur) {
                        erreur = Some(e);
                    }
                }
                Ok(Commande::Reglages(r)) => reglages = r,
                Ok(Commande::Mode(m)) => mode = m,
                Ok(Commande::EffacerBande) => {
                    if let Some(t) = traitement.as_mut() {
                        t.effacer_bande();
                    }
                }
                Ok(Commande::Enregistrer(None)) => {
                    if let Some((r, _)) = enregistreur.take() {
                        if let Err(e) = r.finish() {
                            erreur = Some(e.to_string());
                        }
                    }
                }
                Ok(Commande::Enregistrer(Some(chemin))) => {
                    if let Some(t) = traitement.as_ref() {
                        if let Some(d) = chemin.parent() {
                            let _ = std::fs::create_dir_all(d);
                        }
                        match WavRecorder::create(&chemin, t.etat().frequence) {
                            Ok(r) => enregistreur = Some((r, chemin)),
                            Err(e) => erreur = Some(e.to_string()),
                        }
                    }
                }
                Ok(Commande::DemarrerNtp(p)) => {
                    if let (Some(Entree::Micro(c)), Some(t)) =
                        (entree.as_ref(), traitement.as_ref())
                    {
                        let (nom, f) = (c.device_name(), t.etat().frequence);
                        if !ntp.as_mut().is_some_and(|n| n.reprendre(&p, nom, f)) {
                            ntp = Some(PiloteNtp::demarrer(p, nom.to_string(), f));
                        }
                    } else {
                        erreur = Some(
                            "La calibration NTP demande un micro ouvert (pas un fichier).".into(),
                        );
                    }
                }
                Ok(Commande::PreparerNtp(p)) => {
                    if let (Some(Entree::Micro(c)), Some(t), None) =
                        (entree.as_ref(), traitement.as_ref(), ntp.as_ref())
                    {
                        let nom = c.device_name().to_string();
                        ntp = Some(PiloteNtp::preparer(p, nom, t.etat().frequence));
                    }
                }
                Ok(Commande::ArreterNtp) => {
                    if let Some(n) = ntp.as_mut() {
                        n.arreter();
                    }
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        let maintenant = Instant::now();
        let dt = (maintenant - dernier).as_secs_f64();
        dernier = maintenant;
        if let (Some(e), Some(t)) = (entree.as_mut(), traitement.as_mut()) {
            match e {
                Entree::Micro(c) => {
                    let d = c.drain();
                    for i in &d.events {
                        t.incident(texte_incident(i));
                        if let Some(n) = ntp.as_mut() {
                            n.probleme(&texte_incident(i));
                        }
                    }
                    if let Some(n) = ntp.as_mut() {
                        n.audio(&d.stamps);
                    }
                    if let Some((r, _)) = enregistreur.as_mut() {
                        if let Err(e) = r.write(&d.samples) {
                            erreur = Some(e.to_string());
                        }
                    }
                    t.recevoir(&d.samples);
                }
                Entree::Fichier(l) => {
                    let bloc = l.lire(dt).to_vec();
                    if let Some((r, _)) = enregistreur.as_mut() {
                        if let Err(e) = r.write(&bloc) {
                            erreur = Some(e.to_string());
                        }
                    }
                    t.recevoir(&bloc);
                    t.etat_mut().fin_fichier = l.fini();
                }
            }
            t.cycle(&reglages, mode, dt);
            if let Some(n) = ntp.as_mut().filter(|n| !n.veille) {
                n.cycle();
                t.etat_mut().ntp = Some(n.etat());
                ntp_precedent = None;
            } else if let Some(n) = ntp.as_mut() {
                n.cycle();
                if n.etat().termine {
                    // échec en veille (perte d'échantillons, saut d'horloge…) : on repart
                    *n = n.relancer();
                }
                t.etat_mut().ntp = ntp_precedent.clone();
            } else {
                t.etat_mut().ntp = ntp_precedent.clone();
            }
            t.etat_mut().enregistrement = enregistreur
                .as_ref()
                .map(|(r, p)| (p.clone(), r.written() as f64 / t.etat().frequence as f64));
            t.etat_mut().erreur = erreur.clone();
            publier(&partage, t.etat());
        } else {
            let e = Etat {
                erreur: erreur.clone(),
                ..Etat::default()
            };
            publier(&partage, &e);
        }
        reveil();
        let ecoule = maintenant.elapsed();
        let periode = Duration::from_millis(100);
        if ecoule < periode {
            std::thread::sleep(periode - ecoule);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::synth::{generate, generate_quartz, SynthParams};

    fn jouer(t: &mut Traitement, sig: &[f32], r: &Settings, mode: Mode, bloc: usize) {
        let dt = bloc as f64 / t.frequence as f64;
        for b in sig.chunks(bloc) {
            t.recevoir(b);
            t.cycle(r, mode, dt);
        }
    }

    #[test]
    fn mesure_continue() {
        let p = SynthParams {
            duration_s: 18.0,
            rate_s_per_day: 4.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        let mut t = Traitement::new(p.sample_rate, 1).unwrap();
        jouer(&mut t, &sig, &Settings::default(), Mode::Mesure, 4410);
        let e = t.etat();
        let m = e.mesure.unwrap();
        assert!((m.rate_s_per_day - 4.0).abs() < 0.5);
        assert_eq!(e.signal, 4);
        assert!(!e.evenements.is_empty());
        assert_eq!(e.qualite, Some(SignalQuality::Ok));
        assert!(e.resultat.is_some());
        assert!((e.duree_s - 18.0).abs() < 0.01);
        t.effacer_bande();
        assert!(t.etat().evenements.is_empty());
        assert_eq!(t.canaux(), 1);
    }

    #[test]
    fn mode_light_et_reconfiguration() {
        let p = SynthParams {
            duration_s: 10.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        let mut t = Traitement::new(p.sample_rate, 1).unwrap();
        let r = Settings {
            light: true,
            ..Settings::default()
        };
        jouer(&mut t, &sig, &r, Mode::Mesure, 4410);
        assert_eq!(t.etat().frequence_analyse, 22050);
        assert!(t.etat().mesure.is_some());
    }

    #[test]
    fn mode_quartz() {
        let sig = generate_quartz(16000, 30.0, 10.0, 0.0, 1).unwrap();
        let mut t = Traitement::new(16000, 1).unwrap();
        jouer(&mut t, &sig, &Settings::default(), Mode::Quartz, 1600);
        let q = t.etat().quartz.unwrap();
        assert!(q.percent > 0, "{q:?}");
        assert!(!t.etat().evenements_quartz.is_empty());
        t.changer_mode(Mode::Mesure);
        assert!(t.etat().quartz.is_none());
    }

    #[test]
    fn pas_d_analyse_trop_tot() {
        let mut t = Traitement::new(16000, 1).unwrap();
        t.recevoir(&[0.0; 1000]);
        assert!(!t.cycle(&Settings::default(), Mode::Mesure, 0.1));
        assert!(Traitement::new(5, 1).is_err());
        for i in 0..60 {
            t.incident(format!("{i}"));
        }
        assert_eq!(t.etat().incidents.len(), INCIDENTS_MAX);
        assert_eq!(t.etat().incidents[0], "10");
    }

    #[test]
    fn lecteur() {
        let mut l = Lecteur::new(vec![0.0; 100], 10, 2.0);
        assert_eq!(l.lire(1.0).len(), 20);
        assert_eq!(l.lire(0.05).len(), 1);
        assert_eq!(l.lire(-1.0).len(), 0);
        assert_eq!(l.lire(100.0).len(), 79);
        assert!(l.fini());
        let l = Lecteur::new(vec![], 10, f64::NAN);
        assert!(l.fini());
    }

    #[test]
    fn textes_incidents() {
        let g = texte_incident(&IntegrityEvent::Gap {
            at_frames: 0,
            missing_s: 0.08,
        });
        assert!(g.contains("80 ms"));
        assert!(texte_incident(&IntegrityEvent::StreamError("x".into())).contains('x'));
    }

    #[test]
    fn moteur_relit_un_fichier() {
        let p = SynthParams {
            duration_s: 4.0,
            ..SynthParams::default()
        };
        let chemin = std::env::temp_dir().join(format!("tg-moteur-{}.wav", std::process::id()));
        tg_core::wav::write_wav(
            &chemin,
            p.sample_rate,
            &generate(&p).unwrap(),
            tg_core::wav::WavFormat::Pcm16,
        )
        .unwrap();
        let m = Moteur::lancer(Box::new(|| {}));
        m.envoyer(Commande::Demarrer(Source::Fichier {
            chemin: chemin.clone(),
            vitesse: 20.0,
        }));
        let mut fini = false;
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(50));
            if m.etat().fin_fichier {
                fini = true;
                break;
            }
        }
        assert!(fini);
        assert!(m.etat().source.is_some());
        m.envoyer(Commande::Demarrer(Source::Fichier {
            chemin: "/n/existe/pas.wav".into(),
            vitesse: 1.0,
        }));
        std::thread::sleep(Duration::from_millis(300));
        assert!(m.etat().erreur.is_some());
        assert!(format!("{m:?}").contains("Moteur"));
        drop(m);
        let _ = std::fs::remove_file(chemin);
    }

    #[test]
    fn changer_de_source_finalise_l_enregistrement() {
        let p = SynthParams {
            duration_s: 4.0,
            ..SynthParams::default()
        };
        let dir = std::env::temp_dir();
        let source = dir.join(format!("tg-moteur-src-{}.wav", std::process::id()));
        let copie = dir.join(format!("tg-moteur-copie-{}.wav", std::process::id()));
        tg_core::wav::write_wav(
            &source,
            p.sample_rate,
            &generate(&p).unwrap(),
            tg_core::wav::WavFormat::Pcm16,
        )
        .unwrap();
        let m = Moteur::lancer(Box::new(|| {}));
        m.envoyer(Commande::Demarrer(Source::Fichier {
            chemin: source.clone(),
            vitesse: 10.0,
        }));
        std::thread::sleep(Duration::from_millis(200));
        m.envoyer(Commande::Enregistrer(Some(copie.clone())));
        std::thread::sleep(Duration::from_millis(400));
        assert!(m.etat().enregistrement.is_some());
        m.envoyer(Commande::Arreter);
        std::thread::sleep(Duration::from_millis(300));
        let w = read_wav(&copie).unwrap();
        assert_eq!(w.sample_rate, p.sample_rate);
        assert!(!w.samples.is_empty());
        drop(m);
        let _ = std::fs::remove_file(source);
        let _ = std::fs::remove_file(copie);
    }
}
