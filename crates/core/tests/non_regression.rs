// SPDX-License-Identifier: GPL-2.0-only
//! Tests de non-régression sur des WAV figés (`tests/fixtures/`), produits
//! une fois par le générateur synthétique (voir `fixtures/LISEZMOI.md`).
//! Pour les régénérer : `cargo test -p tg-core --test non_regression -- --ignored`.

use std::path::PathBuf;
use tg_core::analyzer::Analyzer;
use tg_core::quartz::{QuartzCalibrator, QuartzState};
use tg_core::results::Settings;
use tg_core::synth::{generate, generate_quartz, SynthParams};
use tg_core::wav::{read_wav, write_wav, WavFormat};

struct Fixture {
    fichier: &'static str,
    bph: u32,
    rate: f64,
    be: f64,
    amp: f64,
    la: f64,
    noise: f64,
}

const MONTRES: [Fixture; 3] = [
    Fixture {
        fichier: "montre_21600_p5.wav",
        bph: 21600,
        rate: 5.0,
        be: 0.5,
        amp: 280.0,
        la: 52.0,
        noise: 0.02,
    },
    Fixture {
        fichier: "montre_28800_m12.wav",
        bph: 28800,
        rate: -12.0,
        be: 1.2,
        amp: 240.0,
        la: 50.0,
        noise: 0.02,
    },
    Fixture {
        fichier: "montre_18000_p30.wav",
        bph: 18000,
        rate: 30.0,
        be: 0.0,
        amp: 220.0,
        la: 42.0,
        noise: 0.01,
    },
];
const QUARTZ: &str = "quartz_16k_p37ppm.wav";

fn chemin(nom: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(nom)
}

#[test]
#[ignore = "régénère les fichiers figés"]
fn generer_fixtures() {
    for f in &MONTRES {
        let p = SynthParams {
            sample_rate: 22050,
            bph: f.bph,
            rate_s_per_day: f.rate,
            beat_error_ms: f.be,
            amplitude_deg: f.amp,
            lift_angle_deg: f.la,
            noise_rms: f.noise,
            duration_s: 20.0,
            seed: 7,
            ..SynthParams::default()
        };
        write_wav(
            &chemin(f.fichier),
            22050,
            &generate(&p).unwrap(),
            WavFormat::Pcm16,
        )
        .unwrap();
    }
    let q = generate_quartz(16000, 60.0, 37.0, 0.01, 9).unwrap();
    write_wav(&chemin(QUARTZ), 16000, &q, WavFormat::Pcm16).unwrap();
}

#[test]
fn montres_figees() {
    for f in &MONTRES {
        // Préparation
        let w = read_wav(&chemin(f.fichier)).expect(f.fichier);
        let s = Settings {
            lift_angle_deg: f.la,
            ..Settings::default()
        };
        let mut a = Analyzer::new(w.sample_rate, false).unwrap();
        // Action
        let r = a.analyze(&w.samples, w.samples.len() as u64, &s);
        let m = r.measurement(&s).expect(f.fichier);
        // Assertion
        assert_eq!(r.signal, 4, "{}", f.fichier);
        assert_eq!(m.bph, f.bph);
        assert!(
            (m.rate_s_per_day - f.rate).abs() < 0.5,
            "{} : {}",
            f.fichier,
            m.rate_s_per_day
        );
        assert!(
            (m.beat_error_ms - f.be).abs() < 0.1,
            "{} : {}",
            f.fichier,
            m.beat_error_ms
        );
        let amp = m.amplitude_deg.expect("amplitude");
        assert!((amp - f.amp).abs() < 5.0, "{} : {amp}", f.fichier);
    }
}

#[test]
fn quartz_fige() {
    let w = read_wav(&chemin(QUARTZ)).unwrap();
    let sr = w.sample_rate as usize;
    let mut c = QuartzCalibrator::with_size(w.sample_rate, false, 40).unwrap();
    let mut st = c.status();
    let mut fin = 2 * sr;
    while fin <= w.samples.len() {
        st = c.analyze(
            &w.samples[fin.saturating_sub(c.max_window())..fin],
            fin as u64,
        );
        fin += sr;
    }
    assert_eq!(st.state, QuartzState::Done, "{st:?}");
    let ppm = st.result_ppm().unwrap();
    assert!((ppm - 37.0).abs() < 3.0, "{ppm}");
}
