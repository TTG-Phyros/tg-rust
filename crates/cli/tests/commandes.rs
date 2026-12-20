// SPDX-License-Identifier: GPL-2.0-only
//! Scénarios de bout en bout : on lance le binaire `tg-cli` comme un
//! utilisateur (synthèse d'un WAV puis analyse).

use std::process::Command;

fn tg() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tg-cli"))
}

fn tmp(nom: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("tg-cli-{}-{nom}", std::process::id()))
}

#[test]
fn synthese_puis_analyse() {
    // Préparation
    let wav = tmp("montre.wav");
    let s = tg()
        .args(["synth", "--out"])
        .arg(&wav)
        .args([
            "--bph",
            "28800",
            "--rate",
            "-8",
            "--be",
            "0.7",
            "--duration",
            "20",
            "--sr",
            "22050",
        ])
        .output()
        .unwrap();
    assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stderr));
    // Action
    let a = tg()
        .arg("analyze")
        .arg(&wav)
        .arg("--json")
        .output()
        .unwrap();
    // Assertion
    assert!(a.status.success());
    let out = String::from_utf8_lossy(&a.stdout);
    assert!(out.contains("\"bph\":28800"), "{out}");
    let rate: f64 = out
        .split("\"rate_s_per_day\":")
        .nth(1)
        .and_then(|r| r.split(',').next())
        .and_then(|r| r.parse().ok())
        .unwrap();
    assert!((rate + 8.0).abs() < 0.5, "{rate}");
    let texte = tg().arg("analyze").arg(&wav).output().unwrap();
    let texte = String::from_utf8_lossy(&texte.stdout);
    assert!(
        texte.contains("Marche") && texte.contains("28800 bph"),
        "{texte}"
    );
    let _ = std::fs::remove_file(&wav);
}

#[test]
fn quartz_de_bout_en_bout() {
    let wav = tmp("quartz.wav");
    let s = tg()
        .args([
            "synth",
            "--quartz",
            "--sr",
            "16000",
            "--duration",
            "90",
            "--card-ppm",
            "25",
            "--out",
        ])
        .arg(&wav)
        .output()
        .unwrap();
    assert!(s.status.success());
    let q = tg()
        .arg("quartz")
        .arg(&wav)
        .args(["--points", "45"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&q.stdout);
    assert!(out.contains("Erreur de la carte son"), "{out}");
    let _ = std::fs::remove_file(&wav);
}

#[test]
fn erreurs_propres() {
    let a = tg()
        .args(["analyze", "/n/existe/pas.wav"])
        .output()
        .unwrap();
    assert!(!a.status.success());
    assert!(String::from_utf8_lossy(&a.stderr).contains("Erreur"));
    let s = tg()
        .args(["synth", "--bph", "5", "--out"])
        .arg(tmp("x.wav"))
        .output()
        .unwrap();
    assert!(!s.status.success());
    let corrompu = tmp("corrompu.wav");
    std::fs::write(&corrompu, b"RIFF....WAVEfmt garbage").unwrap();
    let c = tg().arg("analyze").arg(&corrompu).output().unwrap();
    assert!(!c.status.success());
    let _ = std::fs::remove_file(&corrompu);
}

#[test]
fn liste_des_micros_sans_panique() {
    // Arrange / Act : la machine de test peut n'avoir aucune carte son
    let d = tg().arg("devices").output().unwrap();
    // Assert : soit une liste, soit une erreur propre, jamais une panique
    let sortie = String::from_utf8_lossy(&d.stdout);
    let erreur = String::from_utf8_lossy(&d.stderr);
    if d.status.success() {
        assert!(!sortie.trim().is_empty());
    } else {
        assert!(erreur.contains("Erreur"), "{erreur}");
    }
    assert!(!erreur.contains("panicked"));
}
