// SPDX-License-Identifier: GPL-2.0-only
//! Tests de parité : le générateur synthétique injecte des valeurs connues,
//! l'analyseur (port de tg) doit les retrouver.
//!
//! Tolérances en signal propre (bruit ≤ 2 % du choc principal) :
//! marche ±0,5 s/j, beat error ±0,1 ms, amplitude ±5°.

use tg_core::analyzer::Analyzer;
use tg_core::results::{Measurement, Settings};
use tg_core::synth::{generate, SynthParams};

/// (bph, marche s/j, beat error ms, amplitude °, angle de levée °, bruit, ppm carte)
pub const GRILLE: [(u32, f64, f64, f64, f64, f64, f64); 16] = [
    (21600, 0.0, 0.0, 270.0, 52.0, 0.01, 0.0),
    (21600, 12.3, 0.8, 220.0, 52.0, 0.02, 0.0),
    (21600, -4.0, 0.2, 300.0, 52.0, 0.01, 0.0),
    (28800, -25.0, 1.5, 300.0, 50.0, 0.01, 0.0),
    (28800, 8.0, 0.0, 250.0, 50.0, 0.02, 0.0),
    (28800, 0.0, 0.5, 200.0, 50.0, 0.01, 0.0),
    (18000, 45.0, 0.3, 250.0, 42.0, 0.01, 0.0),
    (18000, -15.0, 2.0, 210.0, 42.0, 0.02, 0.0),
    (36000, -7.0, 2.5, 280.0, 53.0, 0.02, 0.0),
    (36000, 2.0, 0.1, 230.0, 53.0, 0.01, 0.0),
    (19800, 3.3, 0.0, 200.0, 52.0, 0.02, 0.0),
    (25200, -60.0, 0.5, 310.0, 52.0, 0.01, 0.0),
    (25200, 60.0, 1.0, 260.0, 52.0, 0.01, 0.0),
    (43200, 1.0, 0.4, 260.0, 52.0, 0.01, 0.0),
    (17280, -2.0, 0.6, 240.0, 44.0, 0.01, 0.0),
    (21600, 5.0, 0.0, 270.0, 52.0, 0.01, 37.0),
];

fn mesurer(p: &SynthParams, s: &Settings) -> (i32, Option<Measurement>) {
    let sig = generate(p).expect("paramètres valides");
    let mut a = Analyzer::new(p.sample_rate, false).expect("fréquence valide");
    let r = a.analyze(&sig, sig.len() as u64, s);
    (r.signal, r.measurement(s))
}

#[test]
fn grille_de_parite() {
    let mut echecs = Vec::new();
    println!("| bph | marche inj. | mesurée | be inj. | mesuré | ampl. inj. | mesurée | signal |");
    for (i, &(bph, rate, be, amp, la, noise, ppm)) in GRILLE.iter().enumerate() {
        // Préparation
        let p = SynthParams {
            bph,
            rate_s_per_day: rate,
            beat_error_ms: be,
            amplitude_deg: amp,
            lift_angle_deg: la,
            noise_rms: noise,
            card_ppm: ppm,
            duration_s: 20.0,
            seed: 100 + i as u64,
            ..SynthParams::default()
        };
        let s = Settings {
            lift_angle_deg: la,
            cal_ppm: ppm,
            ..Settings::default()
        };
        // Action
        let (signal, m) = mesurer(&p, &s);
        // Assertion
        let Some(m) = m else {
            echecs.push(format!("cas {i} : aucune mesure"));
            continue;
        };
        let a = m.amplitude_deg.unwrap_or(f64::NAN);
        println!(
            "| {bph} | {rate:+.2} | {:+.2} | {be:.2} | {:.3} | {amp:.0} | {a:.1} | {signal} |",
            m.rate_s_per_day, m.beat_error_ms
        );
        if m.bph != bph {
            echecs.push(format!("cas {i} : bph {} au lieu de {bph}", m.bph));
        }
        if (m.rate_s_per_day - rate).abs() > 0.5 {
            echecs.push(format!(
                "cas {i} : marche {:.3} au lieu de {rate}",
                m.rate_s_per_day
            ));
        }
        if (m.beat_error_ms - be).abs() > 0.1 {
            echecs.push(format!(
                "cas {i} : beat error {:.3} au lieu de {be}",
                m.beat_error_ms
            ));
        }
        if a.is_nan() || (a - amp).abs() > 5.0 {
            echecs.push(format!("cas {i} : amplitude {a:.1} au lieu de {amp}"));
        }
        if signal < 3 {
            echecs.push(format!("cas {i} : signal {signal}"));
        }
    }
    assert!(echecs.is_empty(), "{echecs:#?}");
}

#[test]
fn bph_impose_identique_au_bph_devine() {
    let p = SynthParams {
        bph: 28800,
        rate_s_per_day: 10.0,
        duration_s: 20.0,
        ..SynthParams::default()
    };
    let auto = mesurer(&p, &Settings::default()).1.unwrap();
    let s = Settings {
        bph: Some(28800),
        ..Settings::default()
    };
    let impose = mesurer(&p, &s).1.unwrap();
    assert!(auto.bph_guessed && !impose.bph_guessed);
    assert!((auto.rate_s_per_day - impose.rate_s_per_day).abs() < 1e-9);
}

#[test]
fn carte_decalee_non_corrigee_fausse_la_marche() {
    // +37 ppm non corrigés : la marche apparaît décalée de −37 × 0,0864 s/j
    let p = SynthParams {
        card_ppm: 37.0,
        duration_s: 20.0,
        ..SynthParams::default()
    };
    let m = mesurer(&p, &Settings::default()).1.unwrap();
    assert!(
        (m.rate_s_per_day + 3.1968).abs() < 0.3,
        "{}",
        m.rate_s_per_day
    );
}

#[test]
fn mode_light() {
    // le mode light décime par 2 : on fournit directement le signal à 22 050 Hz
    let p = SynthParams {
        sample_rate: 22050,
        rate_s_per_day: -12.0,
        beat_error_ms: 1.0,
        duration_s: 12.0,
        ..SynthParams::default()
    };
    let sig = generate(&p).unwrap();
    let s = Settings {
        light: true,
        ..Settings::default()
    };
    let mut a = Analyzer::new(22050, true).unwrap();
    let m = a
        .analyze(&sig, sig.len() as u64, &s)
        .measurement(&s)
        .unwrap();
    assert!(
        (m.rate_s_per_day + 12.0).abs() < 1.0,
        "{}",
        m.rate_s_per_day
    );
    assert!((m.beat_error_ms - 1.0).abs() < 0.2, "{}", m.beat_error_ms);
}

#[test]
fn bruit_moyen_reste_mesurable() {
    // bruit à 10 % du choc principal : la marche reste juste
    let p = SynthParams {
        noise_rms: 0.1,
        rate_s_per_day: -3.0,
        duration_s: 20.0,
        ..SynthParams::default()
    };
    let (signal, m) = mesurer(&p, &Settings::default());
    let m = m.unwrap();
    println!(
        "bruit 0,1 : signal {signal}, marche {:.2}",
        m.rate_s_per_day
    );
    assert!((m.rate_s_per_day + 3.0).abs() < 0.5);
}

#[test]
fn bruit_tres_fort_degrade_le_signal() {
    // bruit égal au choc principal : pas de mesure fiable sur 16 s
    let p = SynthParams {
        noise_rms: 1.0,
        duration_s: 20.0,
        ..SynthParams::default()
    };
    let (signal, _) = mesurer(&p, &Settings::default());
    println!("bruit 1,0 : signal {signal}");
    assert!(signal < 4, "signal {signal}");
}

#[test]
fn signal_sature() {
    // écrêtage à ±0,3 (chocs à 0,5) : la marche reste mesurable
    let p = SynthParams {
        duration_s: 20.0,
        rate_s_per_day: 6.0,
        ..SynthParams::default()
    };
    let sig: Vec<f32> = generate(&p)
        .unwrap()
        .iter()
        .map(|v| v.clamp(-0.3, 0.3))
        .collect();
    let mut a = Analyzer::new(p.sample_rate, false).unwrap();
    let s = Settings::default();
    let m = a
        .analyze(&sig, sig.len() as u64, &s)
        .measurement(&s)
        .unwrap();
    assert!((m.rate_s_per_day - 6.0).abs() < 0.5);
}
