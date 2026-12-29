// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The spectrum of the whole recording, 1/16 Hz per bin, which the candidates are cut out of, and which of them have failed.
//!
//! Between passes only the signals just decoded are subtracted. Most candidates are far from them in frequency, so the next
//! pass would demodulate the same data and fail in the same way. For every pass the energy of the change in each 1 Hz block
//! of the spectrum is kept. A candidate that failed is skipped if the changes since then, within the band it is demodulated
//! from, add up to less than 1e-8 of that band's energy (-80 dB). Beyond depth 2 every stage subtracts all signals anew and in another
//! way, which changes every band a little, so there the limit is higher.

use rustfft::num_complex::Complex32;

use crate::constants::*;
use crate::fft::{Transform, ZERO, real_band};
use crate::search::Candidate;
use crate::simd::{all, load, sum};

/// Why a candidate gave no message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    Sync,
    Decode,
    TryAgain,
}

struct Attempt {
    candidate: Candidate,
    pass: usize,
    failure: Failure,
    method: i32,
}

pub struct Band {
    /// The limit of this stage, see REUSE_CHANGE.
    pub reuse: f64,
    fft: Transform,
    z: Vec<Complex32>,
    /// Real and imaginary parts, of this pass and of the one before.
    spectra: [(Vec<f32>, Vec<f32>); 2],
    /// Of this pass: sums over the blocks before each one.
    energy: Vec<f64>,
    /// Of each pass against the one before: the same.
    changes: Vec<Vec<f64>>,
    /// Those near each frequency.
    attempts: Vec<Vec<Attempt>>,
    low: usize,
    high: usize,
}

fn bin_of(freq: f32) -> usize {
    ((freq/SPEC_DF + 0.5) as usize).min(SPEC_BINS)
}

impl Band {
    pub fn new() -> Self {
        let spectrum = || (vec![0.0; BAND_MAX_BIN], vec![0.0; BAND_MAX_BIN]);
        Self {
            reuse: REUSE_CHANGE,
            fft: Transform::forward(BAND_FFT/2),
            z: vec![ZERO; BAND_FFT/2 + 1],
            spectra: [spectrum(), spectrum()],
            energy: vec![0.0; BAND_BLOCKS + 1],
            changes: Vec::new(),
            attempts: (0..=SPEC_BINS).map(|_| Vec::new()).collect(),
            low: 0,
            high: 0,
        }
    }

    pub fn re(&self) -> &[f32] {
        &self.spectra[0].0
    }
    pub fn im(&self) -> &[f32] {
        &self.spectra[0].1
    }

    /// For a new recording.
    pub fn reset(&mut self) {
        self.changes.clear();
        for list in &mut self.attempts { list.clear(); }
    }

    /// Before update: the band to search, in Hz.
    pub fn set_range(&mut self, low: i32, high: i32) {
        let align = |hz: i32, more: usize| (hz as usize*BAND_BLOCK + more) & !(BAND_ALIGN - 1);
        let from = align(low - BAND_MARGIN_LOW, 0).max(BAND_ALIGN);
        let to = align(high + BAND_MARGIN_HIGH, BAND_ALIGN - 1).min(BAND_MAX_BIN);
        if (from, to) != (self.low, self.high) || self.changes.len() >= MAX_PASSES { self.reset(); }
        (self.low, self.high) = (from, to);
    }

    /// The spectrum of the audio for the next pass, and its change since the last one.
    pub fn update(&mut self, audio: &[f32]) {
        for (z, x) in self.z.iter_mut().zip(audio[..BAND_FFT].chunks_exact(2)) { *z = Complex32::new(x[0], x[1]); }
        self.fft.run(&mut self.z[..BAND_FFT/2]);
        self.spectra.swap(0, 1);
        let [(re, im), (re_before, im_before)] = &mut self.spectra;
        real_band(&self.z, re, im, self.low, self.high);
        let mut change = vec![0.0; BAND_BLOCKS + 1];
        let (mut energy_sum, mut change_sum) = (0.0, 0.0);
        for b in 0..BAND_BLOCKS {
            let k = b*BAND_BLOCK;
            if (self.low..self.high).contains(&k) {
                let (mut energy, mut moved) = (all(0.0), all(0.0));
                for i in [k, k + LANES] {
                    let (r, q) = (load(re, i), load(im, i));
                    let (dr, dq) = (r - load(re_before, i), q - load(im_before, i));
                    energy += r*r + q*q;
                    moved += dr*dr + dq*dq;
                }
                energy_sum += sum(energy) as f64;
                change_sum += sum(moved) as f64;
            }
            self.energy[b + 1] = energy_sum;
            change[b + 1] = change_sum;
        }
        self.changes.push(change);
    }

    /// Has the candidate failed before, and has its band not changed since? apriori: known bits will be tried, which may
    /// succeed where nothing else did.
    pub fn would_fail(&self, candidate: &Candidate, method: i32, apriori: bool) -> bool {
        // the demodulator reads 1.5 tones below to 8.5 above, after moving the frequency by up to 2.5 Hz
        let from = ((candidate.freq - FREQ_SEARCH - BAND_BELOW*BAUD) as i32 - 1).max(0) as usize;
        let to = ((candidate.freq + FREQ_SEARCH + BAND_ABOVE*BAUD) as usize + 2).min(BAND_BLOCKS);
        self.attempts[bin_of(candidate.freq)].iter().rev().any(|a| {
            if a.candidate.freq != candidate.freq || a.candidate.time != candidate.time { return false; }
            if a.failure != Failure::Sync && (apriori || a.method != method) { return false; }
            // amplitudes add up at worst
            let moved: f64 = self.changes[a.pass + 1..].iter().map(|change| (change[to] - change[from]).sqrt()).sum();
            moved*moved <= self.reuse*(self.energy[to] - self.energy[from])
        })
    }

    /// Remembers that a candidate failed in this pass. method: what it was tried with, any number
    pub fn record_failure(&mut self, candidate: Candidate, method: i32, failure: Failure) {
        self.attempts[bin_of(candidate.freq)].push(Attempt { candidate, pass: self.changes.len() - 1, failure, method });
    }
}
