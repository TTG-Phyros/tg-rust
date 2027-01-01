# Contrats d'interface entre crates

Ces contrats permettent d'écrire les crates en parallèle. Tout changement
de signature se fait ici d'abord.

Règles communes : en-tête `// SPDX-License-Identifier: GPL-2.0-only`,
rustdoc en français pour tout élément public (unités, erreurs, exemple
compilable par module), aucun `unwrap`/`expect`/`panic!` hors des tests,
types d'erreur publics implémentant `std::error::Error`, tests
`#[cfg(test)] mod tests` avec organisation préparation / action / assertion
et cas limites (vide, NaN, infini, durée nulle, fréquence aberrante, pertes,
sauts d'horloge).

## Base de temps commune

`tg_core::clock::mono_now_s() -> f64` : secondes monotones depuis l'origine du
processus. `tg_core::clock::instant_to_mono_s(Instant) -> f64`. La capture
audio et la calibration NTP horodatent **toutes deux** dans cette base.

## tg-core (fait)

- `analyzer::Analyzer::new(sample_rate, light)`, `.analyze(recent, timestamp, &Settings) -> Analysis`,
  `.max_window()`, `.events()`, `.clear_events()`, `.reset()`.
- `results::{Settings, Measurement, compute, ppm_to_s_per_day, s_per_day_to_ppm, amplitude_to_time}`.
- `quartz::{QuartzCalibrator, QuartzStatus, QuartzState, CAL_DATA_SIZE}`.
- `stream::{mix_to_mono, Decimator, SampleHistory}`.
- `synth::{SynthParams, generate, generate_quartz, Rng}`.
- `wav::{read_wav, write_wav, WavRecorder, WavAudio, WavFormat, WavError}`.

## tg-audio (capture cpal)

Dépendances : `tg-core`, `cpal`.

```rust
pub struct DeviceInfo { pub name: String, pub is_default: bool, pub sample_rates: Vec<u32>, pub max_channels: u16 }
pub fn list_input_devices() -> Result<Vec<DeviceInfo>, AudioError>;
pub fn default_input_device_name() -> Option<String>;

pub struct CaptureConfig { pub device: Option<String>, pub sample_rate: Option<u32> }
// device None = entrée par défaut ; sample_rate None = 44 100 Hz si possible, sinon la fréquence par défaut.

pub struct BlockStamp { pub frames_total: u64, pub mono_s: f64 }
// après le bloc : trames reçues depuis le démarrage, et instant monotone (base commune) du callback.

pub enum IntegrityEvent {
    Gap { at_frames: u64, missing_s: f64 },   // trou détecté dans les horodatages (capture ou monotone)
    StreamError(String),                      // erreur signalée par cpal (overrun, périphérique perdu…)
}

pub struct CaptureData { pub samples: Vec<f32>, pub stamps: Vec<BlockStamp>, pub events: Vec<IntegrityEvent> }

pub struct Capture;   // flux démarré ; s'arrête au Drop
impl Capture {
    pub fn start(cfg: &CaptureConfig) -> Result<Capture, AudioError>;
    pub fn device_name(&self) -> &str;
    pub fn sample_rate(&self) -> u32;
    pub fn channels(&self) -> u16;
    pub fn drain(&self) -> CaptureData;       // échantillons MONO (somme des 2 premiers canaux, comme tg) reçus depuis l'appel précédent
    pub fn frames_total(&self) -> u64;
}

pub enum AudioError { NoDevice, DeviceNotFound(String), UnsupportedConfig(String), Backend(String) }
```

Modules purs (testés sans matériel) :
- `timing::GapDetector` : reçoit `(frames_in_block, mono_s, capture_s: Option<f64>)` et
  signale un `Gap` quand le temps écoulé dépasse la durée des trames reçues de plus de
  `max(50 ms, 3 × durée moyenne d'un bloc)`. Le temps est celui de l'horodatage de capture
  cpal s'il est valable, sinon l'horloge monotone.
- `level::LevelMeter` : niveau RMS et crête (dBFS), taux d'écrêtage
  (|x| ≥ 0,99), et `assess(&LevelStats) -> SignalQuality { Ok, TooWeak, Clipping, TooNoisy }`
  (seuils documentés, en constantes).

## tg-calib (calibration NTP et quartz)

Dépendances : `tg-core`, `serde`, `toml`. Réseau : `std::net::UdpSocket` (SNTP, RFC 4330).

```rust
pub struct NtpSample { pub server: String, pub mono_s: f64, pub offset_s: f64, pub delay_s: f64 }
// offset = temps de référence − (ancre + mono), au milieu de l'échange ; delay = aller-retour.

pub trait TimeSource { fn query(&mut self) -> Result<NtpSample, CalibError>; fn label(&self) -> String; }
pub struct SntpClient { /* serveurs, délai d'attente, ancre système ↔ monotone */ }
impl SntpClient { pub fn new(servers: Vec<String>, timeout: Duration) -> Self; }
impl TimeSource for SntpClient {}
pub struct SystemClockSource; // repli hors ligne : offset = horloge système − (ancre + mono), délai fictif paramétrable
pub fn best_of_burst(src: &mut dyn TimeSource, n: usize) -> Result<NtpSample, CalibError>; // plus petit délai

pub enum OsSync { Synchronized(String), NotSynchronized, Unknown }
pub fn os_clock_sync() -> OsSync;   // timedatectl (Linux) / w32tm /query /status (Windows)
pub fn parse_timedatectl(out: &str) -> OsSync; pub fn parse_w32tm(out: &str) -> OsSync;

pub mod regression { pub struct Fit { pub slope: f64, pub intercept: f64, pub slope_se: f64, pub n: usize, pub rms_residual: f64 }
                     pub fn linear_fit(x: &[f64], y: &[f64]) -> Option<Fit>; pub fn weighted_fit(x, y, sigma) -> Option<Fit>; }

pub struct NtpCalibConfig { pub nominal_rate: u32, pub target_s_per_day: f64 /*0.3*/, pub burst_interval_s: f64 /*300*/,
                            pub burst_size: usize /*8*/, pub max_duration_s: f64 /*7200*/ }
pub enum SessionState { Running, Converged, Invalid(String) }
pub struct Estimate { pub ppm: f64, pub s_per_day: f64, pub uncertainty_ppm: f64, pub uncertainty_s_per_day: f64,
                      pub elapsed_s: f64, pub progress: f64, pub ntp_points: usize, pub state: SessionState }
// incertitude = intervalle à 95 % (2σ) ; elle combine résidus de la régression audio, écarts NTP et délais aller-retour.

pub struct NtpCalibration;
impl NtpCalibration {
    pub fn new(cfg: NtpCalibConfig) -> Self;
    pub fn on_audio(&mut self, stamps: &[BlockStamp-like (frames_total, mono_s)]);
    pub fn on_ntp(&mut self, s: NtpSample);           // détecte les sauts d'horloge
    pub fn on_integrity_problem(&mut self, what: &str); // perte d'échantillons → Invalid
    pub fn estimate(&self) -> Option<Estimate>;
    pub fn needs_burst(&self, mono_now: f64) -> bool;
    pub fn expected_end(&self, mono_now: f64) -> Option<f64>; // fin prévue (base monotone), None avant la 1re salve
}

pub enum CalibMethod { Ntp, SystemClock, Quartz, Manual }
pub struct CalibrationRecord { pub device: String, pub sample_rate: u32, pub ppm: f64, pub uncertainty_ppm: f64,
                               pub date_unix: i64, pub method: CalibMethod }
pub struct CalibrationStore;  // fichier TOML
impl CalibrationStore { pub fn load(path) -> Result<Self, CalibError>; pub fn save(&self, path) -> Result<(), CalibError>;
    pub fn get(&self, device, rate) -> Option<&CalibrationRecord>; pub fn set(&mut self, rec);
    pub fn needs_recalibration(rec, now_unix, max_age_days) -> bool; }
pub mod quartz { pub use tg_core::quartz::*; pub fn record_from_quartz(status, device, rate, now) -> Option<CalibrationRecord>; }
```

Le crate `calib` ne dépend pas de `audio` : il reçoit des paires
`(frames_total, mono_s)` (type `AudioStamp` défini dans `calib`).

## tg-app (egui)

Utilise les trois crates. La logique pure (diagnostic, calibres, multi-positions,
historique, exports, géométrie de la bande papier, textes) vit dans des modules
sans egui, testés unitairement.
