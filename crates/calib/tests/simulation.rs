// SPDX-License-Identifier: GPL-2.0-only
//! Validation déterministe de la calibration NTP sur une heure simulée.
//!
//! Monde simulé (temps vrai `t`, en s) :
//! - horloge monotone dérivant de +15 ppm : `mono = 5 + t × (1 + 15e-6)` ;
//! - carte son à +37 ppm : un callback toutes les 441 trames (10 ms), dont
//!   l'horodatage monotone subit une gigue d'ordonnancement de 0,5 à 4 ms ;
//! - faux serveur NTP : décalage initial de 0,8 s, délais aller-retour
//!   aléatoires 10–60 ms, asymétrie aléatoire (biais + gigue), gigue du
//!   serveur 0,3 ms, requêtes espacées de 2 s comme [`SntpClient`].

use std::time::Duration;

use tg_calib::{
    best_of_burst, AudioStamp, CalibError, NtpCalibConfig, NtpCalibration, NtpSample, SessionState,
    SntpClient, TimeSource,
};
use tg_core::synth::Rng;

const F_NOM: f64 = 44100.0;
const CARTE_PPM: f64 = 37.0;
const MONO_PPM: f64 = 15.0;
const MONO0: f64 = 5.0;
const ANCRE: f64 = 1_800_000_000.0;
const DECALAGE0: f64 = 0.8;
const BLOC: u64 = 441;

fn mono(t: f64) -> f64 {
    MONO0 + t * (1.0 + MONO_PPM * 1e-6)
}

struct FauxNtp {
    t: f64,
    rng: Rng,
    /// (instant vrai, amplitude en s) d'un saut de l'heure du serveur.
    saut: Option<(f64, f64)>,
    injoignable: bool,
}

impl FauxNtp {
    fn reference(&mut self, t: f64) -> f64 {
        let saut = self.saut.filter(|(t0, _)| t >= *t0).map_or(0.0, |(_, a)| a);
        // Choisi pour que l'écart initial soit DECALAGE0.
        t + ANCRE + MONO0 + DECALAGE0 + saut + 0.0003 * self.rng.normal()
    }
}

impl TimeSource for FauxNtp {
    fn query(&mut self) -> Result<NtpSample, CalibError> {
        if self.injoignable {
            self.t += 2.0;
            return Err(CalibError::Timeout {
                server: self.label(),
            });
        }
        let d = 0.010 + 0.050 * self.rng.uniform();
        let aller = d * (0.55 + 0.15 * (2.0 * self.rng.uniform() - 1.0));
        let traitement = 0.0002;
        let t1 = self.t;
        let t4 = t1 + d + traitement;
        let r2 = self.reference(t1 + aller);
        let r3 = r2 + traitement;
        let (l1, l4) = (ANCRE + mono(t1), ANCRE + mono(t4));
        self.t = t4 + 2.0;
        Ok(NtpSample {
            server: self.label(),
            mono_s: (mono(t1) + mono(t4)) / 2.0,
            offset_s: ((r2 - l1) + (r3 - l4)) / 2.0,
            delay_s: (l4 - l1) - (r3 - r2),
        })
    }

    fn label(&self) -> String {
        "faux serveur".into()
    }
}

struct Scenario {
    graine: u64,
    duree_s: f64,
    saut: Option<(f64, f64)>,
    /// Instant vrai d'une perte de 200 ms d'échantillons.
    perte_a: Option<f64>,
    injoignable: bool,
}

impl Scenario {
    fn heure(graine: u64) -> Self {
        Scenario {
            graine,
            duree_s: 3600.0,
            saut: None,
            perte_a: None,
            injoignable: false,
        }
    }
}

struct Resultat {
    cal: NtpCalibration,
    convergence_s: Option<f64>,
    salves_ratees: usize,
}

fn simuler(sc: &Scenario) -> Resultat {
    let mut rng = Rng::new(sc.graine);
    let mut serveur = FauxNtp {
        t: 0.0,
        rng: Rng::new(sc.graine ^ 0xABCD),
        saut: sc.saut,
        injoignable: sc.injoignable,
    };
    let mut cal = NtpCalibration::new(NtpCalibConfig::default());
    let debit = F_NOM * (1.0 + CARTE_PPM * 1e-6);
    let mut convergence_s = None;
    let mut salves_ratees = 0;
    let mut trames: u64 = 0;
    let mut perte = sc.perte_a;
    let mut paquet = Vec::with_capacity(100);
    let mut k: u64 = 0;
    loop {
        k += 1;
        let t = (k * BLOC) as f64 / debit;
        if t > sc.duree_s {
            break;
        }
        if perte.is_some_and(|p| t >= p) {
            // 20 blocs (200 ms) jamais livrés : le compteur ne les voit pas.
            perte = None;
            k += 20;
            cal.on_integrity_problem("trou de 200 ms dans le flux");
            continue;
        }
        trames += BLOC;
        paquet.push(AudioStamp {
            frames_total: trames,
            mono_s: mono(t) + 0.0005 + 0.0035 * rng.uniform(),
        });
        if paquet.len() == 100 || k == 1 {
            cal.on_audio(&paquet);
            paquet.clear();
            if cal.needs_burst(mono(t)) {
                serveur.t = t;
                match best_of_burst(&mut serveur, cal.config().burst_size) {
                    Ok(s) => cal.on_ntp(s),
                    Err(_) => salves_ratees += 1,
                }
                if convergence_s.is_none() && cal.state() == SessionState::Converged {
                    convergence_s = Some(t);
                }
            }
        }
    }
    cal.on_audio(&paquet);
    Resultat {
        cal,
        convergence_s,
        salves_ratees,
    }
}

#[test]
fn une_heure_retrouve_37_ppm() {
    // Préparation / Action
    let r = simuler(&Scenario::heure(2026));
    let e = r.cal.estimate().expect("estimation attendue");
    eprintln!(
        "estimé {:.3} ± {:.3} ppm ({:+.4} ± {:.4} s/j), {:.0} s simulées, {} salves, \
         convergence à {:?} s",
        e.ppm,
        e.uncertainty_ppm,
        e.s_per_day,
        e.uncertainty_s_per_day,
        e.elapsed_s,
        e.ntp_points,
        r.convergence_s
    );
    // Assertion
    assert!(
        (e.ppm - CARTE_PPM).abs() <= e.uncertainty_ppm,
        "37 ppm hors de {:.3} ± {:.3}",
        e.ppm,
        e.uncertainty_ppm
    );
    assert!(e.uncertainty_s_per_day <= 0.3, "{e:?}");
    assert_eq!(e.state, SessionState::Converged);
    // Salves espacées de 300 s comptées depuis la meilleure mesure de la
    // précédente (jusqu'à 14 s après son début) : 12 salves en 1 h.
    assert!(e.ntp_points >= 12, "{e:?}");
    assert!(e.elapsed_s > 3590.0);
    assert!(r.convergence_s.is_some_and(|t| t < 3600.0));
    assert_eq!(r.salves_ratees, 0);
}

#[test]
fn intervalle_a_95_pourcent_honnete() {
    // Sur 20 graines, l'intervalle 2σ doit couvrir 37 ppm au moins 17 fois.
    let mut couvre = 0;
    let mut pire: f64 = 0.0;
    for graine in 1..=20 {
        let e = simuler(&Scenario::heure(graine)).cal.estimate().unwrap();
        let ecart = (e.ppm - CARTE_PPM).abs() / e.uncertainty_ppm;
        pire = pire.max(ecart);
        if ecart <= 1.0 {
            couvre += 1;
        }
    }
    eprintln!("couverture : {couvre}/20, pire écart {pire:.2} U");
    assert!(couvre >= 17, "{couvre}/20");
}

#[test]
fn perte_d_echantillons_invalide() {
    let r = simuler(&Scenario {
        perte_a: Some(1200.0),
        ..Scenario::heure(5)
    });
    let SessionState::Invalid(raison) = r.cal.state() else {
        panic!("état attendu : invalide");
    };
    assert!(raison.contains("200 ms"), "{raison}");
}

#[test]
fn saut_d_horloge_de_2_s_invalide() {
    let r = simuler(&Scenario {
        saut: Some((1800.0, 2.0)),
        ..Scenario::heure(6)
    });
    let SessionState::Invalid(raison) = r.cal.state() else {
        panic!("état attendu : invalide");
    };
    assert!(raison.contains("saut"), "{raison}");
    assert!(!r.cal.needs_burst(1e9));
}

#[test]
fn serveur_injoignable() {
    // Faux serveur muet : aucune salve, aucune estimation
    let r = simuler(&Scenario {
        injoignable: true,
        duree_s: 600.0,
        ..Scenario::heure(7)
    });
    assert!(r.salves_ratees > 0);
    assert_eq!(r.cal.estimate(), None);
    assert_eq!(r.cal.state(), SessionState::Running);
    assert!(r.cal.needs_burst(0.0));

    // Vrai client SNTP vers un port local fermé
    let port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut client = SntpClient::new(
        vec![format!("127.0.0.1:{port}")],
        Duration::from_millis(300),
    );
    let err = best_of_burst(&mut client, 1).unwrap_err();
    assert!(
        matches!(err, CalibError::Timeout { .. } | CalibError::Network { .. }),
        "{err:?}"
    );
}

#[test]
fn duree_nulle_ou_une_seule_salve() {
    for duree_s in [0.0, 0.05, 200.0] {
        let r = simuler(&Scenario {
            duree_s,
            ..Scenario::heure(8)
        });
        assert_eq!(r.cal.estimate(), None, "{duree_s} s");
        assert_eq!(r.cal.state(), SessionState::Running);
    }
}
