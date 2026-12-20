// SPDX-License-Identifier: GPL-2.0-only
//! Sources de temps de référence : client SNTP (RFC 4330) et horloge système.
//!
//! Les horodatages locaux sont « ancrés » : à la première requête, on lit
//! une fois l'heure système (`SystemTime`) et l'horloge monotone commune
//! ([`tg_core::clock::mono_now_s`]) ; ensuite l'heure locale vaut
//! `ancre + (mono − mono_ancre)`. Un réglage de l'heure système pendant la
//! mesure ne perturbe donc pas la calibration.
//!
//! Les fonctions de construction et d'analyse des paquets sont pures :
//!
//! ```
//! use tg_calib::sntp::{build_request, offset_delay, parse_response, unix_to_ntp};
//! let t1 = unix_to_ntp(1_800_000_000.0);
//! let requete = build_request(t1);
//! assert_eq!(requete[0], 0x23); // LI 0, version 4, mode 3 (client)
//!
//! // Réponse d'un serveur en avance de 1 s, 20 ms aller-retour symétriques.
//! let mut rep = [0u8; 48];
//! rep[0] = 0x24; // mode 4 (serveur)
//! rep[1] = 2; // strate
//! rep[24..32].copy_from_slice(&t1.to_be_bytes());
//! let t2 = unix_to_ntp(1_800_000_001.010);
//! rep[32..40].copy_from_slice(&t2.to_be_bytes());
//! rep[40..48].copy_from_slice(&t2.to_be_bytes());
//! let heures = parse_response(&rep, t1).unwrap();
//! let t4 = unix_to_ntp(1_800_000_000.020);
//! let (offset, delay) = offset_delay(t1, heures.receive, heures.transmit, t4);
//! assert!((offset - 1.0).abs() < 1e-6 && (delay - 0.020).abs() < 1e-6);
//! ```

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tg_core::clock::mono_now_s;

use crate::error::CalibError;
use crate::os_sync::{os_clock_sync, OsSync};

/// Serveur par défaut.
pub const DEFAULT_SERVER: &str = "pool.ntp.org";
/// Port SNTP.
pub const NTP_PORT: u16 = 123;
/// Délai d'attente par défaut d'une requête.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);
/// Intervalle minimal entre deux requêtes d'un même client, en s (au-delà,
/// les serveurs publics répondent « RATE » ou ignorent les requêtes).
pub const MIN_QUERY_INTERVAL_S: f64 = 2.0;
/// Délai fictif par défaut de [`SystemClockSource`], en s : la précision
/// typique d'une horloge système synchronisée est de quelques dizaines de ms.
pub const DEFAULT_SYSTEM_CLOCK_DELAY_S: f64 = 0.05;

/// Secondes entre 1900 (origine NTP) et 1970 (origine Unix).
const NTP_UNIX_OFFSET_S: i64 = 2_208_988_800;
const FRAC: f64 = 4_294_967_296.0; // 2^32
/// Tolérance sur un délai légèrement négatif (arrondis du serveur), en s.
const NEGATIVE_DELAY_TOLERANCE_S: f64 = 1e-3;

/// Une mesure de l'écart entre la référence et l'horloge locale ancrée.
#[derive(Debug, Clone, PartialEq)]
pub struct NtpSample {
    /// Serveur (ou source) qui a répondu.
    pub server: String,
    /// Instant de la mesure dans la base monotone commune (milieu de
    /// l'échange), en s.
    pub mono_s: f64,
    /// Temps de référence − (ancre + mono), en s.
    pub offset_s: f64,
    /// Délai aller-retour, en s ; l'erreur de `offset_s` est bornée par sa moitié.
    pub delay_s: f64,
}

/// Source de temps de référence interrogeable.
pub trait TimeSource {
    /// Une mesure (bloquant jusqu'au délai d'attente de la source).
    ///
    /// # Erreurs
    /// [`CalibError`] si la source ne répond pas ou répond mal.
    fn query(&mut self) -> Result<NtpSample, CalibError>;
    /// Nom lisible de la source.
    fn label(&self) -> String;
}

/// Interroge `n` fois la source et garde la mesure au plus petit délai
/// aller-retour (la moins entachée d'asymétrie réseau).
///
/// # Erreurs
/// [`CalibError::InvalidArgument`] si `n` = 0 ; sinon la dernière erreur de
/// la source si aucune requête n'a abouti.
///
/// ```
/// use tg_calib::{best_of_burst, CalibError, NtpSample, TimeSource};
/// struct Fixe(f64);
/// impl TimeSource for Fixe {
///     fn query(&mut self) -> Result<NtpSample, CalibError> {
///         self.0 -= 0.01;
///         Ok(NtpSample { server: "fixe".into(), mono_s: 0.0, offset_s: 0.0, delay_s: self.0 })
///     }
///     fn label(&self) -> String { "fixe".into() }
/// }
/// let s = best_of_burst(&mut Fixe(0.1), 3).unwrap();
/// assert!((s.delay_s - 0.07).abs() < 1e-12);
/// ```
pub fn best_of_burst(src: &mut dyn TimeSource, n: usize) -> Result<NtpSample, CalibError> {
    if n == 0 {
        return Err(CalibError::InvalidArgument("salve de taille nulle"));
    }
    let mut best: Option<NtpSample> = None;
    let mut last_err = CalibError::InvalidArgument("aucune mesure exploitable");
    for _ in 0..n {
        match src.query() {
            Ok(s) if s.delay_s.is_finite() && s.offset_s.is_finite() && s.mono_s.is_finite() => {
                if best.as_ref().map_or(true, |b| s.delay_s < b.delay_s) {
                    best = Some(s);
                }
            }
            Ok(_) => last_err = CalibError::InvalidArgument("mesure non finie"),
            Err(e) => last_err = e,
        }
    }
    best.ok_or(last_err)
}

/// Convertit une heure Unix (s) en horodatage NTP 32.32 (ère modulo 2³²).
/// Une valeur non finie donne 0.
pub fn unix_to_ntp(unix_s: f64) -> u64 {
    if !unix_s.is_finite() {
        return 0;
    }
    let secs = unix_s.floor();
    let frac = ((unix_s - secs) * FRAC).min(FRAC - 1.0) as u64;
    let ntp_secs = (secs as i64).wrapping_add(NTP_UNIX_OFFSET_S) as u64 & 0xFFFF_FFFF;
    (ntp_secs << 32) | frac
}

/// `a − b` en secondes, pour deux horodatages NTP distants de moins de 68 ans
/// (insensible au changement d'ère de 2036).
pub fn ntp_diff_s(a: u64, b: u64) -> f64 {
    a.wrapping_sub(b) as i64 as f64 / FRAC
}

/// Requête client SNTP v4 (48 octets) portant `transmit` comme horodatage
/// d'émission ; le serveur le renvoie comme horodatage d'origine.
pub fn build_request(transmit: u64) -> [u8; 48] {
    let mut p = [0u8; 48];
    p[0] = 0x23; // LI 0, VN 4, mode 3
    p[40..48].copy_from_slice(&transmit.to_be_bytes());
    p
}

/// Horodatages utiles d'une réponse de serveur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerTimes {
    /// Réception de la requête par le serveur (T2, NTP 32.32).
    pub receive: u64,
    /// Émission de la réponse (T3, NTP 32.32).
    pub transmit: u64,
}

/// Vérifie et analyse une réponse SNTP (RFC 4330 §5).
///
/// # Erreurs
/// [`CalibError::ShortPacket`], [`CalibError::BadMode`] (mode ≠ 4),
/// [`CalibError::KissOfDeath`] (strate 0), [`CalibError::Unsynchronized`]
/// (indicateur de saut 3 ou strate ≥ 16), [`CalibError::OriginMismatch`],
/// [`CalibError::ZeroTransmitTime`].
pub fn parse_response(buf: &[u8], expected_origin: u64) -> Result<ServerTimes, CalibError> {
    if buf.len() < 48 {
        return Err(CalibError::ShortPacket(buf.len()));
    }
    let ts = |i: usize| {
        let mut b = [0u8; 8];
        b.copy_from_slice(&buf[i..i + 8]);
        u64::from_be_bytes(b)
    };
    let mode = buf[0] & 0x07;
    if mode != 4 {
        return Err(CalibError::BadMode(mode));
    }
    let stratum = buf[1];
    if stratum == 0 {
        let code: String = buf[12..16]
            .iter()
            .map(|&c| if c.is_ascii_graphic() { c as char } else { '?' })
            .collect();
        return Err(CalibError::KissOfDeath(code));
    }
    if buf[0] >> 6 == 3 || stratum >= 16 {
        return Err(CalibError::Unsynchronized);
    }
    if ts(24) != expected_origin {
        return Err(CalibError::OriginMismatch);
    }
    let transmit = ts(40);
    if transmit == 0 {
        return Err(CalibError::ZeroTransmitTime);
    }
    Ok(ServerTimes {
        receive: ts(32),
        transmit,
    })
}

/// Écart et délai aller-retour (s) d'un échange SNTP : `t1` émission locale,
/// `t2` réception serveur, `t3` émission serveur, `t4` réception locale.
/// Écart = ((t2 − t1) + (t3 − t4)) / 2 ; délai = (t4 − t1) − (t3 − t2).
pub fn offset_delay(t1: u64, t2: u64, t3: u64, t4: u64) -> (f64, f64) {
    let offset = (ntp_diff_s(t2, t1) + ntp_diff_s(t3, t4)) / 2.0;
    let delay = ntp_diff_s(t4, t1) - ntp_diff_s(t3, t2);
    (offset, delay)
}

/// Correspondance heure système ↔ horloge monotone, figée à la première lecture.
#[derive(Debug, Clone, Copy)]
struct Anchor {
    unix_s: f64,
    mono_s: f64,
}

impl Anchor {
    fn now() -> Result<Anchor, CalibError> {
        Ok(Anchor {
            unix_s: system_unix_now()?,
            mono_s: mono_now_s(),
        })
    }

    fn local_unix(&self, mono_s: f64) -> f64 {
        self.unix_s + (mono_s - self.mono_s)
    }
}

fn system_unix_now() -> Result<f64, CalibError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .map_err(|e| CalibError::SystemTime(e.to_string()))
}

fn get_anchor(slot: &mut Option<Anchor>) -> Result<Anchor, CalibError> {
    match slot {
        Some(a) => Ok(*a),
        None => {
            let a = Anchor::now()?;
            *slot = Some(a);
            Ok(a)
        }
    }
}

/// Client SNTP bloquant sur `UdpSocket`.
///
/// Reste sur le premier serveur qui répond (adresse IP résolue une fois et
/// conservée, pour ne pas mélanger les serveurs d'un pool) et passe au
/// suivant en cas d'échec. Espace ses requêtes d'au moins
/// [`MIN_QUERY_INTERVAL_S`].
#[derive(Debug, Clone)]
pub struct SntpClient {
    servers: Vec<String>,
    timeout: Duration,
    resolved: Vec<Option<SocketAddr>>,
    current: usize,
    anchor: Option<Anchor>,
    last_query_mono: Option<f64>,
}

impl Default for SntpClient {
    /// [`DEFAULT_SERVER`] avec [`DEFAULT_TIMEOUT`].
    fn default() -> Self {
        SntpClient::new(vec![DEFAULT_SERVER.to_string()], DEFAULT_TIMEOUT)
    }
}

impl SntpClient {
    /// Client sur `servers` (« hôte » ou « hôte:port », port 123 par défaut),
    /// avec un délai d'attente par requête.
    pub fn new(servers: Vec<String>, timeout: Duration) -> Self {
        let n = servers.len();
        SntpClient {
            servers,
            timeout,
            resolved: vec![None; n],
            current: 0,
            anchor: None,
            last_query_mono: None,
        }
    }

    fn resolve(&mut self, i: usize) -> Result<SocketAddr, CalibError> {
        if let Some(a) = self.resolved[i] {
            return Ok(a);
        }
        let name = self.servers[i].as_str();
        let addrs = match name.to_socket_addrs() {
            Ok(a) => a.collect::<Vec<_>>(),
            Err(_) => (name, NTP_PORT)
                .to_socket_addrs()
                .map_err(|e| net_err(name, &e))?
                .collect(),
        };
        let addr = addrs.first().copied().ok_or_else(|| CalibError::Network {
            server: name.to_string(),
            message: "nom sans adresse".to_string(),
        })?;
        self.resolved[i] = Some(addr);
        Ok(addr)
    }

    fn query_one(&mut self, i: usize) -> Result<NtpSample, CalibError> {
        let anchor = get_anchor(&mut self.anchor)?;
        let addr = self.resolve(i)?;
        let name = self.servers[i].clone();
        let err = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => CalibError::Timeout {
                server: name.clone(),
            },
            _ => net_err(&name, &e),
        };
        let local: SocketAddr = if addr.is_ipv4() {
            SocketAddr::from(([0u8; 4], 0))
        } else {
            SocketAddr::from(([0u16; 8], 0))
        };
        let sock = UdpSocket::bind(local).map_err(err)?;
        sock.set_read_timeout(Some(self.timeout)).map_err(err)?;
        sock.connect(addr).map_err(err)?;
        let mono1 = mono_now_s();
        let t1 = unix_to_ntp(anchor.local_unix(mono1));
        sock.send(&build_request(t1)).map_err(err)?;
        let mut buf = [0u8; 128];
        let n = sock.recv(&mut buf).map_err(err)?;
        let mono4 = mono_now_s();
        let t4 = unix_to_ntp(anchor.local_unix(mono4));
        let times = parse_response(&buf[..n], t1)?;
        let (offset_s, delay_s) = offset_delay(t1, times.receive, times.transmit, t4);
        if delay_s < -NEGATIVE_DELAY_TOLERANCE_S {
            return Err(CalibError::NegativeDelay(delay_s));
        }
        Ok(NtpSample {
            server: format!("{name} ({addr})"),
            mono_s: (mono1 + mono4) / 2.0,
            offset_s,
            delay_s: delay_s.max(0.0),
        })
    }
}

fn net_err(server: &str, e: &std::io::Error) -> CalibError {
    CalibError::Network {
        server: server.to_string(),
        message: e.to_string(),
    }
}

impl TimeSource for SntpClient {
    /// # Erreurs
    /// [`CalibError::NoServer`], [`CalibError::InvalidArgument`] (délai
    /// d'attente nul), ou l'erreur du dernier serveur essayé.
    fn query(&mut self) -> Result<NtpSample, CalibError> {
        if self.servers.is_empty() {
            return Err(CalibError::NoServer);
        }
        if self.timeout.is_zero() {
            return Err(CalibError::InvalidArgument("délai d'attente nul"));
        }
        if let Some(last) = self.last_query_mono {
            let wait = MIN_QUERY_INTERVAL_S - (mono_now_s() - last);
            if wait > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(wait));
            }
        }
        self.last_query_mono = Some(mono_now_s());
        let mut last_err = CalibError::NoServer;
        for k in 0..self.servers.len() {
            let i = (self.current + k) % self.servers.len();
            match self.query_one(i) {
                Ok(s) => {
                    self.current = i;
                    return Ok(s);
                }
                Err(e) => {
                    // Une autre adresse sera essayée la prochaine fois.
                    self.resolved[i] = None;
                    last_err = e;
                }
            }
        }
        self.current = (self.current + 1) % self.servers.len();
        Err(last_err)
    }

    fn label(&self) -> String {
        format!("SNTP ({})", self.servers.join(", "))
    }
}

/// Repli hors ligne : l'horloge système sert de référence, à condition que
/// l'OS se dise synchronisé (NTP de Windows ou de systemd). Moins précise
/// qu'un serveur NTP : le code appelant doit afficher un avertissement.
///
/// Écart = heure système − (ancre + mono) ; le délai rendu est fictif
/// (paramétrable) et représente l'imprécision supposée de l'horloge système.
#[derive(Debug, Clone)]
pub struct SystemClockSource {
    source: String,
    delay_s: f64,
    anchor: Option<Anchor>,
}

impl SystemClockSource {
    /// Interroge l'OS ([`os_clock_sync`]) puis construit la source.
    ///
    /// # Erreurs
    /// Voir [`SystemClockSource::from_status`].
    pub fn new(delay_s: f64) -> Result<Self, CalibError> {
        Self::from_status(&os_clock_sync(), delay_s)
    }

    /// Construit la source d'après un état de synchronisation déjà connu ;
    /// `delay_s` est le délai fictif (s), fini et positif ou nul.
    ///
    /// # Erreurs
    /// [`CalibError::ClockNotSynchronized`] si l'état n'est pas
    /// [`OsSync::Synchronized`] ; [`CalibError::InvalidArgument`] si le délai
    /// est invalide.
    pub fn from_status(status: &OsSync, delay_s: f64) -> Result<Self, CalibError> {
        if !(delay_s.is_finite() && delay_s >= 0.0) {
            return Err(CalibError::InvalidArgument("délai fictif invalide"));
        }
        match status {
            OsSync::Synchronized(src) => Ok(SystemClockSource {
                source: src.clone(),
                delay_s,
                anchor: None,
            }),
            _ => Err(CalibError::ClockNotSynchronized),
        }
    }
}

impl TimeSource for SystemClockSource {
    /// # Erreurs
    /// [`CalibError::SystemTime`] si l'heure système est antérieure à 1970.
    fn query(&mut self) -> Result<NtpSample, CalibError> {
        let anchor = get_anchor(&mut self.anchor)?;
        let unix = system_unix_now()?;
        let mono = mono_now_s();
        Ok(NtpSample {
            server: self.label(),
            mono_s: mono,
            offset_s: unix - anchor.local_unix(mono),
            delay_s: self.delay_s,
        })
    }

    fn label(&self) -> String {
        format!("horloge système (synchronisée par {})", self.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn reponse(origin: u64, t2: u64, t3: u64) -> [u8; 48] {
        let mut p = [0u8; 48];
        p[0] = 0x24;
        p[1] = 2;
        p[24..32].copy_from_slice(&origin.to_be_bytes());
        p[32..40].copy_from_slice(&t2.to_be_bytes());
        p[40..48].copy_from_slice(&t3.to_be_bytes());
        p
    }

    #[test]
    fn conversion_unix_ntp() {
        // Origine Unix = 2 208 988 800 s NTP
        assert_eq!(unix_to_ntp(0.0), (NTP_UNIX_OFFSET_S as u64) << 32);
        assert_eq!(unix_to_ntp(0.5) & 0xFFFF_FFFF, 1 << 31);
        assert_eq!(unix_to_ntp(f64::NAN), 0);
        assert_eq!(unix_to_ntp(f64::INFINITY), 0);
        // Passage de l'ère NTP (7 février 2036) : la différence reste juste
        let avant = unix_to_ntp(2_085_978_495.5);
        let apres = unix_to_ntp(2_085_978_496.5);
        assert!(apres < avant);
        assert!((ntp_diff_s(apres, avant) - 1.0).abs() < 1e-9);
        assert!((ntp_diff_s(avant, apres) + 1.0).abs() < 1e-9);
    }

    #[test]
    fn requete_client() {
        let p = build_request(0x0102_0304_0506_0708);
        assert_eq!(p.len(), 48);
        assert_eq!(p[0], 0x23);
        assert_eq!(&p[40..48], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(p[1..40].iter().all(|&b| b == 0));
    }

    #[test]
    fn analyse_reponse_valide() {
        // Préparation
        let t1 = unix_to_ntp(1000.0);
        let p = reponse(t1, unix_to_ntp(1000.5), unix_to_ntp(1000.6));
        // Action
        let r = parse_response(&p, t1).unwrap();
        // Assertion
        assert_eq!(r.receive, unix_to_ntp(1000.5));
        assert_eq!(r.transmit, unix_to_ntp(1000.6));
        // Paquet plus long (extensions) accepté
        let mut long = p.to_vec();
        long.extend_from_slice(&[0; 20]);
        assert!(parse_response(&long, t1).is_ok());
    }

    #[test]
    fn rejette_les_reponses_invalides() {
        let t1 = unix_to_ntp(1000.0);
        let ok = reponse(t1, t1, t1);
        assert_eq!(
            parse_response(&ok[..47], t1),
            Err(CalibError::ShortPacket(47))
        );
        assert_eq!(parse_response(&[], t1), Err(CalibError::ShortPacket(0)));
        let mut p = ok;
        p[0] = 0x23;
        assert_eq!(parse_response(&p, t1), Err(CalibError::BadMode(3)));
        let mut p = ok;
        p[1] = 0;
        p[12..16].copy_from_slice(b"RATE");
        assert_eq!(
            parse_response(&p, t1),
            Err(CalibError::KissOfDeath("RATE".into()))
        );
        let mut p = ok;
        p[0] = 0xE4; // LI 3
        assert_eq!(parse_response(&p, t1), Err(CalibError::Unsynchronized));
        let mut p = ok;
        p[1] = 16;
        assert_eq!(parse_response(&p, t1), Err(CalibError::Unsynchronized));
        assert_eq!(parse_response(&ok, t1 + 1), Err(CalibError::OriginMismatch));
        let p = reponse(t1, t1, 0);
        assert_eq!(parse_response(&p, t1), Err(CalibError::ZeroTransmitTime));
    }

    #[test]
    fn ecart_et_delai() {
        // Préparation : serveur en retard de 0,3 s, aller 10 ms, retour 30 ms,
        // traitement 1 ms
        let base = 1_800_000_000.0;
        let t1 = unix_to_ntp(base);
        let t2 = unix_to_ntp(base + 0.010 - 0.3);
        let t3 = unix_to_ntp(base + 0.011 - 0.3);
        let t4 = unix_to_ntp(base + 0.041);
        // Action
        let (o, d) = offset_delay(t1, t2, t3, t4);
        // Assertion : délai exact, écart biaisé de l'asymétrie (−10 ms) ≤ d/2
        assert!((d - 0.040).abs() < 1e-6, "{d}");
        assert!((o - (-0.3 - 0.010)).abs() < 1e-6, "{o}");
        assert!((o + 0.3).abs() <= d / 2.0);
    }

    struct Scenario(Vec<Result<NtpSample, CalibError>>);
    impl TimeSource for Scenario {
        fn query(&mut self) -> Result<NtpSample, CalibError> {
            if self.0.is_empty() {
                Err(CalibError::Timeout { server: "s".into() })
            } else {
                self.0.remove(0)
            }
        }
        fn label(&self) -> String {
            "scénario".into()
        }
    }

    fn ech(delay: f64, offset: f64) -> Result<NtpSample, CalibError> {
        Ok(NtpSample {
            server: "s".into(),
            mono_s: 1.0,
            offset_s: offset,
            delay_s: delay,
        })
    }

    #[test]
    fn salve_garde_le_plus_petit_delai() {
        // Préparation
        let mut s = Scenario(vec![
            ech(0.05, 1.0),
            Err(CalibError::OriginMismatch),
            ech(0.02, 2.0),
            ech(f64::NAN, 3.0),
            ech(0.03, 4.0),
        ]);
        // Action
        let b = best_of_burst(&mut s, 5).unwrap();
        // Assertion
        assert_eq!(b.offset_s, 2.0);
        assert_eq!(s.label(), "scénario");
    }

    #[test]
    fn salve_sans_reponse() {
        let mut s = Scenario(vec![]);
        assert_eq!(
            best_of_burst(&mut s, 3),
            Err(CalibError::Timeout { server: "s".into() })
        );
        assert!(matches!(
            best_of_burst(&mut s, 0),
            Err(CalibError::InvalidArgument(_))
        ));
        let mut s = Scenario(vec![ech(f64::INFINITY, 0.0)]);
        assert!(matches!(
            best_of_burst(&mut s, 1),
            Err(CalibError::InvalidArgument(_))
        ));
    }

    /// Faux serveur SNTP local : en avance de `avance` s, répond `n` fois.
    fn faux_serveur(avance: f64, n: usize, casse_origine: bool) -> String {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = sock.local_addr().unwrap().to_string();
        thread::spawn(move || {
            for _ in 0..n {
                let mut buf = [0u8; 48];
                let Ok((_, from)) = sock.recv_from(&mut buf) else {
                    return;
                };
                let now = system_unix_now().unwrap() + avance;
                let mut origin = u64::from_be_bytes(buf[40..48].try_into().unwrap());
                if casse_origine {
                    origin ^= 1;
                }
                let p = reponse(origin, unix_to_ntp(now), unix_to_ntp(now));
                sock.send_to(&p, from).unwrap();
            }
        });
        addr
    }

    #[test]
    fn client_contre_faux_serveur_local() {
        // Préparation : serveur en avance de 1,5 s
        let addr = faux_serveur(1.5, 2, false);
        let mut c = SntpClient::new(vec![addr.clone()], Duration::from_secs(2));
        // Action
        let s = c.query().unwrap();
        // Assertion
        assert!((s.offset_s - 1.5).abs() < 0.05, "{s:?}");
        assert!(s.delay_s >= 0.0 && s.delay_s < 0.5);
        assert!(s.server.contains(&addr));
        assert!(c.label().contains(&addr));
    }

    #[test]
    fn client_rejette_une_origine_fausse() {
        let addr = faux_serveur(0.0, 1, true);
        let mut c = SntpClient::new(vec![addr], Duration::from_secs(2));
        assert_eq!(c.query(), Err(CalibError::OriginMismatch));
    }

    #[test]
    fn client_delai_d_attente() {
        // Préparation : socket qui ne répond jamais
        let muet = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = muet.local_addr().unwrap().to_string();
        let mut c = SntpClient::new(vec![addr.clone()], Duration::from_millis(100));
        // Action / Assertion
        assert_eq!(c.query(), Err(CalibError::Timeout { server: addr }));
    }

    #[test]
    fn client_mal_configure() {
        let mut vide = SntpClient::new(vec![], DEFAULT_TIMEOUT);
        assert_eq!(vide.query(), Err(CalibError::NoServer));
        let mut nul = SntpClient::new(vec!["127.0.0.1".into()], Duration::ZERO);
        assert!(matches!(nul.query(), Err(CalibError::InvalidArgument(_))));
        let mut faux = SntpClient::new(vec!["nom invalide:abc:1".into()], DEFAULT_TIMEOUT);
        assert!(matches!(faux.query(), Err(CalibError::Network { .. })));
        assert!(SntpClient::default().label().contains(DEFAULT_SERVER));
    }

    #[test]
    fn horloge_systeme() {
        // Non synchronisée : refusée
        for st in [OsSync::NotSynchronized, OsSync::Unknown] {
            assert_eq!(
                SystemClockSource::from_status(&st, 0.05).err(),
                Some(CalibError::ClockNotSynchronized)
            );
        }
        let sync = OsSync::Synchronized("test".into());
        assert!(SystemClockSource::from_status(&sync, f64::NAN).is_err());
        assert!(SystemClockSource::from_status(&sync, -1.0).is_err());
        // Synchronisée : écart nul à la milliseconde près, délai fictif rendu
        let mut src = SystemClockSource::from_status(&sync, 0.05).unwrap();
        let a = src.query().unwrap();
        let b = src.query().unwrap();
        assert!(a.offset_s.abs() < 0.01 && b.offset_s.abs() < 0.01);
        assert!(b.mono_s >= a.mono_s);
        assert_eq!(a.delay_s, 0.05);
        assert!(src.label().contains("test"));
        // Constructeur réel : ne panique pas, quel que soit l'OS
        let _ = SystemClockSource::new(DEFAULT_SYSTEM_CLOCK_DELAY_S);
    }

    #[test]
    #[ignore = "requête réseau réelle vers pool.ntp.org"]
    fn requete_reelle_pool_ntp() {
        let mut c = SntpClient::default();
        let s = best_of_burst(&mut c, 3).unwrap();
        eprintln!("pool.ntp.org : {s:?}");
        assert!(s.offset_s.abs() < 60.0, "{s:?}");
        assert!(s.delay_s > 0.0 && s.delay_s < 2.0, "{s:?}");
    }
}
