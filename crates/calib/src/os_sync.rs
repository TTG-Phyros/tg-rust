// SPDX-License-Identifier: GPL-2.0-only
//! État de synchronisation de l'horloge système, lu auprès de l'OS
//! (`timedatectl` sous Linux, `w32tm /query /status` sous Windows).
//!
//! Les analyseurs de sortie sont purs :
//!
//! ```
//! use tg_calib::{parse_timedatectl, parse_w32tm, OsSync};
//! assert_eq!(parse_timedatectl("no\n"), OsSync::NotSynchronized);
//! let w = "Leap Indicator: 0(no warning)\nStratum: 3\nSource: time.windows.com,0x9\n";
//! assert_eq!(parse_w32tm(w), OsSync::Synchronized("time.windows.com,0x9".into()));
//! ```

use std::process::Command;

/// Synchronisation de l'horloge système déclarée par l'OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsSync {
    /// Synchronisée ; source déclarée (serveur, service).
    Synchronized(String),
    /// Non synchronisée (horloge libre, service arrêté…).
    NotSynchronized,
    /// Impossible à savoir (commande absente, sortie inconnue, autre OS).
    Unknown,
}

/// Interroge l'OS (commande externe, bloquant quelques dizaines de ms).
pub fn os_clock_sync() -> OsSync {
    #[cfg(target_os = "windows")]
    {
        run("w32tm", &["/query", "/status"]).map_or(OsSync::Unknown, |o| parse_w32tm(&o))
    }
    #[cfg(target_os = "linux")]
    {
        let show = run("timedatectl", &["show", "-p", "NTPSynchronized", "--value"])
            .map_or(OsSync::Unknown, |o| parse_timedatectl(&o));
        if show != OsSync::Unknown {
            return show;
        }
        run("timedatectl", &["status"]).map_or(OsSync::Unknown, |o| parse_timedatectl(&o))
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        OsSync::Unknown
    }
}

/// Sorties standard et d'erreur de la commande (texte approximé si elle
/// n'est pas en UTF-8, ce qui est le cas de `w32tm` en français).
#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Some(text)
}

/// Sépare « clé : valeur » ou « clé=valeur » ; la clé est débarrassée des
/// espaces, y compris insécables ou mal décodés (`w32tm` en français).
fn key_value(line: &str) -> Option<(String, &str)> {
    let i = line.find([':', '='])?;
    let key = line[..i]
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    Some((key, line[i + 1..].trim()))
}

fn yes_no(v: &str) -> Option<bool> {
    match v.trim().to_lowercase().as_str() {
        "yes" | "oui" | "true" | "1" => Some(true),
        "no" | "non" | "false" | "0" => Some(false),
        _ => None,
    }
}

/// Analyse `timedatectl show -p NTPSynchronized --value` (« yes »/« no »),
/// `timedatectl show` (`NTPSynchronized=yes`) ou `timedatectl status`
/// (« System clock synchronized: yes », anciennement « NTP synchronized: yes »).
pub fn parse_timedatectl(out: &str) -> OsSync {
    let verdict = yes_no(out).or_else(|| {
        out.lines().find_map(|l| {
            let (k, v) = key_value(l)?;
            matches!(
                k.as_str(),
                "ntpsynchronized" | "system clock synchronized" | "ntp synchronized"
            )
            .then(|| yes_no(v))
            .flatten()
        })
    });
    match verdict {
        Some(true) => OsSync::Synchronized("systemd (timedatectl)".to_string()),
        Some(false) => OsSync::NotSynchronized,
        None => OsSync::Unknown,
    }
}

/// Analyse `w32tm /query /status` (anglais ou français).
///
/// Non synchronisée si la source est l'horloge CMOS locale ou l'horloge
/// libre (« Local CMOS Clock », « Free-running System Clock »), si
/// l'indicateur de saut vaut 3, ou si le service de temps est arrêté
/// (code 0x80070426). Synchronisée si une autre source est déclarée.
pub fn parse_w32tm(out: &str) -> OsSync {
    if out.contains("0x80070426") {
        return OsSync::NotSynchronized;
    }
    let mut source = None;
    for line in out.lines() {
        let Some((key, value)) = key_value(line) else {
            continue;
        };
        let leap_key = key.starts_with("leap") || key.starts_with("indicateur");
        if leap_key && value.starts_with('3') {
            return OsSync::NotSynchronized;
        }
        if key == "source" && source.is_none() {
            source = Some(value.to_string());
        }
    }
    let Some(src) = source else {
        return OsSync::Unknown;
    };
    let low = src.to_lowercase();
    let free = ["cmos", "free-running", "libre"]
        .iter()
        .any(|m| low.contains(m));
    if free || src.is_empty() {
        OsSync::NotSynchronized
    } else {
        OsSync::Synchronized(src)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W32TM_EN_OK: &str = "Leap Indicator: 0(no warning)\r\n\
Stratum: 4 (secondary reference - syncd by (S)NTP)\r\n\
Precision: -23 (119.209ns per tick)\r\n\
Root Delay: 0.0312500s\r\n\
Root Dispersion: 7.7713447s\r\n\
ReferenceId: 0x14650039 (source IP:  20.101.57.9)\r\n\
Last Successful Sync Time: 12/20/2026 10:12:31 AM\r\n\
Source: time.windows.com,0x9\r\n\
Poll Interval: 10 (1024s)\r\n";

    const W32TM_EN_CMOS: &str = "Leap Indicator: 3(not synchronized)\r\n\
Stratum: 0 (unspecified)\r\n\
Precision: -23 (119.209ns per tick)\r\n\
Root Delay: 0.0000000s\r\n\
Root Dispersion: 0.0000000s\r\n\
ReferenceId: 0x00000000 (unspecified)\r\n\
Last Successful Sync Time: unspecified\r\n\
Source: Local CMOS Clock\r\n\
Poll Interval: 6 (64s)\r\n";

    const W32TM_EN_LIBRE: &str = "Leap Indicator: 0(no warning)\r\n\
Stratum: 1 (primary reference - syncd by radio clock)\r\n\
Source: Free-running System Clock\r\n";

    /// Sortie réelle d'un Windows 11 français ; les espaces insécables avant
    /// « : » sont mal décodés (page de code 850), comme en vrai.
    const W32TM_FR_OK: &str = "Indicateur de d\u{FFFD}rive\u{FFFD}: 0(Aucun avertissement)\r\n\
Couche\u{FFFD}: 3 (R\u{FFFD}f\u{FFFD}rence secondaire, synchronis\u{FFFD}e par (S)NTP)\r\n\
Pr\u{FFFD}cision\u{FFFD}: -23 (119.209ns par battement)\r\n\
D\u{FFFD}lai de racine\u{FFFD}: 0.0202742s\r\n\
Dispersion de racine\u{FFFD}: 8.5243009s\r\n\
ID de r\u{FFFD}f\u{FFFD}rence\u{FFFD}: 0x2D5AA2FD (IP de la source\u{FFFD}:  45.90.162.253)\r\n\
Heure de la derni\u{FFFD}re synchronisation r\u{FFFD}ussie\u{FFFD}: 20/12/2026 09:14:11\r\n\
Source\u{FFFD}: 1.pool.ntp.org \r\n\
Intervalle d'interrogation\u{FFFD}: 10 (1024s)\r\n";

    const W32TM_FR_CMOS: &str = "Indicateur de dérive\u{a0}: 3(non synchronisé)\r\n\
Couche\u{a0}: 0 (non spécifié)\r\n\
Source\u{a0}: Local CMOS Clock\r\n";

    const W32TM_ARRETE: &str =
        "L’erreur suivante s’est produite : Le service n’a pas été démarré. (0x80070426)\r\n";

    #[test]
    fn w32tm_anglais() {
        assert_eq!(
            parse_w32tm(W32TM_EN_OK),
            OsSync::Synchronized("time.windows.com,0x9".into())
        );
        assert_eq!(parse_w32tm(W32TM_EN_CMOS), OsSync::NotSynchronized);
        assert_eq!(parse_w32tm(W32TM_EN_LIBRE), OsSync::NotSynchronized);
    }

    #[test]
    fn w32tm_francais() {
        assert_eq!(
            parse_w32tm(W32TM_FR_OK),
            OsSync::Synchronized("1.pool.ntp.org".into())
        );
        assert_eq!(parse_w32tm(W32TM_FR_CMOS), OsSync::NotSynchronized);
        assert_eq!(parse_w32tm(W32TM_ARRETE), OsSync::NotSynchronized);
    }

    #[test]
    fn w32tm_sortie_inconnue() {
        assert_eq!(parse_w32tm(""), OsSync::Unknown);
        assert_eq!(parse_w32tm("Accès refusé.\r\n"), OsSync::Unknown);
        assert_eq!(parse_w32tm("Source:\r\n"), OsSync::NotSynchronized);
    }

    #[test]
    fn timedatectl_toutes_formes() {
        assert_eq!(
            parse_timedatectl("yes\n"),
            OsSync::Synchronized("systemd (timedatectl)".into())
        );
        assert_eq!(parse_timedatectl("no\n"), OsSync::NotSynchronized);
        assert_eq!(
            parse_timedatectl("NTPSynchronized=no\n"),
            OsSync::NotSynchronized
        );
        let status = "               Local time: Sun 2026-12-20 10:12:31 CET\n\
           Universal time: Sun 2026-12-20 09:12:31 UTC\n\
                 RTC time: Sun 2026-12-20 09:12:31\n\
                Time zone: Europe/Paris (CET, +0100)\n\
System clock synchronized: yes\n\
              NTP service: active\n\
          RTC in local TZ: no\n";
        assert!(matches!(parse_timedatectl(status), OsSync::Synchronized(_)));
        let ancien = "      Local time: Tue 2018-03-06 10:00:00 CET\n\
  Network time on: yes\n\
 NTP synchronized: no\n\
  RTC in local TZ: no\n";
        assert_eq!(parse_timedatectl(ancien), OsSync::NotSynchronized);
        assert_eq!(parse_timedatectl(""), OsSync::Unknown);
        assert_eq!(
            parse_timedatectl("Failed to connect to bus: No such file or directory\n"),
            OsSync::Unknown
        );
    }

    #[test]
    fn interrogation_reelle_sans_panique() {
        let etat = os_clock_sync();
        eprintln!("synchronisation de l'OS : {etat:?}");
        assert!(run("une-commande-qui-n-existe-pas", &[]).is_none());
    }
}
