// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Is one of the messages that are expected from a station there? See memory.rs.
//!
//! With a text all 79 tones are known, so the amplitudes of these tones can be added over several symbols: over 1, 2, 4 and 8, as nobody
//! knows how fast the channel changes. How much of that is chance is measured at the same place with random messages, which gives the
//! result in standard deviations. All 58 data symbols have to be clear enough, and the last 29 of them alone, too. Those are only parity
//! and checksum, so they are different for each text: a station that sends another text to the same partner, whose first half is
//! nearly the same, does not pass.

use std::sync::LazyLock;

use crate::band::Band;
use crate::constants::*;
use crate::demodulator::{Demodulator, ToneAmplitudes};
use crate::ldpc_code::{Message, tones};
use crate::memory::{Find, Heard, Place, Text};

/// Data symbols between two Costas arrays.
const HALF: usize = DATA_SYMBOLS/2;

type Tones = [u8; SYMBOLS];
/// For groups of 1, 2, 4 and 8 symbols.
type Sums = [f32; MEMORY_GROUPS];

/// The random messages.
static CHANCE: LazyLock<Vec<Tones>> = LazyLock::new(|| {
    let mut state = MEMORY_SEED;
    let mut bit = || {
        state = state.wrapping_mul(RANDOM_FACTOR).wrapping_add(RANDOM_STEP);
        (state >> 16 & 1) as Message
    };
    (0..MEMORY_CHANCE).map(|_| tones((0..MSG_BITS).fold(0, |message, _| message << 1 | bit()))).collect()
});

/// For a text and a size of the groups: the best sum over the data symbols, over the second half of them, with the sync symbols, and its place.
#[derive(Clone, Copy)]
struct Score {
    all: f32,
    half: f32,
    total: f32,
    df: i32,
    dt: i32,
}

/// Adds the power of the sums over groups of 1, 2, 4 and 8 of the first n values in r and q. Overwrites them.
fn add_powers(r: &mut [f32; HALF], q: &mut [f32; HALF], n: usize, sums: &mut Sums) {
    let (mut groups, mut last, mut size) = (n, 1, 1);         // the last group has the symbols that are left
    for sum in sums {
        let (end, share) = (groups - 1, 1.0/size as f32);
        let mut part = 0.0;
        for k in 0..end { part += ((r[k]*r[k] + q[k]*q[k])*share).min(MEMORY_CAP); }
        *sum += part + ((r[end]*r[end] + q[end]*q[end])/last as f32).min(MEMORY_CAP);
        let pairs = groups/2;
        for k in 0..pairs { (r[k], q[k]) = (r[2*k] + r[2*k + 1], q[2*k] + q[2*k + 1]); }
        if groups%2 != 0 { (r[pairs], q[pairs]) = (r[2*pairs], q[2*pairs]); }
        groups = groups.div_ceil(2);
        last = n - (groups - 1)*2*size;
        size *= 2;
    }
}

/// Looks for messages at a place. An object is for one thread.
pub struct ExpectedFinder {
    amplitudes: ToneAmplitudes,
    scores: Vec<[Score; MEMORY_GROUPS]>,
}

/// In standard deviations of the random messages behind the texts: for each size of the groups, then for the sum over them.
fn above_chance(scores: &[[Score; MEMORY_GROUPS]], texts: usize, value: impl Fn(&Score) -> f32) -> Vec<f64> {
    let chances = (scores.len() - texts) as f64;
    let mut sums = vec![0.0; scores.len()];
    for g in 0..MEMORY_GROUPS {
        let value = |score: &[Score; MEMORY_GROUPS]| value(&score[g]) as f64;
        let (sum, squares) = scores[texts..].iter().map(value).fold((0.0, 0.0), |(sum, squares), v| (sum + v, squares + v*v));
        let mean = sum/chances;
        let spread = (squares/chances - mean*mean).max(0.0).sqrt() + MEMORY_SPREAD_MIN;
        for (sum, score) in sums.iter_mut().zip(scores) { *sum += (value(score) - mean)/spread; }
    }
    let squares: f64 = sums[texts..].iter().map(|v| v*v).sum();
    let spread = if squares > 0.0 { (squares/chances).sqrt() } else { 1.0 };
    sums.truncate(texts);
    for sum in &mut sums { *sum /= spread; }
    sums
}

/// The first of the largest numbers.
fn largest(values: &[f64]) -> usize {
    (1..values.len()).fold(0, |best, i| if values[i] > values[best] { i } else { best })
}

impl ExpectedFinder {
    pub fn new() -> Self {
        Self { amplitudes: ToneAmplitudes::new(), scores: Vec::new() }
    }

    /// Looks for the clearest of the texts. For each of them there is also whether it is a report that was not sent yet.
    pub fn find(&mut self, demodulator: &mut Demodulator, band: &Band, place: &Place, expected: &[(Text, bool)]) -> Option<Find> {
        let texts: Vec<Tones> = expected.iter().map(|(text, _)| tones(text.message)).collect();
        let (freq, time) = (place.freq, place.last.time);
        let start = (time*DOWN_RATE as f32 + 1.5).floor() as i32;
        demodulator.downsample(band, freq - MEMORY_DF as f32*MEMORY_HZ);
        let noise = demodulator.noise_of_tone();

        self.compare(demodulator, band, (freq, start), noise, &texts, MEMORY_CHANCE_COARSE, MEMORY_COARSE);
        let clear = above_chance(&self.scores, texts.len(), |score| score.all);
        if clear[largest(&clear)] <= MEMORY_LEAST_COARSE { return None; }
        self.compare(demodulator, band, (freq, start), noise, &texts, MEMORY_CHANCE, 1);
        let clear = above_chance(&self.scores, texts.len(), |score| score.all);
        let best = largest(&clear);
        let (text, is_report) = expected[best];
        let (least, least_half) = if is_report { (MEMORY_LEAST_REPORT, MEMORY_LEAST_REPORT_HALF) } else { (MEMORY_LEAST, MEMORY_LEAST_HALF) };
        if clear[best] <= least || above_chance(&self.scores, texts.len(), |score| score.half)[best] <= least_half { return None; }
        let Score { df, dt, .. } = self.scores[best][MEMORY_GROUPS/2];
        let freq = freq + df as f32*MEMORY_HZ;
        demodulator.downsample(band, freq);
        demodulator.tone_amplitudes(start + dt, noise, &mut self.amplitudes);
        let (power, share) = self.describe(&texts[best]);
        Some(Find { place: Heard { text, freq, time: time + dt as f32/DOWN_RATE as f32 }, clear: clear[best] as f32, share, power })
    }

    /// Finds the best place for each of the texts and of the first of the random messages, near a frequency and start.
    fn compare(&mut self, demodulator: &mut Demodulator, band: &Band, (freq, start): (f32, i32), noise: f32, texts: &[Tones], chances: usize, step: usize) {
        let messages = || texts.iter().chain(&CHANCE[..chances]);
        self.scores.clear();
        self.scores.resize(texts.len() + chances, [Score { all: 0.0, half: 0.0, total: -1.0, df: 0, dt: 0 }; MEMORY_GROUPS]);
        for df in (-MEMORY_DF..=MEMORY_DF).step_by(step) {
            demodulator.downsample(band, freq + df as f32*MEMORY_HZ);
            for dt in (-MEMORY_DT..=MEMORY_DT).step_by(step) {
                demodulator.tone_amplitudes(start + dt, noise, &mut self.amplitudes);
                let mut sync = [0.0; MEMORY_GROUPS];
                for a in 0..COSTAS_ARRAYS { self.add(&CHANCE[0], a*COSTAS_STEP, COSTAS_LEN, &mut sync); }
                for (i, tones) in messages().enumerate() {
                    let (mut one, mut two) = ([0.0; MEMORY_GROUPS], [0.0; MEMORY_GROUPS]);
                    self.add(tones, COSTAS_LEN, HALF, &mut one);
                    self.add(tones, COSTAS_STEP + COSTAS_LEN, HALF, &mut two);
                    for (g, score) in self.scores[i].iter_mut().enumerate() {
                        let all = one[g] + two[g];
                        if all + sync[g] > score.total { *score = Score { all, half: two[g], total: all + sync[g], df, dt }; }
                    }
                }
            }
        }
    }

    /// Adds the power of n symbols from first on, if these tones are sent.
    fn add(&self, tones: &Tones, first: usize, n: usize, sums: &mut Sums) {
        let (mut r, mut q) = ([0.0; HALF], [0.0; HALF]);
        let symbols = self.amplitudes.re[first..first + n].iter().zip(&self.amplitudes.im[first..first + n]).zip(&tones[first..first + n]);
        for (k, ((re, im), tone)) in symbols.enumerate() { (r[k], q[k]) = (re[*tone as usize%TONES], im[*tone as usize%TONES]); }
        add_powers(&mut r, &mut q, n, sums);
    }

    /// The power of a message, and the share of its data symbols whose strongest tone is the right one.
    fn describe(&self, tones: &Tones) -> (f32, f32) {
        let (mut power, mut right) = (0.0, 0);
        for (k, tone) in tones.iter().enumerate() {
            let (re, im, tone) = (&self.amplitudes.re[k], &self.amplitudes.im[k], *tone as usize);
            let strength: [f32; TONES] = std::array::from_fn(|t| re[t]*re[t] + im[t]*im[t]);
            let best = (1..TONES).fold(0, |best, t| if strength[t] > strength[best] { t } else { best });
            if k%COSTAS_STEP >= COSTAS_LEN && best == tone { right += 1; }
            power += strength[tone]*self.amplitudes.noise[k][tone];
        }
        (power, right as f32/DATA_SYMBOLS as f32)
    }
}
