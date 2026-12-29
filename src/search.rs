// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Finds places in time and frequency that correlate with the Costas arrays, in 372 spectra at steps of 1/4 symbol, and the
//! noise baseline, from 92 other spectra.

use rustfft::num_complex::Complex32;

use crate::baseline;
use crate::band::Band;
use crate::constants::*;
use crate::decoder::SyncCurve;
use crate::fft::{Transform, ZERO, power_spectrum};
use crate::ranking;
use crate::simd::{all, f32x8, load, store};
use crate::tables::TABLES;
use crate::workers::{PerWorker, Workers};

/// A place where there may be a signal.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub freq: f32,
    /// Start in s, relative to 0.5 s into the slot.
    pub time: f32,
    pub sync: f32,
}

const STEPS: usize = SYMBOL_STEPS*COSTAS_STEP;
const TOP_TONE: usize = 2*(COSTAS_LEN - 1);
const ROW: usize = MATCH_TASK + 2*LANES;                      // the bins of a task and the tones above them

/// Working memory of one thread.
struct Scratch {
    fft: Transform,
    z: Vec<Complex32>,
    power: Vec<f32>,
    /// The part of the spectra that a task needs, and the sums of the 7 tones from each bin on. The row after the last one
    /// stays 0, for symbols that are not in the recording.
    block: Vec<f32>,
    sums: Vec<f32>,
}

/// The best match of a bin and its lag, within 10 steps of the nominal start and anywhere.
#[derive(Clone, Copy, Default)]
struct Match {
    near: f32,
    near_lag: i32,
    far: f32,
    far_lag: i32,
}

enum Task<'a> {
    Band(&'a mut Band),
    Sync(usize, &'a mut [f32]),
    Base(usize, &'a mut Vec<f32>),
}

pub struct Search {
    scratch: PerWorker<Scratch>,
    spectra: Vec<f32>,                                        // width numbers for each spectrum
    base_sums: Vec<Vec<f32>>,
    matches: Vec<Match>,                                      // of the bins low ... high
    low: usize,
    high: usize,
    /// The noise level in dB of each bin, from the last call of run. Bin k is at k - 1.
    pub noise: Vec<f32>,
    /// The same by another way, see baseline::fit.
    pub noise_in_parts: Vec<f32>,
}

fn to_bin(hz: f32) -> usize {
    (hz/SPEC_DF + 0.5).floor() as usize
}

/// Which of so many matches, from the smallest on, stands for the noise.
fn noise_rank(count: usize) -> usize {
    (SYNC_PERCENTILE*count as f32 + 0.5).floor() as usize
}

impl Search {
    pub fn new(workers: &Workers) -> Self {
        let scratch = || Scratch {
            fft: Transform::forward(SPEC_FFT/2),
            z: vec![ZERO; SPEC_BINS + 1],
            power: vec![0.0; SPEC_BINS],
            block: vec![0.0; (SYNC_SPECTRA + 1)*ROW],
            sums: vec![0.0; (SYNC_SPECTRA + 1)*MATCH_TASK],
        };
        Self {
            scratch: PerWorker::new(workers, scratch),
            spectra: vec![0.0; SPEC_BINS*SYNC_SPECTRA],
            base_sums: vec![vec![0.0; SPEC_BINS]; BASE_SPECTRA.div_ceil(BASE_TASK)],
            matches: Vec::new(),
            low: 0,
            high: 0,
            noise: vec![0.0; SPEC_BINS],
            noise_in_parts: vec![0.0; SPEC_BINS],
        }
    }

    /// The match with the sync tones, relative to the noise, from the last call of run.
    pub fn curve(&self, threshold: f32) -> SyncCurve {
        SyncCurve { matches: self.matches.iter().map(|m| m.near).collect(), first_bin: self.low, threshold }
    }

    /// Lists the candidates between two frequencies in Hz, the strongest first, or None if the band is too narrow. Also
    /// updates the spectrum of the band. The audio is the recording, with zeros after it up to 16 s. Candidates weaker than
    /// the threshold are left out, and those within 10 Hz of qso_freq come first.
    pub fn run(&mut self, workers: &Workers, audio: &[f32], band: &mut Band, range: (i32, i32), threshold: f32, qso_freq: i32) -> Option<Vec<Candidate>> {
        (self.low, self.high) = (to_bin(range.0 as f32).max(1), to_bin(range.1 as f32));
        let count = self.high + 1 - self.low;
        if noise_rank(count) < 1 { return None; }
        let width = (self.high + TOP_TONE).min(SPEC_BINS);
        band.set_range(range.0, range.1);
        let mut tasks = vec![Task::Band(band)];
        let used = &mut self.spectra[..width*SYNC_SPECTRA];
        tasks.extend(used.chunks_mut(width*SPEC_TASK).enumerate().map(|(t, out)| Task::Sync(t, out)));
        tasks.extend(self.base_sums.iter_mut().enumerate().map(|(t, sum)| Task::Base(t, sum)));
        let scratch = &self.scratch;
        workers.run(tasks, |task, worker| match task {
            Task::Band(band) => band.update(audio),
            Task::Sync(t, out) => sync_spectra(&audio[t*SPEC_TASK*SPEC_STEP..], width, out, &mut scratch.of(worker)),
            Task::Base(t, sum) => base_spectra(audio, t*BASE_TASK, sum, &mut scratch.of(worker)),
        });
        self.matches.clear();
        self.matches.resize(count, Match::default());
        let (spectra, low) = (&self.spectra, self.low);
        workers.run(self.matches.chunks_mut(MATCH_TASK).enumerate().collect(), |(t, out), worker| {
            find_matches(spectra, width, low + t*MATCH_TASK, out, &mut scratch.of(worker));
        });

        let (first, others) = self.base_sums.split_at_mut(1);
        for sum in others { for (a, b) in first[0].iter_mut().zip(sum) { *a += *b; } }
        self.noise.fill(0.0);
        self.noise_in_parts.fill(0.0);
        let band = low - 1..self.high;
        baseline::fit(&mut first[0][band.clone()], &mut self.noise[band.clone()], &mut self.noise_in_parts[band]);
        Some(self.candidates(threshold, qso_freq))
    }

    fn candidates(&mut self, threshold: f32, qso_freq: i32) -> Vec<Candidate> {
        let count = self.matches.len();
        let rank = noise_rank(count) - 1;
        let (mut order, mut values): (Vec<usize>, Vec<f32>) = (Vec::new(), self.matches.iter().map(|m| m.far).collect());
        ranking::sort(&values, &mut order);
        let far_noise = values[order[rank]];
        for (value, m) in values.iter_mut().zip(&self.matches) { *value = m.near; }
        ranking::sort(&values, &mut order);
        let near_noise = values[order[rank]];
        for m in &mut self.matches {
            m.near /= near_noise;
            m.far /= far_noise;
        }

        // strongest bins first: the best lag near the nominal time, and the best anywhere if that is another one. All bins
        // count: a strong signal that starts at another time can have one of the lowest values near the nominal one.
        let mut found = Vec::new();
        let mut add = |bin: usize, lag: i32, sync: f32| {
            if sync >= threshold {
                let time = (lag as f32 - 0.5)*(SPEC_STEP as f32/SAMPLE_RATE as f32);
                found.push(Candidate { freq: bin as f32*SPEC_DF, time, sync });
            }
        };
        for i in order.iter().rev() {
            let m = self.matches[*i];
            add(self.low + i, m.near_lag, m.near);
            if m.far_lag != m.near_lag { add(self.low + i, m.far_lag, m.far); }
        }

        // of two closer than 4 Hz and 40 ms keep the stronger
        let mut sync: Vec<f32> = found.iter().map(|c| c.sync).collect();
        for i in 1..found.len() {
            for j in 0..i {
                let (a, b) = (&found[i], &found[j]);
                if (a.freq - b.freq).abs() < DUP_FREQ && (a.time - b.time).abs() < DUP_TIME {
                    if sync[i] >= sync[j] { sync[j] = 0.0; }
                    if sync[i] < sync[j] { sync[i] = 0.0; }
                }
            }
        }
        ranking::sort(&sync, &mut order);
        let is_near = |c: &Candidate| (c.freq - qso_freq as f32).abs() <= QSO_NEAR;
        let left = |i: usize| sync[i] >= threshold;
        let mut list: Vec<Candidate> = (0..found.len()).filter(|i| left(*i) && is_near(&found[*i])).map(|i| found[i]).collect();
        let room = MAX_CANDIDATES.saturating_sub(list.len());
        list.extend(order.iter().rev().filter(|i| left(**i) && !is_near(&found[**i])).take(room).map(|i| found[*i]));
        list
    }
}

/// Spectra of half-overlapped symbols, filled up with zeros.
fn sync_spectra(audio: &[f32], width: usize, out: &mut [f32], my: &mut Scratch) {
    for (j, out) in out.chunks_mut(width).enumerate() {
        let (symbol, rest) = my.z.split_at_mut(SYMBOL_SAMPLES/2);
        for (z, x) in symbol.iter_mut().zip(audio[j*SPEC_STEP..][..SYMBOL_SAMPLES].chunks_exact(2)) { *z = Complex32::new(x[0], x[1]); }
        rest.fill(ZERO);
        power_spectrum(&mut my.fft, &mut my.z, out, SPEC_SCALE);
    }
}

fn base_spectra(audio: &[f32], first: usize, sum: &mut [f32], my: &mut Scratch) {
    sum.fill(0.0);
    for j in first..(first + BASE_TASK).min(BASE_SPECTRA) {
        let samples = audio[j*(SPEC_FFT/2)..][..SPEC_FFT].chunks_exact(2).zip(TABLES.base_window.chunks_exact(2));
        for (z, (x, w)) in my.z.iter_mut().zip(samples) { *z = Complex32::new(x[0]*w[0], x[1]*w[1]); }
        power_spectrum(&mut my.fft, &mut my.z, &mut my.power, 1.0);
        for (sum, power) in sum.iter_mut().zip(&my.power) { *sum += *power; }
    }
}

/// The best match of up to 64 bins from first on. For each lag the 21 sync tones are compared with the mean of the other 6 of
/// the 7 tones of their symbols.
fn find_matches(spectra: &[f32], width: usize, first: usize, out: &mut [Match], my: &mut Scratch) {
    let have = (width - (first - 1)).min(ROW);
    for m in 0..SYNC_SPECTRA {
        let row = &mut my.block[m*ROW..(m + 1)*ROW];
        row[..have].copy_from_slice(&spectra[m*width + first - 1..][..have]);
        row[have..].fill(0.0);
        for t in (0..MATCH_TASK).step_by(LANES) {
            let sum = (0..COSTAS_LEN).fold(all(0.0), |sum, p| sum + load(row, t + 2*p));
            store(sum, &mut my.sums, m*MATCH_TASK + t);
        }
    }
    let others = all((COSTAS_LEN - 1) as f32);
    let zero = all(0.0);
    const VECTORS: usize = MATCH_TASK/LANES;
    let (mut near, mut far) = ([(zero, zero); VECTORS], [(zero, zero); VECTORS]);
    for lag in -SYNC_LAG_MAX..=SYNC_LAG_MAX {
        // where the sync tones of the three arrays are, and the sums of all tones of the same symbols
        let places: [[(usize, usize); COSTAS_LEN]; COSTAS_ARRAYS] = std::array::from_fn(|a| std::array::from_fn(|n| {
            let row = lag + SYNC_LAG_START - 1 + (SYMBOL_STEPS*n + a*STEPS) as i32;
            let row = if (0..SYNC_SPECTRA as i32).contains(&row) { row as usize } else { SYNC_SPECTRA };
            (row*ROW + 2*COSTAS[n], row*MATCH_TASK)
        }));
        let (block, sums) = (&my.block[..], &my.sums[..]);
        for (i, (near, far)) in near.iter_mut().zip(&mut far).enumerate().take(out.len().div_ceil(LANES)) {
            let t = i*LANES;
            let [(ta, sa), (tb, sb), (tc, sc)] = places.map(|places| {
                places.iter().fold((zero, zero), |(sync, every), (tone, symbol)| (sync + load(block, tone + t), every + load(sums, symbol + t)))
            });
            let x = ta + tb + tc;
            let every = x/((sa + sb + sc - x)/others);
            let x = tb + tc;                                  // without the first array, for a late start of the audio
            let v = every.fast_max(x/((sb + sc - x)/others));
            let improve = |best: &mut (f32x8, f32x8)| {
                let better = v.simd_gt(best.0);
                *best = (better.select(v, best.0), better.select(all(lag as f32), best.1));
            };
            if lag == -SYNC_LAG_MAX { *far = (v, all(lag as f32)); } else { improve(far); }
            if lag == -SYNC_LAG_NEAR { *near = (v, all(lag as f32)); } else if lag.abs() <= SYNC_LAG_NEAR { improve(near); }
        }
    }
    for (i, out) in out.chunks_mut(LANES).enumerate() {
        let (near, far) = ((near[i].0.to_array(), near[i].1.to_array()), (far[i].0.to_array(), far[i].1.to_array()));
        for (q, out) in out.iter_mut().enumerate() {
            *out = Match { near: near.0[q], near_lag: near.1[q] as i32, far: far.0[q], far_lag: far.1[q] as i32 };
        }
    }
}
