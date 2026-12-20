// SPDX-License-Identifier: GPL-2.0-only
//! Mise en forme des résultats : texte français (virgule décimale) et JSON.
//!
//! Les arrondis d'affichage suivent tg (`output_panel.c`) : marche à 1 s/j
//! dans l'interface, mais la ligne de commande donne une décimale de plus
//! pour les comparaisons ; beat error à 0,1 ms (0,01 ici) ; amplitude au
//! degré.
//!
//! ```
//! use tg_cli::format::{fr, signed_fr};
//! assert_eq!(fr(3.14159, 2), "3,14");
//! assert_eq!(signed_fr(5.0, 1), "+5,0");
//! assert_eq!(signed_fr(0.0, 1), "0,0");
//! ```

use crate::AnalyzeReport;
use tg_core::quartz::{QuartzState, QuartzStatus};

/// Nombre avec `decimals` décimales et virgule décimale. NaN et infini
/// donnent « --- ».
pub fn fr(x: f64, decimals: usize) -> String {
    if !x.is_finite() {
        return "---".into();
    }
    let s = format!("{x:.decimals$}");
    let s = if s.starts_with('-') && s[1..].chars().all(|c| c == '0' || c == '.') {
        s[1..].to_string()
    } else {
        s
    };
    s.replace('.', ",")
}

/// Comme [`fr`], avec un signe « + » devant les valeurs positives.
pub fn signed_fr(x: f64, decimals: usize) -> String {
    let s = fr(x, decimals);
    if x.is_finite() && !s.starts_with('-') && s.chars().any(|c| c.is_ascii_digit() && c != '0') {
        format!("+{s}")
    } else {
        s
    }
}

/// Rapport d'analyse lisible.
pub fn report_text(name: &str, r: &AnalyzeReport) -> String {
    let mut out = format!(
        "Fichier     : {name} ({} Hz, {} s)\n",
        r.sample_rate,
        fr(r.duration_s, 1)
    );
    match &r.measurement {
        None => out.push_str("Résultat    : aucune mesure (signal introuvable ou trop bruité)\n"),
        Some(m) => {
            let origine = if m.bph_guessed {
                "détectée"
            } else {
                "imposée"
            };
            out.push_str(&format!("Cadence     : {} bph ({origine})\n", m.bph));
            out.push_str(&format!(
                "Marche      : {} s/j\n",
                signed_fr(m.rate_s_per_day, 1)
            ));
            out.push_str(&format!("Beat error  : {} ms\n", fr(m.beat_error_ms, 2)));
            match m.amplitude_deg {
                Some(a) => out.push_str(&format!("Amplitude   : {}°\n", fr(a, 0))),
                None => out.push_str("Amplitude   : --- (non mesurable)\n"),
            }
        }
    }
    out.push_str(&format!("Signal      : {}/4\n", r.signal.max(0)));
    if let Some(s) = r.rate_spread(10) {
        out.push_str(&format!(
            "Stabilité   : ±{} s/j (écart-type des 10 dernières mesures)\n",
            fr(s, 2)
        ));
    }
    out.push_str(&format!("Battements  : {}\n", r.events));
    out
}

fn json_num(x: f64) -> String {
    if x.is_finite() {
        format!("{x}")
    } else {
        "null".into()
    }
}

/// Rapport d'analyse en JSON (une ligne).
pub fn report_json(name: &str, r: &AnalyzeReport) -> String {
    let esc = name.replace('\\', "\\\\").replace('"', "\\\"");
    let m = match &r.measurement {
        None => "null".to_string(),
        Some(m) => format!(
            "{{\"bph\":{},\"bph_guessed\":{},\"rate_s_per_day\":{},\"beat_error_ms\":{},\"amplitude_deg\":{},\"period_s\":{}}}",
            m.bph,
            m.bph_guessed,
            json_num(m.rate_s_per_day),
            json_num(m.beat_error_ms),
            m.amplitude_deg.map_or("null".into(), json_num),
            json_num(m.period_s)
        ),
    };
    format!(
        "{{\"file\":\"{esc}\",\"sample_rate\":{},\"duration_s\":{},\"signal\":{},\"events\":{},\"measurement\":{m}}}",
        r.sample_rate,
        json_num(r.duration_s),
        r.signal,
        r.events
    )
}

/// Résultat de calibration quartz lisible.
pub fn quartz_text(st: &QuartzStatus) -> String {
    match st.state {
        QuartzState::Acquiring => format!(
            "Calibration quartz incomplète : {} % des points acquis (enregistrement trop court ou montre non détectée).\n",
            st.percent
        ),
        QuartzState::Failed => format!(
            "Calibration quartz échouée : incertitude {} s/j, au-delà de 0,1 s/j.\n",
            fr(st.uncertainty_s_per_day.unwrap_or(f64::NAN), 3)
        ),
        QuartzState::Done => format!(
            "Erreur de la carte son : {} s/j ({} ppm), incertitude {} s/j\n",
            signed_fr(st.result_s_per_day.unwrap_or(f64::NAN), 2),
            signed_fr(st.result_ppm().unwrap_or(f64::NAN), 1),
            fr(st.uncertainty_s_per_day.unwrap_or(f64::NAN), 3)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SeriesPoint;
    use tg_core::results::Measurement;

    fn mesure() -> Measurement {
        Measurement {
            rate_s_per_day: -3.25,
            beat_error_ms: 0.456,
            amplitude_deg: Some(281.4),
            bph: 21600,
            bph_guessed: true,
            period_s: 1.0 / 3.0,
            sigma_s: 0.0,
            effective_sample_rate: 44100.0,
        }
    }

    #[test]
    fn nombres_francais() {
        assert_eq!(fr(1.25, 1), "1,2");
        assert_eq!(fr(-0.04, 1), "0,0");
        assert_eq!(fr(f64::NAN, 1), "---");
        assert_eq!(fr(f64::INFINITY, 1), "---");
        assert_eq!(signed_fr(-2.0, 0), "-2");
        assert_eq!(signed_fr(f64::NAN, 1), "---");
        assert_eq!(signed_fr(0.04, 1), "0,0");
    }

    #[test]
    fn rapport_texte_et_json() {
        let mut r = AnalyzeReport {
            sample_rate: 44100,
            duration_s: 20.0,
            signal: 4,
            measurement: Some(mesure()),
            series: vec![
                SeriesPoint {
                    t_s: 1.0,
                    signal: 4,
                    measurement: Some(mesure()),
                },
                SeriesPoint {
                    t_s: 2.0,
                    signal: 4,
                    measurement: Some(mesure()),
                },
            ],
            events: 12,
        };
        let t = report_text("a.wav", &r);
        assert!(t.contains("-3,2 s/j") || t.contains("-3,3 s/j"));
        assert!(t.contains("0,46 ms"));
        assert!(t.contains("281°"));
        assert!(t.contains("détectée"));
        assert!(t.contains("Stabilité"));
        let j = report_json("a\"b.wav", &r);
        assert!(j.contains("\"bph\":21600"));
        assert!(j.contains("a\\\"b.wav"));
        r.measurement.as_mut().unwrap().amplitude_deg = None;
        r.measurement.as_mut().unwrap().bph_guessed = false;
        assert!(report_text("a", &r).contains("non mesurable"));
        assert!(report_text("a", &r).contains("imposée"));
        assert!(report_json("a", &r).contains("\"amplitude_deg\":null"));
        r.measurement = None;
        r.signal = -2;
        assert!(report_text("a", &r).contains("aucune mesure"));
        assert!(report_text("a", &r).contains("0/4"));
        assert!(report_json("a", &r).contains("\"measurement\":null"));
    }

    #[test]
    fn texte_quartz() {
        let mut st = QuartzStatus {
            signal: 4,
            percent: 40,
            state: QuartzState::Acquiring,
            result_s_per_day: None,
            uncertainty_s_per_day: None,
        };
        assert!(quartz_text(&st).contains("40 %"));
        st.state = QuartzState::Failed;
        st.uncertainty_s_per_day = Some(0.5);
        assert!(quartz_text(&st).contains("0,500"));
        st.state = QuartzState::Done;
        st.result_s_per_day = Some(3.2);
        st.uncertainty_s_per_day = Some(0.02);
        assert!(quartz_text(&st).contains("+3,20 s/j"));
        assert!(quartz_text(&st).contains("+37,0 ppm"));
    }
}
