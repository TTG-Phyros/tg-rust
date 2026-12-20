// SPDX-License-Identifier: GPL-2.0-only
//! Flux d'échantillons : mélange en mono, décimation « light » et
//! historique circulaire.
//!
//! Port de la partie « données » de `paudio_callback()` et de
//! `fill_buffers()` (`legacy/src/audio.c`), indépendante de la carte son pour
//! être partagée entre la capture et la relecture de fichiers WAV.
//!
//! ```
//! use tg_core::stream::{mix_to_mono, Decimator, SampleHistory};
//! let mono = mix_to_mono(&[0.1, 0.2, 0.3, 0.4], 2);
//! assert_eq!(mono.len(), 2);
//! let mut d = Decimator::default();
//! assert_eq!(d.process(&[1.0, 2.0, 3.0]), vec![1.0, 3.0]);
//! let mut h = SampleHistory::new(4);
//! h.push(&[1.0, 2.0, 3.0, 4.0, 5.0]);
//! assert_eq!(h.total(), 5);
//! assert_eq!(h.recent(), vec![2.0, 3.0, 4.0, 5.0]);
//! ```

use std::collections::VecDeque;

/// Mélange des trames entrelacées en mono : somme des deux premiers canaux
/// (comme tg), ou le canal unique. Les canaux au-delà du deuxième sont
/// ignorés. Un nombre de canaux nul donne un résultat vide ; une trame
/// incomplète en fin de tampon est ignorée.
pub fn mix_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        0 => Vec::new(),
        1 => interleaved.to_vec(),
        c => interleaved.chunks_exact(c).map(|f| f[0] + f[1]).collect(),
    }
}

/// Décimation par 2 du mode « light » : garde un échantillon sur deux, en
/// conservant la parité d'un bloc à l'autre (pas de filtre anti-repliement,
/// comme tg).
#[derive(Debug, Clone, Copy)]
pub struct Decimator {
    even: bool,
}

impl Default for Decimator {
    fn default() -> Self {
        Decimator { even: true }
    }
}

impl Decimator {
    /// Décime un bloc mono.
    pub fn process(&mut self, block: &[f32]) -> Vec<f32> {
        let start = if self.even { 0 } else { 1 };
        let out = block.iter().skip(start).step_by(2).copied().collect();
        if block.len() % 2 == 1 {
            self.even = !self.even;
        }
        out
    }
}

/// Historique des derniers échantillons et compteur total (équivalent du
/// tampon circulaire `pa_buffers` et de `timestamp`).
#[derive(Debug, Clone)]
pub struct SampleHistory {
    buf: VecDeque<f32>,
    capacity: usize,
    total: u64,
}

impl SampleHistory {
    /// Historique gardant au plus `capacity` échantillons (au moins 1).
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        SampleHistory {
            buf: VecDeque::with_capacity(capacity),
            capacity,
            total: 0,
        }
    }

    /// Ajoute un bloc d'échantillons.
    pub fn push(&mut self, block: &[f32]) {
        let skip = block.len().saturating_sub(self.capacity);
        for &v in &block[skip..] {
            if self.buf.len() == self.capacity {
                self.buf.pop_front();
            }
            self.buf.push_back(v);
        }
        self.total += block.len() as u64;
    }

    /// Nombre total d'échantillons reçus depuis la création ou le dernier
    /// [`SampleHistory::clear`].
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Nombre d'échantillons gardés.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// Vrai si aucun échantillon n'est gardé.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Copie des échantillons gardés, du plus ancien au plus récent.
    pub fn recent(&self) -> Vec<f32> {
        self.buf.iter().copied().collect()
    }

    /// Les échantillons gardés, en une seule tranche contiguë (sans copie
    /// quand c'est possible), du plus ancien au plus récent.
    pub fn contiguous(&mut self) -> &[f32] {
        self.buf.make_contiguous()
    }

    /// Les `n` derniers échantillons (moins s'il n'y en a pas assez).
    pub fn last(&self, n: usize) -> Vec<f32> {
        let skip = self.buf.len().saturating_sub(n);
        self.buf.iter().skip(skip).copied().collect()
    }

    /// Vide l'historique et remet le compteur à zéro (`set_audio_light()`).
    pub fn clear(&mut self) {
        self.buf.clear();
        self.total = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_somme_les_deux_premiers_canaux() {
        assert_eq!(mix_to_mono(&[1.0, 2.0, 3.0, 4.0], 2), vec![3.0, 7.0]);
        assert_eq!(
            mix_to_mono(&[1.0, 2.0, 9.0, 3.0, 4.0, 9.0], 3),
            vec![3.0, 7.0]
        );
        assert_eq!(mix_to_mono(&[1.0, 2.0], 1), vec![1.0, 2.0]);
        assert!(mix_to_mono(&[1.0], 0).is_empty());
        assert_eq!(mix_to_mono(&[1.0, 2.0, 3.0], 2), vec![3.0]);
        assert!(mix_to_mono(&[], 2).is_empty());
    }

    #[test]
    fn decimation_garde_la_parite() {
        let mut d = Decimator::default();
        // blocs impairs : la parité bascule
        assert_eq!(d.process(&[0.0, 1.0, 2.0]), vec![0.0, 2.0]);
        assert_eq!(d.process(&[3.0, 4.0, 5.0]), vec![4.0]);
        assert_eq!(d.process(&[6.0, 7.0]), vec![6.0]);
        assert!(d.process(&[]).is_empty());
        // équivalence avec une décimation d'un seul bloc
        let tout: Vec<f32> = (0..9).map(|i| i as f32).collect();
        assert_eq!(
            Decimator::default().process(&tout),
            vec![0.0, 2.0, 4.0, 6.0, 8.0]
        );
    }

    #[test]
    fn historique_circulaire() {
        let mut h = SampleHistory::new(3);
        assert!(h.is_empty());
        h.push(&[1.0, 2.0]);
        h.push(&[3.0, 4.0]);
        assert_eq!(h.recent(), vec![2.0, 3.0, 4.0]);
        assert_eq!(h.len(), 3);
        assert_eq!(h.last(2), vec![3.0, 4.0]);
        assert_eq!(h.last(10), vec![2.0, 3.0, 4.0]);
        assert_eq!(h.contiguous(), &[2.0, 3.0, 4.0]);
        h.push(&[5.0, 6.0, 7.0, 8.0]);
        assert_eq!(h.recent(), vec![6.0, 7.0, 8.0]);
        assert_eq!(h.total(), 8);
        h.clear();
        assert_eq!(h.total(), 0);
        assert!(h.is_empty());
        let mut z = SampleHistory::new(0);
        z.push(&[1.0, 2.0]);
        assert_eq!(z.recent(), vec![2.0]);
    }
}
