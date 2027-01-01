// SPDX-License-Identifier: GPL-2.0-only
//! Exports : tableau CSV (pour Excel en français) et rapport PDF.
//!
//! Le CSV utilise le point-virgule comme séparateur, la virgule décimale,
//! des fins de ligne CRLF et un BOM UTF-8, ce qu'Excel attend en France.
//!
//! Le PDF est produit par un petit générateur écrit à la main (PDF 1.4,
//! polices standard Helvetica et Helvetica-Bold en encodage WinAnsi), sans
//! dépendance. Les dates sont écrites en temps universel (UTC).
//!
//! ```
//! use tg_app::logique::export::{csv_sessions, rapport_pdf};
//! use tg_app::logique::historique::{Montre, Session};
//! let montre = Montre { nom: "Ma montre".into(), ..Montre::default() };
//! let sessions = [Session { date: 0, marche: 2.5, ..Session::default() }];
//! let csv = csv_sessions(&montre, &sessions);
//! assert!(csv.contains(";+2,5;"));
//! let pdf = rapport_pdf(&montre, &sessions, None, 0);
//! assert!(pdf.starts_with(b"%PDF-1.4"));
//! ```

use std::fmt::Write as _;
use std::path::Path;

use crate::logique::historique::{Montre, Session};
use crate::logique::positions::Resultats;

/// Date Unix (s) en texte « JJ/MM/AAAA HH:MM » (UTC).
// shortcut: UTC faute de base de fuseaux horaires ; passer à l'heure locale si une dépendance de dates est ajoutée.
pub fn date_texte(unix: i64) -> String {
    let jours = unix.div_euclid(86_400);
    let s = unix.rem_euclid(86_400);
    // Algorithme « civil_from_days » de Howard Hinnant.
    let z = jours + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let jour = doy - (153 * mp + 2) / 5 + 1;
    let mois = if mp < 10 { mp + 3 } else { mp - 9 };
    let an = yoe + era * 400 + i64::from(mois <= 2);
    format!(
        "{jour:02}/{mois:02}/{an:04} {:02}:{:02}",
        s / 3600,
        s % 3600 / 60
    )
}

/// Nombre à la française avec `dec` décimales ; `signe` force le `+`.
/// Une valeur non finie donne une chaîne vide.
fn nombre(v: f64, dec: usize, signe: bool) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let s = if signe {
        format!("{v:+.dec$}")
    } else {
        format!("{v:.dec$}")
    };
    s.replace('.', ",")
}

/// Échappe un champ CSV : entouré de guillemets (doublés à l'intérieur)
/// s'il contient `;`, `"` ou un retour à la ligne.
pub fn champ_csv(s: &str) -> String {
    if s.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Tableau CSV des sessions d'une montre (une ligne par session), avec BOM
/// UTF-8, séparateur `;`, virgule décimale et fins de ligne CRLF.
pub fn csv_sessions(montre: &Montre, sessions: &[Session]) -> String {
    let mut out = String::from("\u{FEFF}");
    out.push_str(
        "Date (UTC);Montre;Calibre;Mode;Position;Cadence (bph);Angle de levée (°);\
         Marche (s/j);Beat error (ms);Amplitude (°);Calibration (ppm);Notes;Détails\r\n",
    );
    for s in sessions {
        let champs = [
            date_texte(s.date),
            montre.nom.clone(),
            montre.calibre.clone().unwrap_or_default(),
            s.mode.texte().to_string(),
            s.position.clone().unwrap_or_default(),
            s.bph.to_string(),
            nombre(s.angle_levee, 1, false),
            nombre(s.marche, 1, true),
            nombre(s.beat_error, 2, false),
            s.amplitude.map(|a| nombre(a, 0, false)).unwrap_or_default(),
            nombre(s.cal_ppm, 2, true),
            s.notes.clone(),
            s.details.clone().unwrap_or_default(),
        ];
        let ligne: Vec<String> = champs.iter().map(|c| champ_csv(c)).collect();
        out.push_str(&ligne.join(";"));
        out.push_str("\r\n");
    }
    out
}

/// Écrit le CSV des sessions dans `chemin`.
///
/// # Erreurs
/// Erreur d'entrée-sortie si le fichier ne peut être écrit.
pub fn ecrire_csv(chemin: &Path, montre: &Montre, sessions: &[Session]) -> std::io::Result<()> {
    std::fs::write(chemin, csv_sessions(montre, sessions))
}

/// Octet WinAnsi (CP1252) d'un caractère, s'il existe.
fn winansi(c: char) -> Option<u8> {
    let code = c as u32;
    if (0x20..0x7F).contains(&code) || (0xA0..=0xFF).contains(&code) {
        return u8::try_from(code).ok();
    }
    Some(match c {
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8A,
        '‹' => 0x8B,
        'Œ' => 0x8C,
        'Ž' => 0x8E,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9A,
        '›' => 0x9B,
        'œ' => 0x9C,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        '−' => b'-',
        '\u{202F}' => 0xA0,
        _ => return None,
    })
}

/// Contenu d'une chaîne littérale PDF (sans les parenthèses) : `(`, `)` et
/// `\` échappés, caractères hors ASCII en octal WinAnsi, caractères sans
/// équivalent remplacés par `?`, caractères de contrôle par une espace.
pub fn chaine_pdf(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push(' '),
            c => match winansi(c) {
                Some(b) if b.is_ascii() => out.push(char::from(b)),
                Some(b) => {
                    let _ = write!(out, "\\{b:03o}");
                }
                None => out.push('?'),
            },
        }
    }
    out
}

const LARGEUR: f64 = 595.0; // A4, en points
const HAUTEUR: f64 = 842.0;
const MARGE: f64 = 50.0;

/// Mise en page séquentielle, de haut en bas, avec sauts de page.
struct Pdf {
    pages: Vec<String>,
    courante: String,
    y: f64,
}

impl Pdf {
    fn new() -> Pdf {
        Pdf {
            pages: Vec::new(),
            courante: String::new(),
            y: HAUTEUR - MARGE,
        }
    }

    fn nouvelle_page(&mut self) {
        self.pages.push(std::mem::take(&mut self.courante));
        self.y = HAUTEUR - MARGE;
    }

    /// Garantit `h` points libres sur la page, sinon change de page.
    fn place(&mut self, h: f64) {
        if self.y - h < MARGE && !self.courante.is_empty() {
            self.nouvelle_page();
        }
    }

    fn texte(&mut self, x: f64, y: f64, taille: f64, gras: bool, s: &str) {
        let police = if gras { "F2" } else { "F1" };
        let _ = writeln!(
            self.courante,
            "BT /{police} {taille} Tf {x:.1} {y:.1} Td ({}) Tj ET",
            chaine_pdf(s)
        );
    }

    /// Écrit une ligne à la marge et descend.
    fn ligne(&mut self, s: &str, taille: f64, gras: bool) {
        let h = taille * 1.4;
        self.place(h);
        self.y -= h;
        let y = self.y;
        self.texte(MARGE, y, taille, gras, s);
    }

    /// Écrit une ligne de tableau (colonnes aux abscisses `xs`).
    fn rangee(&mut self, xs: &[f64], cellules: &[String], taille: f64, gras: bool) {
        let h = taille * 1.5;
        self.place(h);
        self.y -= h;
        let y = self.y;
        for (x, c) in xs.iter().zip(cellules) {
            self.texte(*x, y, taille, gras, c);
        }
    }

    fn titre_section(&mut self, s: &str) {
        self.place(40.0);
        self.y -= 10.0;
        self.ligne(s, 13.0, true);
    }

    fn finir(mut self) -> Vec<u8> {
        if !self.courante.is_empty() || self.pages.is_empty() {
            self.nouvelle_page();
        }
        let n_pages = self.pages.len();
        let mut objets: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {n_pages} >>",
                (0..n_pages).map(|k| format!("{} 0 R", 5 + 2 * k)).collect::<Vec<_>>().join(" ")
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
                .into(),
        ];
        for (k, contenu) in self.pages.iter().enumerate() {
            objets.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {LARGEUR} {HAUTEUR}] \
                 /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
                6 + 2 * k
            ));
            objets.push(format!(
                "<< /Length {} >>\nstream\n{contenu}\nendstream",
                contenu.len()
            ));
        }
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::with_capacity(objets.len());
        for (i, o) in objets.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        let mut fin = format!("xref\n0 {}\n0000000000 65535 f \n", objets.len() + 1);
        for o in offsets {
            let _ = writeln!(fin, "{o:010} 00000 n ");
        }
        let _ = write!(
            fin,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objets.len() + 1
        );
        out.extend_from_slice(fin.as_bytes());
        out
    }
}

fn tronquer(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// Coupe un texte en lignes d'au plus `n` caractères (environ).
fn couper(s: &str, n: usize) -> Vec<String> {
    let mut lignes = Vec::new();
    for paragraphe in s.lines() {
        let mut l = String::new();
        for mot in paragraphe.split_whitespace() {
            if !l.is_empty() && l.chars().count() + 1 + mot.chars().count() > n {
                lignes.push(std::mem::take(&mut l));
            }
            if !l.is_empty() {
                l.push(' ');
            }
            l.push_str(mot);
        }
        lignes.push(l);
    }
    lignes
}

fn ou_tiret(s: String) -> String {
    if s.is_empty() {
        "–".into()
    } else {
        s
    }
}

/// Graphe de l'évolution de la marche (s/j) en fonction de la date.
fn graphe(pdf: &mut Pdf, serie: &[(i64, f64)]) {
    let points: Vec<(i64, f64)> = serie.iter().copied().filter(|p| p.1.is_finite()).collect();
    if points.len() < 2 {
        pdf.ligne(
            "Il faut au moins deux sessions pour tracer l'évolution.",
            10.0,
            false,
        );
        return;
    }
    let (h, l) = (150.0, LARGEUR - 2.0 * MARGE);
    pdf.place(h + 30.0);
    pdf.y -= h + 10.0;
    let (x0, y0) = (MARGE, pdf.y);
    let tmin = points.iter().map(|p| p.0).min().unwrap_or(0);
    let tmax = points.iter().map(|p| p.0).max().unwrap_or(0);
    let mmin = points.iter().map(|p| p.1).fold(0.0, f64::min);
    let mmax = points.iter().map(|p| p.1).fold(0.0, f64::max);
    let (mmin, mmax) = if mmax - mmin < 1.0 {
        (mmin - 1.0, mmax + 1.0)
    } else {
        (mmin, mmax)
    };
    let n = points.len();
    let px = |i: usize, t: i64| {
        if tmax > tmin {
            x0 + l * (t - tmin) as f64 / (tmax - tmin) as f64
        } else {
            x0 + l * i as f64 / (n - 1) as f64
        }
    };
    let py = |m: f64| y0 + h * (m - mmin) / (mmax - mmin);
    let c = &mut pdf.courante;
    let _ = writeln!(c, "q 0.5 w 0 0 0 RG {x0:.1} {y0:.1} {l:.1} {h:.1} re S");
    let _ = writeln!(
        c,
        "0.6 0.6 0.6 RG [3 3] 0 d {x0:.1} {:.1} m {:.1} {:.1} l S [] 0 d",
        py(0.0),
        x0 + l,
        py(0.0)
    );
    let _ = write!(c, "0 0.3 0.8 RG 1.5 w");
    for (i, (t, m)) in points.iter().enumerate() {
        let op = if i == 0 { "m" } else { "l" };
        let _ = write!(c, " {:.1} {:.1} {op}", px(i, *t), py(*m));
    }
    let _ = writeln!(c, " S Q");
    pdf.texte(
        x0 + 3.0,
        y0 + h - 10.0,
        8.0,
        false,
        &format!("{} s/j", nombre(mmax, 1, true)),
    );
    pdf.texte(
        x0 + 3.0,
        y0 + 3.0,
        8.0,
        false,
        &format!("{} s/j", nombre(mmin, 1, true)),
    );
    pdf.texte(x0, y0 - 11.0, 8.0, false, &date_texte(tmin));
    pdf.texte(x0 + l - 60.0, y0 - 11.0, 8.0, false, &date_texte(tmax));
    pdf.y -= 15.0;
}

/// Rapport PDF d'une montre : fiche, graphe d'évolution de la marche,
/// tableau des sessions et, si fournis, résultats multi-positions.
/// `genere_le` est la date de génération (s Unix).
pub fn rapport_pdf(
    montre: &Montre,
    sessions: &[Session],
    positions: Option<&Resultats>,
    genere_le: i64,
) -> Vec<u8> {
    let mut pdf = Pdf::new();
    pdf.ligne(&format!("Rapport de mesure : {}", montre.nom), 18.0, true);
    pdf.ligne(
        &format!("Généré le {} (UTC)", date_texte(genere_le)),
        9.0,
        false,
    );

    pdf.titre_section("Fiche de la montre");
    pdf.ligne(&format!("Nom : {}", montre.nom), 10.0, false);
    let calibre = montre
        .calibre
        .clone()
        .unwrap_or_else(|| "non renseigné".into());
    pdf.ligne(&format!("Calibre : {calibre}"), 10.0, false);
    pdf.ligne(
        &format!("Fiche créée le : {}", date_texte(montre.creee_le)),
        10.0,
        false,
    );
    if !montre.notes.trim().is_empty() {
        pdf.ligne("Notes :", 10.0, false);
        for l in couper(&montre.notes, 95) {
            pdf.ligne(&l, 10.0, false);
        }
    }

    pdf.titre_section("Évolution de la marche");
    let serie: Vec<(i64, f64)> = sessions.iter().map(|s| (s.date, s.marche)).collect();
    graphe(&mut pdf, &serie);

    pdf.titre_section(&format!("Sessions de mesure ({})", sessions.len()));
    if sessions.is_empty() {
        pdf.ligne("Aucune session enregistrée.", 10.0, false);
    } else {
        let xs = [MARGE, 135.0, 205.0, 310.0, 360.0, 425.0, 495.0];
        let entetes = [
            "Date",
            "Mode",
            "Position",
            "bph",
            "Marche (s/j)",
            "Beat (ms)",
            "Ampl. (°)",
        ];
        pdf.rangee(&xs, &entetes.map(String::from), 9.0, true);
        for s in sessions {
            let cellules = [
                date_texte(s.date),
                s.mode.texte().to_string(),
                tronquer(s.position.as_deref().unwrap_or("–"), 18),
                s.bph.to_string(),
                ou_tiret(nombre(s.marche, 1, true)),
                ou_tiret(nombre(s.beat_error, 2, false)),
                ou_tiret(s.amplitude.map(|a| nombre(a, 0, false)).unwrap_or_default()),
            ];
            pdf.rangee(&xs, &cellules, 9.0, false);
            if !s.notes.trim().is_empty() {
                pdf.ligne(
                    &format!("    Note : {}", tronquer(s.notes.trim(), 100)),
                    8.0,
                    false,
                );
            }
        }
    }

    if let Some(r) = positions {
        pdf.titre_section("Test multi-positions");
        let xs = [MARGE, 190.0, 260.0, 350.0, 440.0];
        let entetes = [
            "Position",
            "Mesures",
            "Marche (s/j)",
            "Beat (ms)",
            "Ampl. (°)",
        ];
        pdf.rangee(&xs, &entetes.map(String::from), 9.0, true);
        let opt = |v: Option<f64>, dec: usize, signe: bool| {
            ou_tiret(v.map(|v| nombre(v, dec, signe)).unwrap_or_default())
        };
        for p in &r.par_position {
            let cellules = [
                format!("{} ({})", p.position.libelle(), p.position.abreviation()),
                p.nb_mesures.to_string(),
                opt(p.marche, 1, true),
                opt(p.beat_error, 2, false),
                opt(p.amplitude, 0, false),
            ];
            pdf.rangee(&xs, &cellules, 9.0, false);
        }
        pdf.y -= 6.0;
        pdf.ligne(
            &format!("Marche moyenne : {} s/j", opt(r.marche_moyenne, 1, true)),
            10.0,
            false,
        );
        pdf.ligne(
            &format!(
                "Écart maximal entre positions : {} s/j",
                opt(r.ecart_max, 1, false)
            ),
            10.0,
            false,
        );
        pdf.ligne(
            &format!(
                "Écart horizontal − vertical : {} s/j",
                opt(r.ecart_horizontal_vertical, 1, true)
            ),
            10.0,
            false,
        );
        pdf.ligne(
            &format!(
                "Chute d'amplitude de l'horizontale à la verticale : {}°",
                opt(r.chute_amplitude, 0, false)
            ),
            10.0,
            false,
        );
    }
    pdf.finir()
}

/// Écrit le rapport PDF dans `chemin`.
///
/// # Erreurs
/// Erreur d'entrée-sortie si le fichier ne peut être écrit.
pub fn ecrire_rapport_pdf(
    chemin: &Path,
    montre: &Montre,
    sessions: &[Session],
    positions: Option<&Resultats>,
    genere_le: i64,
) -> std::io::Result<()> {
    std::fs::write(chemin, rapport_pdf(montre, sessions, positions, genere_le))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logique::historique::Mode;
    use crate::logique::positions::Position;
    use tg_core::results::Measurement;

    fn montre() -> Montre {
        Montre {
            id: 1,
            nom: "Montre de papa".into(),
            calibre: Some("ETA 2824-2".into()),
            notes: "Révisée en 2019 ; bracelet changé.".into(),
            creee_le: 1_700_000_000,
            ..Montre::default()
        }
    }

    fn session(date: i64, marche: f64) -> Session {
        Session {
            id: 0,
            montre_id: 1,
            date,
            mode: Mode::Simple,
            position: Some("Cadran en haut".into()),
            bph: 28800,
            angle_levee: 50.0,
            marche,
            beat_error: 0.35,
            amplitude: Some(275.4),
            cal_ppm: 1.25,
            notes: String::new(),
            details: None,
        }
    }

    fn trouve(h: &[u8], aiguille: &[u8]) -> Option<usize> {
        h.windows(aiguille.len()).position(|w| w == aiguille)
    }

    /// Vérifie la structure : en-tête, xref aux offsets exacts, longueurs de
    /// flux, fin de fichier. Renvoie le nombre de pages.
    fn verifier_pdf(pdf: &[u8]) -> usize {
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let texte = String::from_utf8_lossy(pdf);
        let sx = texte.rfind("startxref\n").unwrap();
        let off: usize = texte[sx + 10..].lines().next().unwrap().parse().unwrap();
        assert!(pdf[off..].starts_with(b"xref\n0 "));
        let xref = String::from_utf8_lossy(&pdf[off..]).to_string();
        let mut lignes = xref.lines().skip(1);
        let n: usize = lignes
            .next()
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(lignes.next().unwrap(), "0000000000 65535 f ");
        for i in 1..n {
            let l = lignes.next().unwrap();
            assert_eq!(l.len(), 19);
            let o: usize = l[..10].parse().unwrap();
            assert!(
                pdf[o..].starts_with(format!("{i} 0 obj\n").as_bytes()),
                "objet {i}"
            );
        }
        assert!(xref.contains(&format!("/Size {n} ")));
        // Longueurs de flux
        let mut pos = 0;
        while let Some(p) = trouve(&pdf[pos..], b"/Length ") {
            let debut = pos + p + 8;
            let fin = debut + trouve(&pdf[debut..], b" >>\nstream\n").unwrap();
            let len: usize = std::str::from_utf8(&pdf[debut..fin])
                .unwrap()
                .parse()
                .unwrap();
            let data = fin + 11;
            assert!(pdf[data + len..].starts_with(b"\nendstream"));
            pos = data + len;
        }
        let pages = texte.matches("/Type /Page /Parent").count();
        assert!(texte.contains(&format!("/Count {pages} ")));
        pages
    }

    #[test]
    fn dates() {
        assert_eq!(date_texte(0), "01/01/1970 00:00");
        assert_eq!(date_texte(1_700_000_000), "14/11/2023 22:13");
        assert_eq!(date_texte(-1), "31/12/1969 23:59");
        assert_eq!(date_texte(951_782_400), "29/02/2000 00:00");
    }

    #[test]
    fn nombres_et_champs() {
        assert_eq!(nombre(2.345, 2, false), "2,35");
        assert_eq!(nombre(-0.5, 1, true), "-0,5");
        assert_eq!(nombre(3.0, 1, true), "+3,0");
        assert_eq!(nombre(f64::NAN, 1, true), "");
        assert_eq!(champ_csv("simple"), "simple");
        assert_eq!(champ_csv("a;b"), "\"a;b\"");
        assert_eq!(champ_csv("dit \"oui\""), "\"dit \"\"oui\"\"\"");
        assert_eq!(champ_csv("deux\nlignes"), "\"deux\nlignes\"");
    }

    #[test]
    fn csv_complet() {
        // Préparation
        let mut s2 = session(1_700_086_400, -3.25);
        s2.mode = Mode::Multipositions;
        s2.position = None;
        s2.amplitude = None;
        s2.notes = "posée ; \"à plat\"\nle soir".into();
        s2.details = Some("CH +1".into());
        // Action
        let csv = csv_sessions(&montre(), &[session(1_700_000_000, 4.0), s2]);
        // Assertion
        assert!(csv.starts_with('\u{FEFF}'));
        let lignes: Vec<&str> = csv.trim_start_matches('\u{FEFF}').split("\r\n").collect();
        assert_eq!(lignes.len(), 4); // en-tête, 2 sessions, fin vide
        assert!(lignes[0].starts_with("Date (UTC);Montre;Calibre;Mode;"));
        assert_eq!(lignes[0].split(';').count(), 13);
        assert_eq!(
            lignes[1],
            "14/11/2023 22:13;Montre de papa;ETA 2824-2;simple;Cadran en haut;28800;50,0;+4,0;0,35;275;+1,25;;"
        );
        assert!(lignes[2].contains(";multipositions;;28800;50,0;-3,2;0,35;;+1,25;\"posée ; \"\"à plat\"\"\nle soir\";CH +1"));
        assert_eq!(lignes[3], "");
    }

    #[test]
    fn csv_vide_et_valeurs_non_finies() {
        // Action
        let vide = csv_sessions(&Montre::default(), &[]);
        let nan = csv_sessions(&Montre::default(), &[session(0, f64::NAN)]);
        // Assertion
        assert_eq!(vide.matches("\r\n").count(), 1);
        assert!(nan.contains(";28800;50,0;;0,35;"));
    }

    #[test]
    fn encodage_winansi() {
        assert_eq!(
            chaine_pdf("é è à ç ù ô"),
            "\\351 \\350 \\340 \\347 \\371 \\364"
        );
        assert_eq!(chaine_pdf("° ± É"), "\\260 \\261 \\311");
        assert_eq!(chaine_pdf("(a) \\ b"), "\\(a\\) \\\\ b");
        assert_eq!(chaine_pdf("€ – … œ ’"), "\\200 \\226 \\205 \\234 \\222");
        assert_eq!(chaine_pdf("a\nb\tc"), "a b c");
        assert_eq!(chaine_pdf("日本 🙂"), "?? ?");
        assert_eq!(chaine_pdf("−3"), "-3");
    }

    #[test]
    fn rapport_complet() {
        // Préparation
        let sessions = [
            session(1_700_000_000, 4.0),
            session(1_700_500_000, -2.0),
            session(1_701_000_000, 6.5),
        ];
        let m = |r: f64, a: f64| Measurement {
            rate_s_per_day: r,
            beat_error_ms: 0.3,
            amplitude_deg: Some(a),
            bph: 28800,
            bph_guessed: false,
            period_s: 0.25,
            sigma_s: 0.0,
            effective_sample_rate: 44100.0,
        };
        let ch = [m(3.0, 290.0)];
        let cob = [m(-2.0, 250.0)];
        let r = Resultats::calculer([
            (Position::CadranHaut, &ch[..]),
            (Position::CouronneBas, &cob[..]),
            (Position::CouronneGauche, &[][..]),
        ]);
        // Action
        let pdf = rapport_pdf(&montre(), &sessions, Some(&r), 1_702_000_000);
        // Assertion
        assert_eq!(verifier_pdf(&pdf), 1);
        let t = String::from_utf8_lossy(&pdf);
        assert!(t.contains("(Rapport de mesure : Montre de papa)"));
        assert!(t.contains("(G\\351n\\351r\\351 le "));
        assert!(t.contains("(Calibre : ETA 2824-2)"));
        assert!(t.contains("R\\351vis\\351e en 2019"));
        assert!(t.contains("(Ampl. \\(\\260\\))"));
        assert!(t.contains("(+6,5)"));
        assert!(t.contains("(Couronne en bas \\(CoB\\))"));
        assert!(t.contains("(\\311cart maximal entre positions : 5,0 s/j)"));
        assert!(t.contains("(Chute d'amplitude de l'horizontale \\340 la verticale : 40\\260)"));
        assert!(t.contains(" re S"));
        assert!(t.contains(" l S Q"));
        assert!(t.contains("/BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding"));
    }

    #[test]
    fn rapport_vide() {
        // Action
        let pdf = rapport_pdf(&Montre::default(), &[], None, 0);
        // Assertion
        assert_eq!(verifier_pdf(&pdf), 1);
        let t = String::from_utf8_lossy(&pdf);
        assert!(t.contains("(Aucune session enregistr\\351e.)"));
        assert!(t.contains("deux sessions"));
        assert!(t.contains("non renseign\\351"));
        assert!(!t.contains("multi-positions"));
    }

    #[test]
    fn rapport_multipage() {
        // Préparation
        let mut sessions: Vec<Session> = (0..150)
            .map(|i| session(1_700_000_000 + i * 86_400, (i % 7) as f64))
            .collect();
        sessions[3].notes = "Note longue ".repeat(20);
        let mut m = montre();
        m.notes = "mot ".repeat(200);
        // Action
        let pdf = rapport_pdf(&m, &sessions, None, 0);
        // Assertion
        assert!(verifier_pdf(&pdf) >= 3);
        assert!(String::from_utf8_lossy(&pdf).contains("Note longue Note"));
    }

    #[test]
    fn graphe_dates_identiques() {
        // Préparation : toutes les sessions à la même date, même marche.
        let sessions = [session(5, 1.0), session(5, 1.0)];
        // Action
        let pdf = rapport_pdf(&montre(), &sessions, None, 0);
        // Assertion
        verifier_pdf(&pdf);
        assert!(String::from_utf8_lossy(&pdf).contains(" l S Q"));
    }

    #[test]
    fn decoupage_et_troncature() {
        assert_eq!(couper("a bb ccc", 4), vec!["a bb", "ccc"]);
        assert_eq!(couper("x\ny", 10), vec!["x", "y"]);
        assert_eq!(tronquer("abcdef", 4), "abc…");
        assert_eq!(tronquer("abc", 4), "abc");
    }

    #[test]
    fn ecriture_fichiers() {
        // Préparation
        let dir = std::env::temp_dir().join(format!("tg-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Action
        ecrire_csv(&dir.join("a.csv"), &montre(), &[session(0, 1.0)]).unwrap();
        ecrire_rapport_pdf(&dir.join("a.pdf"), &montre(), &[], None, 0).unwrap();
        // Assertion
        assert!(std::fs::read(dir.join("a.csv"))
            .unwrap()
            .starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(std::fs::read(dir.join("a.pdf"))
            .unwrap()
            .starts_with(b"%PDF-1.4"));
        assert!(ecrire_csv(&dir.join("absent").join("x.csv"), &montre(), &[]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
