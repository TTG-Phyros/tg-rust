// SPDX-License-Identifier: GPL-2.0-only
//! Point d'entrée de `tg-cli`. La logique est dans la bibliothèque
//! (`tg_cli`) ; ce fichier ne fait que lire les options et afficher.

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;
use tg_cli::format::{quartz_text, report_json, report_text};
use tg_cli::{analyze_samples, quartz_samples, AnalyzeOptions, CliError};
use tg_core::results::Settings;
use tg_core::synth::{generate, generate_quartz, SynthParams};
use tg_core::wav::{read_wav, write_wav, WavFormat};

#[derive(Parser)]
#[command(
    name = "tg-cli",
    version,
    about = "Timegrapher en ligne de commande (portage Rust de tg)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Analyse un enregistrement WAV : marche, beat error, amplitude, BPH.
    Analyze {
        /// Fichier WAV à analyser.
        file: PathBuf,
        /// Cadence imposée, en bph (détection automatique sinon).
        #[arg(long)]
        bph: Option<u32>,
        /// Angle de levée, en degrés.
        #[arg(long, default_value_t = 52.0)]
        la: f64,
        /// Erreur de la carte son à corriger, en ppm.
        #[arg(long, default_value_t = 0.0)]
        cal_ppm: f64,
        /// Mode « light » de tg (moins de calcul).
        #[arg(long)]
        light: bool,
        /// Pas de rejeu, en secondes.
        #[arg(long, default_value_t = 0.5)]
        pas: f64,
        /// Sortie JSON sur une ligne.
        #[arg(long)]
        json: bool,
    },
    /// Génère un WAV de montre synthétique aux paramètres connus.
    Synth {
        /// Fichier WAV à écrire.
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 44100)]
        sr: u32,
        #[arg(long, default_value_t = 21600)]
        bph: u32,
        /// Marche, en s/j.
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        rate: f64,
        /// Beat error, en ms.
        #[arg(long, default_value_t = 0.0)]
        be: f64,
        /// Amplitude, en degrés.
        #[arg(long, default_value_t = 270.0)]
        amp: f64,
        /// Angle de levée, en degrés.
        #[arg(long, default_value_t = 52.0)]
        la: f64,
        /// Bruit (écart-type relatif au choc principal).
        #[arg(long, default_value_t = 0.01)]
        noise: f64,
        /// Durée, en secondes.
        #[arg(long, default_value_t = 30.0)]
        duration: f64,
        /// Erreur simulée de la carte son, en ppm.
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        card_ppm: f64,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Génère une montre à quartz (1 tic par seconde) au lieu d'une montre mécanique.
        #[arg(long)]
        quartz: bool,
    },
    /// Liste les micros (périphériques d'entrée) et leurs fréquences.
    Devices,
    /// Calibre la carte son à partir d'un enregistrement de montre à quartz.
    Quartz {
        /// Fichier WAV (montre à quartz posée sur le micro).
        file: PathBuf,
        /// Nombre de points de phase (900 dans tg, soit 15 min).
        #[arg(long, default_value_t = 900)]
        points: usize,
    },
}

fn run(cli: Cli) -> Result<(), CliError> {
    match cli.command {
        Command::Analyze {
            file,
            bph,
            la,
            cal_ppm,
            light,
            pas,
            json,
        } => {
            let w = read_wav(&file)?;
            let options = AnalyzeOptions {
                settings: Settings {
                    bph,
                    lift_angle_deg: la,
                    cal_ppm,
                    light,
                },
                step_s: pas,
            };
            let r = analyze_samples(&w.samples, w.sample_rate, &options)?;
            let name = file.display().to_string();
            if json {
                println!("{}", report_json(&name, &r));
            } else {
                print!("{}", report_text(&name, &r));
            }
        }
        Command::Synth {
            out,
            sr,
            bph,
            rate,
            be,
            amp,
            la,
            noise,
            duration,
            card_ppm,
            seed,
            quartz,
        } => {
            let samples = if quartz {
                generate_quartz(sr, duration, card_ppm, noise, seed)?
            } else {
                generate(&SynthParams {
                    sample_rate: sr,
                    bph,
                    rate_s_per_day: rate,
                    beat_error_ms: be,
                    amplitude_deg: amp,
                    lift_angle_deg: la,
                    noise_rms: noise,
                    duration_s: duration,
                    card_ppm,
                    seed,
                    ..SynthParams::default()
                })?
            };
            write_wav(&out, sr, &samples, WavFormat::Pcm16)?;
            println!(
                "Écrit : {} ({} échantillons à {sr} Hz)",
                out.display(),
                samples.len()
            );
        }
        Command::Devices => {
            let liste =
                tg_audio::list_input_devices().map_err(|e| CliError::Option(e.to_string()))?;
            if liste.is_empty() {
                println!("Aucun micro détecté.");
            }
            for d in liste {
                let freqs: Vec<String> = d.sample_rates.iter().map(u32::to_string).collect();
                println!(
                    "{}{} — {} canal(aux), {} Hz",
                    d.name,
                    if d.is_default { " (par défaut)" } else { "" },
                    d.max_channels,
                    freqs.join(", ")
                );
            }
        }
        Command::Quartz { file, points } => {
            let w = read_wav(&file)?;
            print!(
                "{}",
                quartz_text(&quartz_samples(&w.samples, w.sample_rate, points)?)
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Erreur : {e}");
            ExitCode::FAILURE
        }
    }
}
