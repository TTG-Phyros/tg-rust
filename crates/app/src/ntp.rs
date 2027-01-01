// SPDX-License-Identifier: GPL-2.0-only
//! Pilotage d'une calibration NTP depuis le moteur.
//!
//! Le moteur transmet les horodatages des blocs audio ; les requêtes
//! réseau (bloquantes) partent d'un thread à part. Si aucun serveur ne
//! répond à la première salve, on se replie sur l'horloge système, mais
//! seulement si l'OS la déclare synchronisée, avec un avertissement.
//!
//! Le moteur lance une calibration *en veille* dès l'ouverture du micro :
//! elle mesure sans s'afficher ni s'arrêter à la cible. Quand l'utilisateur
//! demande la calibration, elle est reprise avec l'avance accumulée
//! ([`PiloteNtp::reprendre`]).
//!
//! ```
//! use tg_app::ntp::ParametresNtp;
//! let p = ParametresNtp::default();
//! assert_eq!(p.serveurs, vec!["pool.ntp.org".to_string()]);
//! ```

use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::Duration;
use tg_audio::BlockStamp;
use tg_calib::sntp::DEFAULT_SYSTEM_CLOCK_DELAY_S;
use tg_calib::{
    best_of_burst, os_clock_sync, AudioStamp, CalibMethod, CalibrationRecord, Estimate,
    NtpCalibConfig, NtpCalibration, NtpSample, OsSync, SessionState, SntpClient, SystemClockSource,
    TimeSource,
};
use tg_core::clock::mono_now_s;

/// Délai avant de retenter une salve échouée, en secondes.
pub const DELAI_REESSAI_S: f64 = 30.0;

/// Paramètres d'une calibration NTP.
#[derive(Debug, Clone, PartialEq)]
pub struct ParametresNtp {
    /// Serveurs interrogés, dans l'ordre.
    pub serveurs: Vec<String>,
    /// Incertitude visée (95 %), en s/j.
    pub cible_s_j: f64,
    /// Intervalle entre deux salves, en s.
    pub intervalle_s: f64,
    /// Durée maximale, en s.
    pub duree_max_s: f64,
}

impl Default for ParametresNtp {
    fn default() -> Self {
        let c = NtpCalibConfig::default();
        ParametresNtp {
            serveurs: vec![tg_calib::sntp::DEFAULT_SERVER.to_string()],
            cible_s_j: c.target_s_per_day,
            intervalle_s: c.burst_interval_s,
            duree_max_s: c.max_duration_s,
        }
    }
}

/// État d'une calibration NTP, publié à l'interface.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EtatNtp {
    /// Source de temps utilisée (serveur ou horloge système).
    pub source: String,
    /// Estimation courante.
    pub estimation: Option<Estimate>,
    /// Avertissement (repli sur l'horloge système…).
    pub avertissement: Option<String>,
    /// Dernière erreur réseau.
    pub erreur: Option<String>,
    /// Une salve est en cours.
    pub salve_en_cours: bool,
    /// Durée écoulée, en s.
    pub duree_s: f64,
    /// Durée restante prévue, en s ; `None` avant la première réponse de la
    /// source de temps.
    pub reste_s: Option<f64>,
    /// Calibration terminée (succès, échec ou arrêt).
    pub termine: bool,
    /// Raison de l'échec, s'il y en a un.
    pub echec: Option<String>,
    /// Résultat à enregistrer, quand la cible est atteinte.
    pub resultat: Option<CalibrationRecord>,
}

impl EtatNtp {
    /// Étape en cours : 0 = contact de la source de temps, 1 = première
    /// estimation, 2 = affinage jusqu'à la cible.
    pub fn etape(&self) -> usize {
        match (&self.estimation, self.reste_s) {
            (Some(_), _) => 2,
            (None, Some(_)) => 1,
            (None, None) => 0,
        }
    }

    /// Part du temps total prévu déjà écoulée, de 0 à 1.
    pub fn avancement(&self) -> f32 {
        self.reste_s.map_or(0.0, |r| {
            (self.duree_s / (self.duree_s + r).max(1.0)).clamp(0.0, 1.0) as f32
        })
    }
}

enum Reponse {
    Mesure(NtpSample, String),
    Repli(String),
    Erreur(String),
}

type Fabrique = Box<dyn FnMut() -> Result<(Box<dyn TimeSource + Send>, String), String> + Send>;

fn travailleur(
    mut source: Box<dyn TimeSource + Send>,
    mut repli: Option<Fabrique>,
    taille: usize,
    rx: Receiver<()>,
    tx: Sender<Reponse>,
) {
    // le repli n'est tenté que tant qu'aucune salve n'a réussi : ensuite, une
    // panne passagère ne doit pas faire perdre la mesure accumulée
    let mut deja_reussi = false;
    while rx.recv().is_ok() {
        let r = match best_of_burst(source.as_mut(), taille) {
            Ok(s) => {
                deja_reussi = true;
                Reponse::Mesure(s, source.label())
            }
            Err(e) if deja_reussi => Reponse::Erreur(e.to_string()),
            Err(e) => match repli.as_mut().map(|f| f()) {
                Some(Ok((s, avert))) => {
                    source = s;
                    repli = None;
                    Reponse::Repli(format!("{e}. {avert}"))
                }
                Some(Err(m)) => Reponse::Erreur(format!("{e}. {m}")),
                None => Reponse::Erreur(e.to_string()),
            },
        };
        if tx.send(r).is_err() {
            return;
        }
    }
}

/// Repli sur l'horloge système si l'OS la dit synchronisée.
fn repli_horloge_systeme() -> Result<(Box<dyn TimeSource + Send>, String), String> {
    let statut = os_clock_sync();
    match &statut {
        OsSync::Synchronized(src) => SystemClockSource::from_status(&statut, DEFAULT_SYSTEM_CLOCK_DELAY_S)
            .map(|s| {
                (
                    Box::new(s) as Box<dyn TimeSource + Send>,
                    format!("Aucun serveur NTP joignable : repli sur l'horloge de l'ordinateur, synchronisée par {src}. La mesure sera plus lente et un peu moins sûre."),
                )
            })
            .map_err(|e| e.to_string()),
        OsSync::NotSynchronized => Err("L'horloge de l'ordinateur n'est pas synchronisée : impossible de s'y fier.".into()),
        OsSync::Unknown => Err("Impossible de savoir si l'horloge de l'ordinateur est synchronisée.".into()),
    }
}

/// Calibration NTP en cours.
pub struct PiloteNtp {
    session: NtpCalibration,
    peripherique: String,
    frequence: u32,
    methode: CalibMethod,
    demande: Option<Sender<()>>,
    reponses: Receiver<Reponse>,
    thread: Option<JoinHandle<()>>,
    prochain_essai: f64,
    debut: f64,
    duree_max_s: f64,
    etat: EtatNtp,
    unix_now: fn() -> i64,
    params: ParametresNtp,
    /// Calibration de fond : ni affichée, ni arrêtée à la convergence.
    pub veille: bool,
}

impl std::fmt::Debug for PiloteNtp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PiloteNtp")
            .field("etat", &self.etat)
            .finish_non_exhaustive()
    }
}

fn unix_maintenant() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl PiloteNtp {
    /// Démarre une calibration sur les serveurs NTP de `p`, pour le
    /// périphérique `peripherique` à `frequence` Hz.
    pub fn demarrer(p: ParametresNtp, peripherique: String, frequence: u32) -> Self {
        let client = SntpClient::new(p.serveurs.clone(), tg_calib::sntp::DEFAULT_TIMEOUT);
        Self::avec_source(
            p,
            peripherique,
            frequence,
            Box::new(client),
            Some(Box::new(repli_horloge_systeme)),
        )
    }

    /// Comme [`PiloteNtp::demarrer`], mais en veille.
    pub fn preparer(p: ParametresNtp, peripherique: String, frequence: u32) -> Self {
        let mut n = Self::demarrer(p, peripherique, frequence);
        n.veille = true;
        n
    }

    /// Nouvelle calibration en veille, avec les mêmes paramètres.
    pub fn relancer(&self) -> Self {
        Self::preparer(
            self.params.clone(),
            self.peripherique.clone(),
            self.frequence,
        )
    }

    /// Sort de veille une calibration lancée avec les mêmes paramètres, pour
    /// le même périphérique et la même fréquence. Faux si elle ne convient pas
    /// (paramètres différents, déjà terminée) : il faut alors en démarrer une.
    pub fn reprendre(&mut self, p: &ParametresNtp, peripherique: &str, frequence: u32) -> bool {
        let ok = self.veille
            && !self.etat.termine
            && self.params == *p
            && self.peripherique == peripherique
            && self.frequence == frequence;
        if ok {
            self.veille = false;
        }
        ok
    }

    /// Démarre avec une source de temps fournie (tests, faux serveur) et
    /// un éventuel repli.
    pub fn avec_source(
        p: ParametresNtp,
        peripherique: String,
        frequence: u32,
        source: Box<dyn TimeSource + Send>,
        repli: Option<Fabrique>,
    ) -> Self {
        let params = p.clone();
        let cfg = NtpCalibConfig {
            nominal_rate: frequence,
            target_s_per_day: p.cible_s_j,
            burst_interval_s: p.intervalle_s,
            max_duration_s: p.duree_max_s,
            ..NtpCalibConfig::default()
        };
        let taille = cfg.burst_size;
        let (tx_d, rx_d) = channel();
        let (tx_r, rx_r) = channel();
        let label = source.label();
        let thread = std::thread::Builder::new()
            .name("tg-ntp".into())
            .spawn(move || travailleur(source, repli, taille, rx_d, tx_r))
            .ok();
        let debut = mono_now_s();
        PiloteNtp {
            session: NtpCalibration::new(cfg),
            peripherique,
            frequence,
            methode: CalibMethod::Ntp,
            demande: Some(tx_d),
            reponses: rx_r,
            thread,
            prochain_essai: debut,
            debut,
            duree_max_s: p.duree_max_s,
            etat: EtatNtp {
                source: label,
                ..EtatNtp::default()
            },
            unix_now: unix_maintenant,
            params,
            veille: false,
        }
    }

    /// Transmet les horodatages des derniers blocs audio.
    pub fn audio(&mut self, stamps: &[BlockStamp]) {
        if self.etat.termine {
            return;
        }
        let s: Vec<AudioStamp> = stamps
            .iter()
            .map(|b| AudioStamp {
                frames_total: b.frames_total,
                mono_s: b.mono_s,
            })
            .collect();
        self.session.on_audio(&s);
    }

    /// Signale une perte d'échantillons ou une erreur de flux : la mesure
    /// devient inutilisable.
    pub fn probleme(&mut self, quoi: &str) {
        if !self.etat.termine {
            self.session.on_integrity_problem(quoi);
        }
    }

    /// Arrête la calibration (sans résultat).
    pub fn arreter(&mut self) {
        if !self.etat.termine {
            self.etat.termine = true;
            self.etat.echec = Some("Calibration arrêtée.".into());
        }
        self.demande = None;
    }

    /// À appeler régulièrement : lance les salves et intègre leurs
    /// résultats.
    pub fn cycle(&mut self) {
        self.cycle_a(mono_now_s());
    }

    fn cycle_a(&mut self, maintenant: f64) {
        if self.etat.termine {
            return;
        }
        loop {
            match self.reponses.try_recv() {
                Ok(Reponse::Mesure(s, label)) => {
                    self.etat.salve_en_cours = false;
                    self.etat.erreur = None;
                    self.etat.source = label;
                    self.session.on_ntp(s);
                }
                Ok(Reponse::Repli(avert)) => {
                    // nouvelle source : on repart de zéro (l'écart d'origine change)
                    self.etat.salve_en_cours = false;
                    self.methode = CalibMethod::SystemClock;
                    self.session = NtpCalibration::new(self.session.config().clone());
                    self.etat.avertissement = Some(avert);
                    self.prochain_essai = maintenant;
                    self.debut = maintenant;
                }
                Ok(Reponse::Erreur(e)) => {
                    self.etat.salve_en_cours = false;
                    self.etat.erreur = Some(e);
                    self.prochain_essai = maintenant + DELAI_REESSAI_S;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.etat.salve_en_cours = false;
                    break;
                }
            }
        }
        self.etat.duree_s = maintenant - self.debut;
        if !self.etat.salve_en_cours
            && maintenant >= self.prochain_essai
            && self.session.needs_burst(maintenant)
        {
            if let Some(d) = &self.demande {
                self.etat.salve_en_cours = d.send(()).is_ok();
            }
        }
        self.etat.estimation = self.session.estimate();
        self.etat.reste_s = self
            .session
            .expected_end(maintenant)
            .map(|fin| (fin - maintenant).max(0.0));
        if self.etat.estimation.is_none() && self.etat.duree_s > self.duree_max_s {
            // la session n'abandonne seule que si elle a une estimation
            self.etat.termine = true;
            self.etat.echec = Some(format!(
                "aucune estimation après {:.0} min : la source de temps ne répond pas.",
                self.duree_max_s / 60.0
            ));
            self.demande = None;
            return;
        }
        match self.session.state() {
            SessionState::Running => {}
            // en veille, on continue d'affiner jusqu'à la reprise
            SessionState::Converged if self.veille => {}
            SessionState::Converged => {
                self.etat.termine = true;
                self.etat.resultat = self.etat.estimation.as_ref().map(|e| CalibrationRecord {
                    device: self.peripherique.clone(),
                    sample_rate: self.frequence,
                    ppm: e.ppm,
                    uncertainty_ppm: e.uncertainty_ppm,
                    date_unix: (self.unix_now)(),
                    method: self.methode,
                });
                self.demande = None;
            }
            SessionState::Invalid(r) => {
                self.etat.termine = true;
                self.etat.echec = Some(r);
                self.demande = None;
            }
        }
    }

    /// État courant.
    pub fn etat(&self) -> EtatNtp {
        self.etat.clone()
    }
}

impl Drop for PiloteNtp {
    fn drop(&mut self) {
        self.demande = None;
        // le travailleur sort à la fin de sa salve en cours ; on ne l'attend
        // que s'il a déjà fini, pour ne pas bloquer l'interface
        if let Some(t) = self.thread.take() {
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// Durée restante en clair, ex. « encore 35 min environ ».
pub fn temps_restant(reste_s: f64) -> String {
    if reste_s < 60.0 {
        "encore moins d'une minute".into()
    } else {
        format!("encore {:.0} min environ", (reste_s / 60.0).ceil())
    }
}

/// Estimation en clair, ex. « +3,20 ppm ± 0,51 (+0,276 s/j ± 0,044) ».
pub fn resume(e: &Estimate) -> String {
    format!(
        "{:+.2} ppm ± {:.2} ({:+.3} s/j ± {:.3})",
        e.ppm, e.uncertainty_ppm, e.s_per_day, e.uncertainty_s_per_day
    )
    .replace('.', ",")
}

/// Attente courte utilisée par les tests.
#[doc(hidden)]
pub fn attendre(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_calib::CalibError;

    /// Faux serveur : temps de référence = temps monotone « simulé » fourni
    /// par le test via `offset`.
    struct Faux {
        ok: bool,
    }
    impl TimeSource for Faux {
        fn query(&mut self) -> Result<NtpSample, CalibError> {
            if self.ok {
                Ok(NtpSample {
                    server: "faux".into(),
                    mono_s: mono_now_s(),
                    offset_s: 0.0,
                    delay_s: 0.01,
                })
            } else {
                Err(CalibError::NoServer)
            }
        }
        fn label(&self) -> String {
            "faux".into()
        }
    }

    fn params() -> ParametresNtp {
        ParametresNtp {
            intervalle_s: 10.0,
            ..ParametresNtp::default()
        }
    }

    fn attendre_salve(p: &mut PiloteNtp, t: f64) {
        for _ in 0..200 {
            p.cycle_a(t);
            if !p.etat.salve_en_cours {
                return;
            }
            attendre(5);
        }
    }

    #[test]
    fn salve_reussie_puis_arret() {
        let mut p = PiloteNtp::avec_source(
            params(),
            "micro".into(),
            44100,
            Box::new(Faux { ok: true }),
            None,
        );
        let t0 = mono_now_s();
        p.audio(&[BlockStamp {
            frames_total: 441,
            mono_s: t0,
        }]);
        p.cycle_a(t0);
        assert!(p.etat.salve_en_cours);
        assert_eq!((p.etat().etape(), p.etat().avancement()), (0, 0.0));
        attendre_salve(&mut p, t0);
        let e = p.etat();
        assert_eq!(e.etape(), 1);
        assert!(e.reste_s.unwrap() > 0.0 && e.avancement() < 0.1, "{e:?}");
        p.cycle_a(t0 + 9.0);
        assert!(p.etat().avancement() > e.avancement());
        assert_eq!(temps_restant(59.0), "encore moins d'une minute");
        assert_eq!(temps_restant(61.0), "encore 2 min environ");
        assert_eq!(p.etat().source, "faux");
        assert!(p.etat().erreur.is_none());
        p.arreter();
        assert!(p.etat().termine);
        p.cycle_a(t0 + 100.0);
        p.audio(&[]);
        p.probleme("x");
        assert!(format!("{p:?}").contains("PiloteNtp"));
    }

    #[test]
    fn echec_sans_repli_puis_reessai_differe() {
        let mut p = PiloteNtp::avec_source(
            params(),
            "micro".into(),
            44100,
            Box::new(Faux { ok: false }),
            None,
        );
        let t0 = mono_now_s();
        p.cycle_a(t0);
        attendre_salve(&mut p, t0);
        assert!(p.etat().erreur.is_some());
        p.cycle_a(t0 + 1.0);
        assert!(
            !p.etat.salve_en_cours,
            "pas de réessai avant {DELAI_REESSAI_S} s"
        );
    }

    #[test]
    fn repli_sur_une_autre_source() {
        let fab: Fabrique = Box::new(|| {
            Ok((
                Box::new(Faux { ok: true }) as Box<dyn TimeSource + Send>,
                "repli".into(),
            ))
        });
        let mut p = PiloteNtp::avec_source(
            params(),
            "micro".into(),
            44100,
            Box::new(Faux { ok: false }),
            Some(fab),
        );
        let t0 = mono_now_s();
        p.cycle_a(t0);
        attendre_salve(&mut p, t0);
        let e = p.etat();
        assert!(
            e.avertissement
                .as_deref()
                .is_some_and(|a| a.contains("repli")),
            "{e:?}"
        );
        assert_eq!(p.methode, CalibMethod::SystemClock);
        let fab: Fabrique = Box::new(|| Err("non".into()));
        let mut q = PiloteNtp::avec_source(
            params(),
            "m".into(),
            44100,
            Box::new(Faux { ok: false }),
            Some(fab),
        );
        let t1 = mono_now_s();
        q.cycle_a(t1);
        attendre_salve(&mut q, t1);
        assert!(q.etat().erreur.unwrap().contains("non"));
    }

    #[test]
    fn probleme_audio_invalide_la_session() {
        let mut p = PiloteNtp::avec_source(
            params(),
            "m".into(),
            44100,
            Box::new(Faux { ok: true }),
            None,
        );
        p.probleme("perte de 80 ms");
        p.cycle_a(mono_now_s());
        let e = p.etat();
        assert!(e.termine);
        assert!(e.echec.is_some());
        assert!(e.resultat.is_none());
    }

    #[test]
    fn convergence_produit_un_enregistrement() {
        // carte à +37 ppm simulée : temps audio = temps réel·(1+37e-6)
        struct Horloge {
            t: f64,
        }
        impl TimeSource for Horloge {
            fn query(&mut self) -> Result<NtpSample, CalibError> {
                Ok(NtpSample {
                    server: "sim".into(),
                    mono_s: self.t,
                    offset_s: 0.0,
                    delay_s: 0.01,
                })
            }
            fn label(&self) -> String {
                "sim".into()
            }
        }
        let mut p = PiloteNtp::avec_source(
            params(),
            "m".into(),
            44100,
            Box::new(Horloge { t: 0.0 }),
            None,
        );
        p.unix_now = || 1_700_000_000;
        // on nourrit directement la session (le thread n'a pas d'horloge simulée)
        for k in 0..=3600 {
            let t = k as f64;
            let frames = (t * 44100.0 * (1.0 + 37e-6)) as u64;
            p.session.on_audio(&[AudioStamp {
                frames_total: frames,
                mono_s: t,
            }]);
            if k % 300 == 0 {
                p.session.on_ntp(NtpSample {
                    server: "sim".into(),
                    mono_s: t,
                    offset_s: 0.0,
                    delay_s: 0.01,
                });
            }
        }
        p.demande = None;
        p.cycle_a(3600.0);
        let e = p.etat();
        assert!(e.termine, "{e:?}");
        assert_eq!((e.etape(), e.reste_s), (2, Some(0.0)));
        let r = e.resultat.unwrap();
        assert!((r.ppm - 37.0).abs() <= r.uncertainty_ppm.max(0.5), "{r:?}");
        assert_eq!(r.date_unix, 1_700_000_000);
        assert!(resume(&e.estimation.unwrap()).contains("ppm"));
    }

    #[test]
    fn veille_continue_apres_convergence_puis_reprise_immediate() {
        let mut p = PiloteNtp::avec_source(
            params(),
            "m".into(),
            44100,
            Box::new(Faux { ok: true }),
            None,
        );
        p.veille = true;
        p.demande = None;
        for k in 0..=3600 {
            let t = k as f64;
            let frames = (t * 44100.0 * (1.0 + 37e-6)) as u64;
            p.session.on_audio(&[AudioStamp {
                frames_total: frames,
                mono_s: t,
            }]);
            if k % 300 == 0 {
                p.session.on_ntp(NtpSample {
                    server: "sim".into(),
                    mono_s: t,
                    offset_s: 0.0,
                    delay_s: 0.01,
                });
            }
        }
        p.cycle_a(3600.0);
        assert_eq!(p.session.state(), SessionState::Converged);
        assert!(!p.etat().termine, "la veille ne s'arrête pas à la cible");
        let autres = ParametresNtp {
            cible_s_j: 1.0,
            ..params()
        };
        assert!(!p.reprendre(&autres, "m", 44100));
        assert!(!p.reprendre(&params(), "autre micro", 44100));
        assert!(p.reprendre(&params(), "m", 44100));
        assert!(!p.veille);
        p.cycle_a(3600.0);
        let r = p.etat().resultat.expect("résultat dès la reprise");
        assert!((r.ppm - 37.0).abs() <= r.uncertainty_ppm.max(0.5), "{r:?}");
        assert!(!p.reprendre(&params(), "m", 44100), "déjà terminée");
    }

    #[test]
    fn veille_invalide_relancee_a_neuf() {
        let mut p = PiloteNtp::avec_source(
            params(),
            "m".into(),
            44100,
            Box::new(Faux { ok: true }),
            None,
        );
        p.veille = true;
        p.probleme("perte de 80 ms");
        p.cycle_a(mono_now_s());
        assert!(p.etat().termine);
        let q = p.relancer();
        assert!(q.veille);
        assert!(!q.etat().termine);
        assert_eq!(q.params, p.params);
    }

    #[test]
    fn abandon_sans_reponse_apres_la_duree_maximale() {
        let p = ParametresNtp {
            duree_max_s: 60.0,
            ..params()
        };
        let mut q =
            PiloteNtp::avec_source(p, "m".into(), 44100, Box::new(Faux { ok: false }), None);
        let t = mono_now_s();
        q.cycle_a(t + 30.0);
        assert!(!q.etat().termine);
        q.cycle_a(t + 61.0);
        let e = q.etat();
        assert!(e.termine);
        assert!(e.echec.unwrap().contains("ne répond pas"));
    }

    #[test]
    fn pas_de_repli_apres_une_salve_reussie() {
        struct Panne(u32);
        impl TimeSource for Panne {
            fn query(&mut self) -> Result<NtpSample, CalibError> {
                self.0 += 1;
                if self.0 <= 8 {
                    Ok(NtpSample {
                        server: "s".into(),
                        mono_s: mono_now_s(),
                        offset_s: 0.0,
                        delay_s: 0.01,
                    })
                } else {
                    Err(CalibError::NoServer)
                }
            }
            fn label(&self) -> String {
                "panne".into()
            }
        }
        let fab: Fabrique = Box::new(|| {
            Ok((
                Box::new(Faux { ok: true }) as Box<dyn TimeSource + Send>,
                "repli".into(),
            ))
        });
        let p = ParametresNtp {
            intervalle_s: 0.5,
            ..params()
        };
        let mut q = PiloteNtp::avec_source(p, "m".into(), 44100, Box::new(Panne(0)), Some(fab));
        let t = mono_now_s();
        q.cycle_a(t);
        attendre_salve(&mut q, t);
        assert!(q.etat().erreur.is_none());
        q.cycle_a(t + 1.0);
        attendre_salve(&mut q, t + 1.0);
        let e = q.etat();
        assert!(e.avertissement.is_none(), "{e:?}");
        assert!(e.erreur.is_some());
        assert_eq!(q.methode, CalibMethod::Ntp);
    }
}
