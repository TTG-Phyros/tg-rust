// SPDX-License-Identifier: GPL-2.0-only
//! Traitement d'une fenêtre d'analyse : filtrage, autocorrélation, période,
//! tic et tac, amplitude, localisation des battements.
//!
//! Port fidèle de `legacy/src/algo.c` (`prepare_data()`, `noise_suppressor()`,
//! `peak_detector()`, `estimate_period()`, `compute_period()`,
//! `compute_phase()`, `compute_waveform()`, `prepare_waveform()`, `smooth()`,
//! `compute_parameters()`, `compute_amplitude()`, `locate_events()`,
//! `process()`). Les constantes, seuils et arrondis sont ceux de tg ; seules
//! les lectures hors tableau du C deviennent des échecs propres
//! (cf. `docs/DECISIONS.md`, D-02).
//!
//! Toutes les positions sont en **échantillons** et la période désigne deux
//! battements (tic + tac).
//!
//! ```
//! use tg_core::dsp::{StepInput, StepProcessor};
//! use tg_core::synth::{generate, SynthParams};
//!
//! let p = SynthParams { duration_s: 5.0, ..SynthParams::default() };
//! let signal = generate(&p).unwrap();
//! let mut step = StepProcessor::new(p.sample_rate, 2 * p.sample_rate as usize).unwrap();
//! step.load(&signal);
//! let ok = step.process(&StepInput { timestamp: signal.len() as u64, ..StepInput::default() });
//! assert!(ok);
//! let r = step.result().unwrap();
//! // 21 600 bph : deux battements = 1/3 s
//! assert!((r.period / p.sample_rate as f64 - 1.0 / 3.0).abs() < 1e-3);
//! ```

use crate::filter::Biquad;
use crate::stats::{quickselect, tmean, vmax};
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f64::consts::PI;
use std::fmt;
use std::sync::Arc;

/// Fréquence de coupure des filtres, en Hz (`FILTER_CUTOFF` de tg).
pub const FILTER_CUTOFF_HZ: f64 = 3000.0;
/// Nombre maximal d'événements rendus par une analyse (`EVENTS_MAX`).
pub const EVENTS_MAX: usize = 100;
/// Période maximale acceptée, en fraction de la fréquence d'échantillonnage
/// (s). tg rejette toute période ≥ 0,5 s (`legacy/src/algo.c`, « Detected
/// period too long »), ce qui exclut 12 000 bph et une montre à 14 400 bph
/// qui retarde ; on accepte jusqu'à 0,65 s (cf. D-13).
pub const MAX_PERIOD_FRACTION: f64 = 0.65;
/// Fréquence d'échantillonnage minimale acceptée, en Hz (le filtre à 3 kHz
/// exige plus de 6 kHz ; on garde une marge).
pub const MIN_SAMPLE_RATE: u32 = 8000;
/// Fréquence d'échantillonnage maximale acceptée, en Hz.
pub const MAX_SAMPLE_RATE: u32 = 384_000;

/// Erreurs de construction d'une fenêtre d'analyse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DspError {
    /// Fréquence d'échantillonnage hors de
    /// [`MIN_SAMPLE_RATE`, `MAX_SAMPLE_RATE`] (Hz).
    InvalidSampleRate(u32),
    /// Fenêtre plus courte qu'une seconde : (échantillons demandés,
    /// minimum).
    WindowTooShort(usize, usize),
}

impl fmt::Display for DspError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DspError::InvalidSampleRate(sr) => {
                write!(f, "fréquence d'échantillonnage invalide : {sr} Hz")
            }
            DspError::WindowTooShort(n, min) => {
                write!(f, "fenêtre trop courte : {n} échantillons (minimum {min})")
            }
        }
    }
}

impl std::error::Error for DspError {}

/// Vérifie qu'une fréquence d'échantillonnage (Hz) est utilisable.
///
/// # Erreurs
/// [`DspError::InvalidSampleRate`] hors de [8 000, 384 000] Hz.
pub fn check_sample_rate(sample_rate: u32) -> Result<(), DspError> {
    if (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        Ok(())
    } else {
        Err(DspError::InvalidSampleRate(sample_rate))
    }
}

/// Paramètres d'une analyse (équivalent des champs que `analyze_pa_data()`
/// renseigne avant `process()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepInput {
    /// Instant de fin de la fenêtre : nombre total d'échantillons reçus.
    pub timestamp: u64,
    /// Position absolue du dernier tic connu (continuité tic/tac).
    pub last_tic: u64,
    /// Les événements antérieurs à cet instant (échantillons) sont ignorés.
    pub events_from: u64,
    /// BPH imposé, ou `None` pour la détection automatique.
    pub bph: Option<u32>,
    /// Angle de levée, en degrés.
    pub lift_angle_deg: f64,
    /// Mode « light » : pas de suppresseur de bruit.
    pub light: bool,
}

impl Default for StepInput {
    fn default() -> Self {
        StepInput {
            timestamp: 0,
            last_tic: 0,
            events_from: 0,
            bph: None,
            lift_angle_deg: 52.0,
            light: false,
        }
    }
}

/// Résultat d'une fenêtre réussie (équivalent de `pb_clone()`).
#[derive(Debug, Clone, PartialEq)]
pub struct StepResult {
    /// Fréquence d'échantillonnage nominale de la fenêtre, en Hz.
    pub sample_rate: u32,
    /// Taille de la fenêtre, en échantillons.
    pub sample_count: usize,
    /// Période (deux battements), en échantillons.
    pub period: f64,
    /// Écart-type de l'estimation de la période, en échantillons.
    pub sigma: f64,
    /// Beat error signé, en échantillons.
    pub be: f64,
    /// Forme d'onde moyenne sur une période (`ceil(period)` valeurs).
    pub waveform: Vec<f32>,
    /// Maximum de la forme d'onde.
    pub waveform_max: f64,
    /// Position du tic dans la forme d'onde, en échantillons.
    pub tic: usize,
    /// Position du tac dans la forme d'onde, en échantillons.
    pub toc: usize,
    /// Durée de l'impulsion du tic (déverrouillage → choc), en échantillons,
    /// ou −1 si indisponible.
    pub tic_pulse: f64,
    /// Durée de l'impulsion du tac, en échantillons, ou −1.
    pub toc_pulse: f64,
    /// Amplitude divisée par l'angle de levée (sans unité), ou −1.
    pub amp: f64,
    /// Instant de fin de la fenêtre, en échantillons.
    pub timestamp: u64,
    /// Instants absolus des battements localisés, triés, en échantillons.
    pub events: Vec<u64>,
}

/// Une fenêtre d'analyse de taille fixe et ses tampons de travail
/// (équivalent de `struct processing_buffers`).
pub struct StepProcessor {
    sample_rate: usize,
    sample_count: usize,
    samples: Vec<f32>,
    samples_sc: Vec<f32>,
    pub(crate) waveform: Vec<f32>,
    waveform_sc: Vec<f32>,
    tic_c: Vec<f32>,
    hpf: Biquad,
    lpf: Biquad,
    fwd_big: Arc<dyn RealToComplex<f32>>,
    inv_big: Arc<dyn ComplexToReal<f32>>,
    fwd_wf: Arc<dyn RealToComplex<f32>>,
    inv_wf: Arc<dyn ComplexToReal<f32>>,
    fwd_sl: Arc<dyn RealToComplex<f32>>,
    inv_sl: Arc<dyn ComplexToReal<f32>>,
    fft_in: Vec<f32>,
    spec: Vec<Complex32>,
    tic_spec: Vec<Complex32>,
    slice_out: Vec<f32>,
    // état (mêmes noms que tg)
    pub(crate) period: f64,
    sigma: f64,
    be: f64,
    pub(crate) waveform_max: f64,
    pub(crate) waveform_max_i: usize,
    pub(crate) phase: f64,
    tic_pulse: f64,
    toc_pulse: f64,
    amp: f64,
    tic: usize,
    toc: usize,
    ready: bool,
    pub(crate) timestamp: u64,
    last_tic: u64,
    last_toc: u64,
    events_from: u64,
    events: Vec<u64>,
}

impl fmt::Debug for StepProcessor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StepProcessor")
            .field("sample_rate", &self.sample_rate)
            .field("sample_count", &self.sample_count)
            .field("ready", &self.ready)
            .finish()
    }
}

/// Détecteur de pic de tg (`peak_detector()`).
///
/// Cherche le maximum de `buff[a..=b]` et le valide : il doit être positif,
/// le signal doit redescendre sous la médiane de l'intervalle des deux côtés,
/// et il ne doit pas y avoir plus de 20 passages au-dessus de
/// (max + médiane)/2. Renvoie l'indice du pic, ou `None`.
/// Un intervalle hors du tableau renvoie `None` (tg lirait hors mémoire).
pub fn peak_detector(buff: &[f32], a: i64, b: i64) -> Option<usize> {
    if a < 0 || b < a || b as usize >= buff.len() {
        return None;
    }
    let (a, b) = (a as usize, b as usize);
    let (max, i_max) = vmax(buff, a, b + 1)?;
    let max = max as f64;
    if max <= 0.0 {
        return None;
    }
    let mut v = buff[a..=b].to_vec();
    let k = (b - a).div_ceil(2); // = (b-a+1)/2 de tg
    quickselect(&mut v, k);
    let med = v[k] as f64;

    let mut i = a + 1;
    while i < i_max {
        if buff[i] as f64 <= med {
            break;
        }
        i += 1;
    }
    if i == i_max {
        return None;
    }
    let mut i = i_max + 1;
    while i <= b {
        if buff[i] as f64 <= med {
            break;
        }
        i += 1;
    }
    if i == b + 1 {
        return None;
    }
    let (mut cnt, mut down) = (0, true);
    for &x in &buff[a + 1..=b] {
        let x = x as f64;
        if x > (max + med) / 2.0 {
            if down {
                cnt += 1;
            }
            down = false;
        }
        if x < med {
            down = true;
        }
    }
    if cnt > 20 {
        return None;
    }
    Some(i_max)
}

/// Lissage de tg (`smooth()`) : maximum glissant à décroissance
/// exponentielle, sommé sur `window` échantillons. Écrit
/// `size - window` valeurs dans `out` (rien si `size <= window`).
pub fn smooth(input: &[f32], out: &mut [f32], window: usize, size: usize) {
    if window == 0 || size <= window || input.len() < size || out.len() < size - window {
        return;
    }
    let k = 1.0 - 1.0 / window as f64;
    let mut r_av = 0.0f64;
    let mut u = 0.0f64;
    for &x in &input[..window] {
        u *= k;
        if x as f64 > u {
            u = x as f64;
        }
        r_av += u;
    }
    let mut w = 0.0f64;
    let mut i = 0;
    while i + window < size {
        out[i] = r_av as f32;
        u *= k;
        w *= k;
        let x = input[i + window] as f64;
        let y = input[i] as f64;
        if x > u {
            u = x;
        }
        if y > w {
            w = y;
        }
        r_av += u - w;
        i += 1;
    }
}

/// `fmod` du C (reste du même signe que le dividende).
fn fmod(a: f64, b: f64) -> f64 {
    a % b
}

impl StepProcessor {
    /// Crée une fenêtre de `sample_count` échantillons à `sample_rate` Hz.
    ///
    /// # Erreurs
    /// [`DspError::InvalidSampleRate`] si la fréquence est hors limites,
    /// [`DspError::WindowTooShort`] si la fenêtre fait moins d'une seconde.
    pub fn new(sample_rate: u32, sample_count: usize) -> Result<Self, DspError> {
        check_sample_rate(sample_rate)?;
        let sr = sample_rate as usize;
        if sample_count < sr {
            return Err(DspError::WindowTooShort(sample_count, sr));
        }
        let mut planner = RealFftPlanner::<f32>::new();
        let n2 = 2 * sample_count;
        Ok(StepProcessor {
            sample_rate: sr,
            sample_count,
            samples: vec![0.0; n2],
            samples_sc: vec![0.0; n2],
            waveform: vec![0.0; 2 * sr],
            waveform_sc: vec![0.0; 2 * sr],
            tic_c: vec![0.0; n2],
            hpf: Biquad::high_pass(FILTER_CUTOFF_HZ / sr as f64),
            lpf: Biquad::low_pass(FILTER_CUTOFF_HZ / sr as f64),
            fwd_big: planner.plan_fft_forward(n2),
            inv_big: planner.plan_fft_inverse(n2),
            fwd_wf: planner.plan_fft_forward(2 * sr),
            inv_wf: planner.plan_fft_inverse(2 * sr),
            fwd_sl: planner.plan_fft_forward(sr),
            inv_sl: planner.plan_fft_inverse(sr),
            fft_in: vec![0.0; n2],
            spec: vec![Complex32::new(0.0, 0.0); sample_count + 1],
            tic_spec: vec![Complex32::new(0.0, 0.0); sr / 2 + 1],
            slice_out: vec![0.0; sr],
            period: 0.0,
            sigma: 0.0,
            be: 0.0,
            waveform_max: 0.0,
            waveform_max_i: 0,
            phase: 0.0,
            tic_pulse: -1.0,
            toc_pulse: -1.0,
            amp: -1.0,
            tic: 0,
            toc: 0,
            ready: false,
            timestamp: 0,
            last_tic: 0,
            last_toc: 0,
            events_from: 0,
            events: Vec::new(),
        })
    }

    /// Fréquence d'échantillonnage de la fenêtre, en Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate as u32
    }

    /// Taille de la fenêtre, en échantillons.
    pub fn sample_count(&self) -> usize {
        self.sample_count
    }

    /// Vrai si la dernière analyse a réussi.
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Position absolue du dernier tic trouvé, en échantillons.
    pub fn last_tic(&self) -> u64 {
        self.last_tic
    }

    /// Copie les `sample_count` derniers échantillons de `recent` dans la
    /// fenêtre. S'il y en a moins, le début est complété par des zéros, comme
    /// le tampon circulaire de tg au démarrage (`fill_buffers()`).
    pub fn load(&mut self, recent: &[f32]) {
        let n = self.sample_count;
        let take = recent.len().min(n);
        let pad = n - take;
        self.samples[..pad].fill(0.0);
        self.samples[pad..n].copy_from_slice(&recent[recent.len() - take..]);
    }

    /// Autocorrélation de `src[..len]` complétée de zéros jusqu'à `2·n`
    /// (`plan_a` / `plan_b` de tg). Résultat non normalisé dans `dst`.
    fn autocorrelate_big(&mut self) {
        self.fft_in.copy_from_slice(&self.samples);
        let _ = self.fwd_big.process(&mut self.fft_in, &mut self.spec);
        for c in self.spec.iter_mut() {
            *c = Complex32::new(c.norm_sqr(), 0.0);
        }
        // les parties imaginaires sont nulles : l'erreur de realfft ne peut
        // signaler que cela, on l'ignore donc sans risque
        let _ = self.inv_big.process(&mut self.spec, &mut self.samples_sc);
    }

    /// Suppresseur de bruit (`noise_suppressor()`).
    fn noise_suppressor(&mut self) {
        let n = self.sample_count;
        let sr = self.sample_rate;
        let window = sr / 50;
        if window == 0 || window > n {
            return;
        }
        let (a, rest) = self.samples_sc.split_at_mut(n);
        let b = &mut rest[..n];
        for (ai, s) in a.iter_mut().zip(&self.samples[..n]) {
            *ai = s * s;
        }
        let mut r_av: f64 = a[..window].iter().map(|&v| v as f64).sum();
        let mut i = 0;
        loop {
            b[i] = r_av as f32;
            if i + window == n {
                break;
            }
            r_av += (a[i + window] - a[i]) as f64;
            i += 1;
        }
        let m = n - window + 1;
        let step = sr / 2;
        let mut j = 0;
        let mut i = 0;
        while i + step - 1 < m {
            if let Some((mx, _)) = vmax(b, i, i + step) {
                a[j] = mx;
            }
            j += 1;
            i += step;
        }
        if j == 0 {
            return;
        }
        quickselect(&mut a[..j], j / 2);
        let k = a[j / 2];
        for (i, v) in self.samples[..n].iter_mut().enumerate() {
            let jj = (i as i64 - (window / 2) as i64).clamp(0, (n - window) as i64) as usize;
            if b[jj] > 2.0 * k {
                *v = 0.0;
            }
        }
    }

    /// Prépare la fenêtre (`prepare_data()`) : filtres, suppresseur de bruit
    /// optionnel, enveloppe, fenêtrage et autocorrélation.
    pub(crate) fn prepare_data(&mut self, run_noise_suppressor: bool) {
        let n = self.sample_count;
        let sr = self.sample_rate;
        self.samples[n..].fill(0.0);
        self.hpf.run(&mut self.samples[..n]);
        if run_noise_suppressor {
            self.noise_suppressor();
        }
        for v in &mut self.samples[..n] {
            *v = v.abs();
        }
        self.lpf.run(&mut self.samples[..n]);
        let average: f64 = self.samples[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
        for v in &mut self.samples[..n] {
            *v = (*v as f64 - average) as f32;
        }
        let w = sr / 10;
        for i in 0..w {
            let k = (1.0 - (i as f64 * PI / w as f64).cos()) / 2.0;
            self.samples[i] = (self.samples[i] as f64 * k) as f32;
            self.samples[n - i - 1] = (self.samples[n - i - 1] as f64 * k) as f32;
        }
        self.autocorrelate_big();
    }

    /// Recherche libre de la période (`estimate_period()`).
    fn estimate_period(&self) -> Option<i64> {
        let sc = &self.samples_sc;
        let sr = self.sample_rate as i64;
        let (_, fe) = vmax(sc, (sr / 12) as usize, sr as usize)?;
        let fe = fe as i64;
        let first = peak_detector(sc, (sr / 12).max(fe - sr / 12), fe + sr / 12)? as i64;
        let mut estimate = first;
        let mut factor = 1;
        let mut fct = 2;
        while first / fct > sr / 12 {
            if let Some(ne) = peak_detector(sc, first / fct - sr / 50, first / fct + sr / 50) {
                if sc[ne] as f64 > 0.9 * sc[first as usize] as f64 {
                    estimate = ne as i64;
                    factor = fct;
                }
            }
            fct += 1;
        }
        let a = estimate * 3 / 2 - sr / 50;
        let b = estimate * 3 / 2 + sr / 50;
        let (max, _) = vmax(sc, a.max(0) as usize, (b + 1) as usize)?;
        if (max as f64) < 0.2 * sc[estimate as usize] as f64 {
            if first * 2 / factor < sr {
                peak_detector(
                    sc,
                    first * 2 / factor - sr / 50,
                    first * 2 / factor + sr / 50,
                )
                .map(|v| v as i64)
            } else {
                None
            }
        } else {
            Some(estimate)
        }
    }

    /// Estime et affine la période (`compute_period()`). Renvoie `true` en
    /// cas de succès ; `period` et `sigma` sont alors renseignés.
    pub(crate) fn compute_period(&mut self, bph: Option<u32>) -> bool {
        let sr = self.sample_rate as i64;
        let sc = &self.samples_sc;
        let estimate = match bph {
            Some(bph) if bph > 0 => {
                let c = 7200 * sr / bph as i64;
                peak_detector(sc, c - sr / 50, c + sr / 50).map(|v| v as i64)
            }
            _ => self.estimate_period(),
        };
        let Some(estimate) = estimate else {
            return false;
        };
        let mut estimate = estimate as f64;
        let delta = sr as f64 * 0.02;
        let mut new_estimate = estimate;
        let (mut sum, mut sq_sum, mut count) = (0.0f64, 0.0f64, 0usize);
        let mut cycle = 1i64;
        let n = self.sample_count as i64;
        loop {
            let inf = (new_estimate * cycle as f64 - delta).floor() as i64;
            let sup = (new_estimate * cycle as f64 + delta).ceil() as i64;
            if sup > n * 2 / 3 {
                break;
            }
            let Some(p) = peak_detector(sc, inf, sup) else {
                return false;
            };
            new_estimate = p as f64 / cycle as f64;
            if new_estimate < estimate - delta || new_estimate > estimate + delta {
                return false;
            }
            if inf > n / 3 {
                sum += new_estimate;
                sq_sum += new_estimate * new_estimate;
                count += 1;
            }
            cycle += 1;
        }
        if count > 0 {
            estimate = sum / count as f64;
        }
        self.period = estimate;
        self.sigma = if count > 1 {
            // max(0) : tg obtiendrait NaN si la variance arrondie est négative
            ((sq_sum - count as f64 * estimate * estimate) / (count - 1) as f64)
                .max(0.0)
                .sqrt()
        } else {
            self.period
        };
        true
    }

    /// Phase du fondamental de période `period` (`compute_phase()`).
    pub(crate) fn compute_phase(&mut self, period: f64) {
        let n = self.sample_count;
        let mut i = 0usize;
        while (i as f64) < period && i < self.waveform.len() {
            let mut acc = 0.0f32;
            let mut j = 0usize;
            loop {
                let idx = (i as f64 + j as f64 * period).round() as usize;
                if idx >= n {
                    break;
                }
                acc += self.samples[idx];
                j += 1;
            }
            self.waveform[i] = if j > 0 { acc / j as f32 } else { 0.0 };
            i += 1;
        }
        let (mut x, mut y) = (0.0f64, 0.0f64);
        for (i, &w) in self.waveform.iter().enumerate().take(i) {
            let a = i as f64 * 2.0 * PI / period;
            x += w as f64 * a.cos();
            y += w as f64 * a.sin();
        }
        self.phase = period * (PI + y.atan2(x)) / (2.0 * PI);
    }

    /// Forme d'onde moyenne (moyenne tronquée) sur `wf_size` échantillons,
    /// alignée sur `phase`, en repliant le signal tous les `fold_period`
    /// échantillons (`compute_waveform()`).
    ///
    /// Écart volontaire (DECISIONS.md, D-11) : tg replie sur `wf_size`
    /// (période arrondie à l'entier supérieur), ce qui étale les battements
    /// d'une fraction d'échantillon par période ; on replie sur la période
    /// exacte, comme `compute_phase()`.
    pub(crate) fn compute_waveform(&mut self, wf_size: usize, fold_period: f64) {
        let n = self.sample_count;
        let wf_size = wf_size.min(self.waveform.len());
        self.waveform.fill(0.0);
        if wf_size == 0 || fold_period.is_nan() || fold_period < 1.0 {
            return;
        }
        let mut bin = Vec::with_capacity(1 + n / wf_size + 1);
        for i in 0..wf_size {
            bin.clear();
            let k = fmod(i as f64 + self.phase, fold_period);
            let mut j = 0usize;
            loop {
                let idx = (k + j as f64 * fold_period).round() as usize;
                if idx >= n {
                    break;
                }
                bin.push(self.samples[idx]);
                j += 1;
            }
            self.waveform[i] = tmean(&mut bin);
        }
        let step = (wf_size / 100).max(1);
        let mut cnt = 0;
        while cnt * step < wf_size {
            self.waveform_sc[cnt] = self.waveform[cnt * step];
            cnt += 1;
        }
        quickselect(&mut self.waveform_sc[..cnt], cnt / 2);
        let nl = self.waveform_sc[cnt / 2];
        for v in &mut self.waveform[..wf_size] {
            *v -= nl;
        }
        if let Some((m, i)) = vmax(&self.waveform, 0, wf_size) {
            self.waveform_max = m as f64;
            self.waveform_max_i = i;
        }
    }

    /// `prepare_waveform()` : forme d'onde et son autocorrélation.
    fn prepare_waveform(&mut self) {
        self.compute_phase(self.period / 2.0);
        self.compute_waveform(self.period.ceil() as usize, self.period);
        let sr = self.sample_rate;
        let mut input = self.waveform.clone();
        let mut spec = vec![Complex32::new(0.0, 0.0); sr + 1];
        let _ = self.fwd_wf.process(&mut input, &mut spec);
        for c in spec.iter_mut() {
            *c = Complex32::new(c.norm_sqr(), 0.0);
        }
        let _ = self.inv_wf.process(&mut spec, &mut self.waveform_sc);
    }

    /// Positions du tic et du tac (`compute_parameters()`).
    fn compute_parameters(&mut self) -> bool {
        let sr = self.sample_rate as i64;
        let p = self.period;
        let half = (p / 2.0).floor();
        let Some(ttt) = peak_detector(
            &self.waveform_sc,
            (half - (sr / 50) as f64) as i64,
            (half + (sr / 50) as f64) as i64,
        ) else {
            return false;
        };
        self.be = p / 2.0 - ttt as f64;
        let wf_size = p.ceil() as usize;
        if ttt >= wf_size || wf_size > self.waveform.len() {
            return false;
        }
        let len = wf_size - ttt;
        let fold: Vec<f32> = (0..len)
            .map(|i| self.waveform[i] + self.waveform[i + ttt])
            .collect();
        let window = self.sample_rate / 2000;
        if len <= window {
            return false;
        }
        let mut smooth_wf = vec![0.0f32; len - window];
        smooth(&fold, &mut smooth_wf, window, len);
        let Some((max, max_i)) = vmax(&smooth_wf, 0, len - window) else {
            return false;
        };
        if max <= 0.0 {
            return false;
        }
        self.tic = max_i;
        self.toc = max_i + ttt;

        let ts = self.timestamp;
        let n = self.sample_count as f64;
        let phase = ts.wrapping_sub(self.last_tic) as f64;
        let mut apparent = n - (self.phase + self.tic as f64);
        let mut shift = fmod(apparent - phase, p);
        if shift < 0.0 {
            shift += p;
        }
        let back = |x: f64| ts.wrapping_sub(fmod(x, p).round().max(0.0) as u64);
        if (shift - p / 2.0).abs() < p / 4.0 {
            self.last_toc = back(apparent);
            std::mem::swap(&mut self.tic, &mut self.toc);
            apparent = n - (self.phase + self.tic as f64);
        } else {
            self.last_toc = back(n - (self.phase + self.toc as f64));
        }
        self.last_tic = back(apparent);
        true
    }

    /// Localise les battements d'un type (`do_locate_events()`).
    fn do_locate_events(&mut self, half: usize, last: i64, offset: i64, count: usize) -> Vec<i64> {
        let sr = self.sample_rate;
        let n = self.sample_count;
        let p = self.period;
        let mut tic_wf = vec![0.0f32; sr];
        let mut i = 0;
        while (i as f64) < p.floor() / 2.0 && i < sr && half + i < self.waveform.len() {
            tic_wf[i] = self.waveform[half + i];
            i += 1;
        }
        let _ = self.fwd_sl.process(&mut tic_wf, &mut self.tic_spec);
        self.tic_c.fill(0.0);
        let mut slice_in = vec![0.0f32; sr];
        let mut slice_spec = vec![Complex32::new(0.0, 0.0); sr / 2 + 1];
        let limit = last as f64 - offset as f64 - (count as f64 - 1.0) * p - 0.02 * sr as f64;
        let mut s = n as i64 - (sr / 2) as i64;
        while s >= 0 {
            let su = s as usize;
            slice_in.copy_from_slice(&self.samples[su..su + sr]);
            let _ = self.fwd_sl.process(&mut slice_in, &mut slice_spec);
            for (a, b) in slice_spec.iter_mut().zip(&self.tic_spec) {
                *a *= b.conj();
            }
            let _ = self.inv_sl.process(&mut slice_spec, &mut self.slice_out);
            self.tic_c[su..su + sr / 2].copy_from_slice(&self.slice_out[..sr / 2]);
            if (s as f64) < limit {
                break;
            }
            s -= (sr / 2) as i64;
        }
        (0..count)
            .map(|i| {
                let c = last as f64 - offset as f64 - i as f64 * p;
                let a = (c - 0.02 * sr as f64).round() as i64;
                let b = (c + 0.02 * sr as f64).round() as i64;
                if a < 0 || b as f64 >= n as f64 - p / 2.0 {
                    -1
                } else {
                    peak_detector(&self.tic_c, a, b).map_or(-1, |pk| offset + pk as i64)
                }
            })
            .collect()
    }

    /// Localise les battements récents (`locate_events()`).
    fn locate_events(&mut self) {
        self.events.clear();
        let p = self.period;
        let ts = self.timestamp;
        let n = self.sample_count as u64;
        let count = 1.0 + (ts.wrapping_sub(self.events_from) as f64 / p).ceil();
        if count <= 0.0 || 2.0 * count >= EVENTS_MAX as f64 {
            return;
        }
        let count = count as usize;
        let half_of = |x: usize| {
            if (x as f64) < p / 2.0 {
                0
            } else {
                (p / 2.0).round() as usize
            }
        };
        let half = half_of(self.tic);
        let offset =
            (self.tic as f64 - half as f64 - (self.tic_pulse - self.toc_pulse) / 2.0) as i64;
        let last = self.last_tic.wrapping_add(n).wrapping_sub(ts) as i64;
        let mut events = self.do_locate_events(half, last, offset, count);
        let half = half_of(self.toc);
        let offset =
            (self.toc as f64 - half as f64 - (self.toc_pulse - self.tic_pulse) / 2.0) as i64;
        let last = self.last_toc.wrapping_add(n).wrapping_sub(ts) as i64;
        events.extend(self.do_locate_events(half, last, offset, count));
        events.sort_unstable();
        for e in events {
            if e < 0 {
                continue;
            }
            let abs = (e as u64).wrapping_add(ts);
            if abs < n || abs - n < self.events_from {
                continue;
            }
            self.events.push(abs - n);
        }
    }

    /// Amplitude et beat error corrigé (`compute_amplitude()`).
    fn compute_amplitude(&mut self, la: f64) {
        let p = self.period;
        let sr = self.sample_rate;
        let wf_size = p.ceil() as usize;
        let window = sr / 1000;
        self.amp = -1.0;
        self.tic_pulse = -1.0;
        self.toc_pulse = -1.0;
        if wf_size + window > self.waveform.len() {
            return;
        }
        for i in 0..window {
            self.waveform[i + wf_size] = self.waveform[i];
        }
        // une case de plus que tg : l'indice `wf_size` peut être atteint
        // quand la période est entière (lecture hors tableau en C)
        let mut sw = vec![0.0f32; wf_size + 1];
        smooth(&self.waveform, &mut sw, window, wf_size + window);
        let wrap = |j: usize| if j as f64 + 1.0 > p { 0 } else { j + 1 };
        let mut max = 0.0f64;
        for k in 0..2 {
            let base = if k == 1 { self.tic } else { self.toc } as f64;
            let mut j = fmod(base + p / 8.0, p).floor() as usize;
            let mut i = 0;
            while (i as f64) < p / 8.0 {
                if sw[j] as f64 > max {
                    max = sw[j] as f64;
                }
                j = wrap(j);
                i += 1;
            }
        }
        let glob_max = vmax(&sw, 0, wf_size).map_or(0.0, |(m, _)| m as f64);
        let mut threshold = (0.01 * glob_max).max(1.4 * max);
        while threshold < 0.2 * glob_max {
            let mut pulses = [-1.0f64; 2];
            let mut ok = true;
            for (k, pulse) in pulses.iter_mut().enumerate() {
                let base = if k == 1 { self.tic } else { self.toc } as f64;
                let mut j = fmod(base + 7.0 * p / 8.0, p).floor() as usize;
                let mut i = 0usize;
                while (i as f64) < p / 8.0 {
                    if sw[j] as f64 > threshold {
                        break;
                    }
                    j = wrap(j);
                    i += 1;
                }
                let mut m = 0.0f64;
                while (i as f64) < p / 8.0 {
                    let x = sw[j] as f64;
                    if x > m {
                        m = x;
                    } else {
                        break;
                    }
                    j = wrap(j);
                    i += 1;
                }
                if (i as f64) < p / 8.0 {
                    *pulse = p / 8.0 - i as f64 - 1.0;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                let (toc_pulse, tic_pulse) = (pulses[0], pulses[1]);
                let tic_abs = 0.5 / (PI * tic_pulse / p).sin();
                let toc_abs = 0.5 / (PI * toc_pulse / p).sin();
                let (tic_amp, toc_amp) = (la * tic_abs, la * toc_abs);
                if 135.0 < tic_amp
                    && tic_amp < 360.0
                    && 135.0 < toc_amp
                    && toc_amp < 360.0
                    && (tic_amp - toc_amp).abs() < 60.0
                {
                    self.amp = (tic_abs + toc_abs) / 2.0;
                    self.tic_pulse = tic_pulse;
                    self.toc_pulse = toc_pulse;
                    self.be =
                        p / 2.0 - (self.toc as f64 - self.tic as f64 + tic_pulse - toc_pulse).abs();
                    break;
                }
            }
            threshold *= 1.4;
        }
    }

    /// Analyse complète de la fenêtre chargée (`process()`). Renvoie `true`
    /// si une période, un tic et un tac ont été trouvés.
    pub fn process(&mut self, input: &StepInput) -> bool {
        self.timestamp = input.timestamp;
        self.last_tic = input.last_tic;
        self.events_from = input.events_from;
        self.events.clear();
        self.prepare_data(!input.light);
        self.ready = self.compute_period(input.bph);
        if self.ready && self.period >= MAX_PERIOD_FRACTION * self.sample_rate as f64 {
            self.ready = false;
        }
        if !self.ready {
            return false;
        }
        self.prepare_waveform();
        self.ready = self.compute_parameters();
        if !self.ready {
            return false;
        }
        self.compute_amplitude(input.lift_angle_deg);
        self.locate_events();
        true
    }

    /// Copie du résultat de la dernière analyse, ou `None` si elle a échoué.
    pub fn result(&self) -> Option<StepResult> {
        if !self.ready {
            return None;
        }
        let wf = (self.period.ceil() as usize).min(self.waveform.len());
        Some(StepResult {
            sample_rate: self.sample_rate as u32,
            sample_count: self.sample_count,
            period: self.period,
            sigma: self.sigma,
            be: self.be,
            waveform: self.waveform[..wf].to_vec(),
            waveform_max: self.waveform_max,
            tic: self.tic,
            toc: self.toc,
            tic_pulse: self.tic_pulse,
            toc_pulse: self.toc_pulse,
            amp: self.amp,
            timestamp: self.timestamp,
            events: self.events.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{generate, SynthParams};

    #[test]
    fn peak_detector_pic_simple() {
        // Préparation : une bosse au milieu d'un plancher nul
        let mut v = vec![0.0f32; 50];
        for (i, x) in v.iter_mut().enumerate().take(30).skip(20) {
            *x = 10.0 - (i as f32 - 25.0).abs();
        }
        // Action / assertion
        assert_eq!(peak_detector(&v, 0, 49), Some(25));
    }

    #[test]
    fn peak_detector_rejets() {
        let plat = vec![-1.0f32; 20];
        assert_eq!(peak_detector(&plat, 0, 19), None, "max <= 0");
        let montee: Vec<f32> = (0..20).map(|i| i as f32).collect();
        assert_eq!(peak_detector(&montee, 0, 19), None, "pas de redescente");
        assert_eq!(peak_detector(&montee, -1, 5), None, "a < 0");
        assert_eq!(peak_detector(&montee, 5, 50), None, "b hors tableau");
        assert_eq!(peak_detector(&montee, 6, 5), None, "b < a");
        // signal très oscillant : plus de 20 passages
        let osc: Vec<f32> = (0..200)
            .map(|i| match i % 4 {
                0 => 1.0,
                2 => -1.0,
                _ => 0.0,
            })
            .collect();
        assert_eq!(peak_detector(&osc, 1, 199), None);
        // particularité de tg : un pic au bord gauche est accepté
        assert_eq!(peak_detector(&[5.0, 0.0, 0.0], 0, 2), Some(0));
    }

    #[test]
    fn smooth_cas_limites() {
        let input = vec![1.0f32; 10];
        let mut out = vec![0.0f32; 10];
        smooth(&input, &mut out, 0, 10);
        assert!(out.iter().all(|&x| x == 0.0));
        smooth(&input, &mut out, 20, 10);
        assert!(out.iter().all(|&x| x == 0.0));
        smooth(&input, &mut out, 2, 10);
        assert!(out[0] > 0.0);
    }

    #[test]
    fn construction_validee() {
        assert_eq!(
            StepProcessor::new(100, 1000).unwrap_err(),
            DspError::InvalidSampleRate(100)
        );
        assert_eq!(
            StepProcessor::new(1_000_000, 1000).unwrap_err(),
            DspError::InvalidSampleRate(1_000_000)
        );
        assert_eq!(
            StepProcessor::new(8000, 100).unwrap_err(),
            DspError::WindowTooShort(100, 8000)
        );
        let s = StepProcessor::new(8000, 16000).unwrap();
        assert_eq!(s.sample_rate(), 8000);
        assert_eq!(s.sample_count(), 16000);
        assert!(!s.is_ready());
        assert!(s.result().is_none());
        assert!(format!("{s:?}").contains("8000"));
        assert!(DspError::InvalidSampleRate(1).to_string().contains("1 Hz"));
        assert!(DspError::WindowTooShort(1, 2)
            .to_string()
            .contains("minimum 2"));
    }

    #[test]
    fn load_complete_par_des_zeros() {
        let mut s = StepProcessor::new(8000, 8000).unwrap();
        s.load(&[1.0, 2.0]);
        assert_eq!(s.samples[7998], 1.0);
        assert_eq!(s.samples[7999], 2.0);
        assert_eq!(s.samples[0], 0.0);
        let long: Vec<f32> = (0..9000).map(|i| i as f32).collect();
        s.load(&long);
        assert_eq!(s.samples[0], 1000.0);
    }

    #[test]
    fn silence_echoue_proprement() {
        let mut s = StepProcessor::new(44100, 88200).unwrap();
        s.load(&vec![0.0; 88200]);
        assert!(!s.process(&StepInput {
            timestamp: 88200,
            ..StepInput::default()
        }));
        assert!(s.result().is_none());
    }

    #[test]
    fn nan_et_infini_echouent_sans_panique() {
        let mut s = StepProcessor::new(8000, 16000).unwrap();
        let mut x = vec![0.0f32; 16000];
        x[100] = f32::NAN;
        x[200] = f32::INFINITY;
        s.load(&x);
        assert!(!s.process(&StepInput {
            timestamp: 16000,
            ..StepInput::default()
        }));
    }

    #[test]
    fn signal_synthetique_bph_impose_et_auto() {
        let p = SynthParams {
            duration_s: 4.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        let mut s = StepProcessor::new(p.sample_rate, 2 * p.sample_rate as usize).unwrap();
        for bph in [None, Some(21600)] {
            s.load(&sig);
            let ok = s.process(&StepInput {
                timestamp: sig.len() as u64,
                bph,
                ..StepInput::default()
            });
            assert!(ok, "bph {bph:?}");
            let r = s.result().unwrap();
            let period_s = r.period / p.sample_rate as f64;
            assert!((period_s - 1.0 / 3.0).abs() < 2e-4, "{period_s}");
            assert!(r.amp > 0.0, "amplitude trouvée");
            assert!(r.tic_pulse > 0.0 && r.toc_pulse > 0.0);
            assert!(!r.waveform.is_empty());
        }
    }

    #[test]
    fn bph_impose_faux_echoue() {
        let p = SynthParams {
            duration_s: 4.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        let mut s = StepProcessor::new(p.sample_rate, 2 * p.sample_rate as usize).unwrap();
        s.load(&sig);
        // 36 000 bph imposé sur une montre à 21 600 : aucun pic à 0,2 s
        assert!(!s.process(&StepInput {
            timestamp: sig.len() as u64,
            bph: Some(36000),
            ..StepInput::default()
        }));
    }

    #[test]
    fn douze_mille_bph_accepte() {
        // 12 000 bph : période de 0,6 s, rejetée par tg (≥ sr/2) mais
        // acceptée ici (< 0,65·sr, D-13)
        let p = SynthParams {
            bph: 12000,
            duration_s: 8.0,
            ..SynthParams::default()
        };
        let sig = generate(&p).unwrap();
        let mut s = StepProcessor::new(p.sample_rate, 4 * p.sample_rate as usize).unwrap();
        s.load(&sig);
        assert!(s.process(&StepInput {
            timestamp: sig.len() as u64,
            bph: Some(12000),
            ..StepInput::default()
        }));
        let r = s.result().unwrap();
        assert!((r.period / p.sample_rate as f64 - 0.6).abs() < 1e-3);
        assert!(r.period < MAX_PERIOD_FRACTION * p.sample_rate as f64);
    }
}
