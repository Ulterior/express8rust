// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Removes a decoded signal from the audio.
//!
//! The message gives the transmitted waveform, so the signal is c(t) a(t), with c the known unit phasor and a the unknown
//! amplitude and phase, which only change slowly. a is estimated by low-pass filtering x(t) c*(t) with a cos^2 window of
//! 4001 samples, and 2 Re(a c) is subtracted.
//!
//! The filter passes a few Hz, so its output is computed at every 16th sample, with straight lines between. With
//! cos^2(pi j/N) = 1/2 + 1/2 cos(2 pi j/N) it is a combination of three window sums (of y, y cos and y sin, y = x c*), and
//! each comes from sums over blocks of 16 samples as the difference of two running totals.
//!
//! The second stage of extra_deep uses a longer window. It follows a changing amplitude less well, but leaves alone what a second
//! station only a few Hz away adds to it. remove_together, for the last stage, does better: it finds the amplitudes of stations that
//! overlap together.

use std::f64::consts::PI;
use std::sync::LazyLock;

use rustfft::num_complex::Complex32;
use wide::i32x8;

use crate::constants::*;
use crate::demodulator::Signal;
use crate::fft::{Transform, ZERO};
use crate::gfsk::pulse;
use crate::simd::{all, f32x8, load, round, store, sum};
use crate::workers::Workers;

const SYMBOL_BLOCKS: usize = SYMBOL_SAMPLES/SUB_BLOCK;
const PHASE_BLOCKS: usize = SYMBOL_SAMPLES/PHASE_BLOCK;
const RAMP: usize = SYMBOL_SAMPLES/RAMP_FRACTION;
/// Samples per task.
const TASK: usize = SYMBOL_TASK*SYMBOL_SAMPLES;

/// Real and imaginary sums over a block: of y, y cos and y sin.
type Sums = [f32; 6];

// ---- tables --------------------------------------------------------------------------------

/// The phase of the signal.
struct Phases {
    /// Phase from the pulses of the next (0), this (1) and the previous symbol (2), integrated from the start of the symbol:
    /// at the start of each phase block, and from there on.
    phase_at: [[f64; PHASE_BLOCKS + 1]; PULSE_SYMBOLS],
    phase_in: [Vec<f32>; PULSE_SYMBOLS],
    ramp: Vec<f32>,
}

/// A low-pass filter.
struct Filter {
    length: usize,
    blocks: usize,
    /// The turn over the window in each sample of a block, and at each block.
    block_cos: [f32x8; 2],
    block_sin: [f32x8; 2],
    turn_cos: Vec<f64>,
    turn_sin: Vec<f64>,
    /// Gain at the q-th block edge from the start and from the end, where part of the window hangs over it.
    start_gain: Vec<f64>,
    stop_gain: Vec<f64>,
}

static PHASES: LazyLock<Phases> = LazyLock::new(|| {
    let mut phase_at = [[0.0; PHASE_BLOCKS + 1]; PULSE_SYMBOLS];
    let phase_in = std::array::from_fn(|part| {
        let (mut sum, mut at_block, mut phase_in) = (0.0, 0.0, Vec::with_capacity(SYMBOL_SAMPLES));
        for u in 0..SYMBOL_SAMPLES {
            if u%PHASE_BLOCK == 0 {
                at_block = sum;
                phase_at[part][u/PHASE_BLOCK] = sum;
            }
            phase_in.push((sum - at_block) as f32);
            let t = (part*SYMBOL_SAMPLES + u + 1) as f64/SYMBOL_SAMPLES as f64 - PULSE_SYMBOLS as f64/2.0;
            sum += TWO_PI/SYMBOL_SAMPLES as f64*pulse(t);
        }
        phase_at[part][PHASE_BLOCKS] = sum;
        phase_in
    });
    Phases { phase_at, phase_in, ramp: (0..RAMP).map(|i| ((1.0 - (TWO_PI*i as f64/(2*RAMP) as f64).cos())/2.0) as f32).collect() }
});
static NORMAL: LazyLock<Filter> = LazyLock::new(|| Filter::new(FILTER_LEN));
static LONG: LazyLock<Filter> = LazyLock::new(|| Filter::new(FILTER_LEN_LONG));

impl Filter {
    fn new(length: usize) -> Self {
        let (blocks, half) = (length/SUB_BLOCK, length/SUB_BLOCK/2);
        let in_block = |part: fn(f64) -> f64| {
            std::array::from_fn(|h| f32x8::from_array(std::array::from_fn(|i| part(TWO_PI*(h*LANES + i) as f64/length as f64) as f32)))
        };
        let turn = |part: fn(f64) -> f64| (0..blocks).map(|i| part(TWO_PI*i as f64/blocks as f64)).collect();
        let gain = |from: i32| {
            let over: f64 = (from..=(length/2) as i32).map(|j| (PI*j as f64/length as f64).cos().powi(2)).sum();
            1.0/(1.0 - over/(length/2) as f64)
        };
        Self {
            length,
            blocks,
            block_cos: in_block(f64::cos),
            block_sin: in_block(f64::sin),
            turn_cos: turn(f64::cos),
            turn_sin: turn(f64::sin),
            start_gain: (0..=half).map(|q| gain((q*SUB_BLOCK) as i32)).collect(),
            stop_gain: (0..=half).map(|q| gain((q*SUB_BLOCK) as i32 - 1)).collect(),
        }
    }
}

/// The filter that cuts out the band around a bin of the spectrum of the whole recording. It is 0 in the middle of each band that lands
/// on the wanted one when only every 15th sample is kept, and below 1e-4 in all of them. What it does to the wanted band is known
/// and undone.
struct Zoom {
    /// Its taps for a band around 0 Hz.
    shape: [f64; ZOOM_ORDER*ZOOM],
    /// For the power, by the distance from the middle.
    undo: [f32; ZOOM_GAINS],
}

static ZOOM_FILTER: LazyLock<Zoom> = LazyLock::new(|| {
    let mut shape = [0.0; ZOOM_ORDER*ZOOM];
    shape[0] = 1.0;
    for _ in 0..ZOOM_ORDER {
        for i in (0..shape.len()).rev() { shape[i] = shape[i.saturating_sub(ZOOM - 1)..=i].iter().sum(); }
    }
    let undo = std::array::from_fn(|k| {
        let a = PI*k as f64/SLOT_SAMPLES as f64;
        let gain = if k == 0 { 1.0/ZOOM as f64 } else { a.sin()/(ZOOM as f64*a).sin() };
        gain.powi(2*ZOOM_ORDER as i32) as f32
    });
    Zoom { shape, undo }
});

/// The power of the signal in x between two bins of the spectrum of the whole recording, both included.
fn band_power(x: &[f32], fft: &mut Transform, z: &mut [Complex32], from: usize, to: usize) -> f32 {
    let (filter, middle) = (&*ZOOM_FILTER, (from + to)/2);
    let mut taps = [([0.0; ZOOM_ROW], [0.0; ZOOM_ROW]); ZOOM_ORDER];
    for (k, (re, im)) in taps.iter_mut().enumerate() {
        for i in 0..ZOOM {                                    // the latest sample has the first tap
            let n = k*ZOOM + ZOOM - 1 - i;
            let (sin, cos) = (TWO_PI*(middle*n%SLOT_SAMPLES) as f64/SLOT_SAMPLES as f64).sin_cos();
            re[i] = (filter.shape[n]*cos) as f32;
            im[i] = (filter.shape[n]*sin) as f32;
        }
    }
    let taps = taps.map(|(re, im)| [load(&re, 0), load(&re, LANES), load(&im, 0), load(&im, LANES)]);
    let (mut one, mut two) = (ZERO, ZERO);                    // what the next two outputs have so far
    for (b, z) in z[..SIGNAL_SAMPLES/ZOOM].iter_mut().enumerate() {
        let x: &[f32; ZOOM_ROW] = x[b*ZOOM..].first_chunk().unwrap();
        let (x0, x1) = (load(x, 0), load(x, LANES));
        let [now, next, after] = taps.map(|t| Complex32::new(sum(x0*t[0] + x1*t[1]), sum(x0*t[2] + x1*t[3])));
        *z = one + now;
        one = two + next;
        two = after;
    }
    z[SIGNAL_SAMPLES/ZOOM..].fill(ZERO);
    z[SIGNAL_SAMPLES/ZOOM] = one;
    z[SIGNAL_SAMPLES/ZOOM + 1] = two;
    fft.run(z);
    (from..=to).map(|i| (z[i%ZOOM_FFT].norm_sqr()*filter.undo[i.abs_diff(middle)]) as f64).sum::<f64>() as f32
}

// ---- working memory ------------------------------------------------------------------------

/// For one start time of the signal: sums over the blocks, and the amplitude at their edges.
struct Estimate {
    sums: Vec<Sums>,
    re: Vec<f32>,
    im: Vec<f32>,
    ring: Vec<[f64; 6]>,
}

impl Estimate {
    fn new() -> Self {
        let edges = || vec![0.0; SUB_BLOCKS + 1];
        Self { sums: vec![[0.0; 6]; SUB_BLOCKS], re: edges(), im: edges(), ring: vec![[0.0; 6]; FILTER_LEN_LONG/SUB_BLOCK + 1] }
    }
}

/// For the refinement of the start time.
struct Trial {
    estimate: Estimate,
    rest: Vec<f32>,
    z: Vec<Complex32>,
    /// Without and with the corrected refinement.
    ffts: [Option<Transform>; 2],
}

pub struct Subtractor {
    re: Vec<f32>,                                             // the phasor
    im: Vec<f32>,
    estimate: Estimate,
    trials: Vec<Trial>,
}

/// The tone before a symbol, its own and the one after it.
fn neighbours(tones: &[u8; SYMBOLS], s: usize) -> [f64; PULSE_SYMBOLS] {
    [tones[s.saturating_sub(1)], tones[s], tones[(s + 1).min(SYMBOLS - 1)]].map(f64::from)
}

/// Phase from the pulses at the start of a phase block.
fn pulses(tones: [f64; PULSE_SYMBOLS], block: usize) -> f64 {
    let at = &PHASES.phase_at;
    tones[0]*at[2][block] + tones[1]*at[1][block] + tones[2]*at[0][block]
}

/// The first sample of the signal if it is moved by shift samples.
fn start_of(signal: &Signal, shift: i32) -> i32 {
    (signal.time*SAMPLE_RATE as f32 + 1.0 + shift as f32) as i32 - 1
}

/// The part of the audio where the signal is. It can reach into the zeros before and after the recording.
fn at_signal(start: i32) -> std::ops::Range<usize> {
    let first = (LEAD_IN as i32 + start) as usize;
    first..first + SIGNAL_SAMPLES
}

impl Subtractor {
    pub fn new() -> Self {
        Self { re: vec![0.0; SIGNAL_SAMPLES], im: vec![0.0; SIGNAL_SAMPLES], estimate: Estimate::new(), trials: Vec::new() }
    }

    /// Removes a signal. The recording starts at audio[LEAD_IN]. If refine, first finds the start time that leaves the least
    /// power; for fix see power_left. known: the start time if it is known already, as this function returned it. is_long: use the
    /// longer filter. Returns the first sample of the signal in the recording if a start time was found.
    pub fn remove(&mut self, workers: &Workers, audio: &mut [f32], signal: &Signal, refine: bool, fix: bool, known: Option<i32>, is_long: bool)
        -> Option<i32> {
        let filter: &Filter = if is_long { &LONG } else { &NORMAL };
        self.make_phasor(workers, signal);
        let (re, im) = (&self.re, &self.im);

        let mut start = known.unwrap_or_else(|| start_of(signal, 0));
        if refine && known.is_none() {
            if self.trials.is_empty() { self.trials.extend((0..TRIALS).map(|_| Trial::new())); }
            let recording: &[f32] = audio;
            let power = workers.run(self.trials.iter_mut().enumerate().collect(), |(t, trial): (usize, &mut Trial), _| {
                trial.power_left(recording, start_of(signal, (t as i32 - 1)*TRIAL_STEP), re, im, signal.freq, fix)
            });
            // the lowest point of a parabola through the three
            let (slope, bend) = ((power[2] - power[0])/2.0, (power[2] + power[0] - 2.0*power[1])/2.0);
            let shift = -slope/(2.0*bend);
            if shift.is_nan() || shift.abs() > 1.0 { return None; }
            start = start_of(signal, round(TRIAL_STEP as f32*shift));
        }
        let x = &audio[at_signal(start)];
        workers.run(self.estimate.sums.chunks_mut(SYMBOL_TASK*SYMBOL_BLOCKS).enumerate().collect(), |(t, sums), _| {
            sum_blocks(filter, &x[t*TASK..], &re[t*TASK..], &im[t*TASK..], sums);
        });
        self.estimate.amplitude(filter);
        self.apply(workers, audio, start);
        Some(start)
    }

    /// The phasor of a signal, into re and im.
    fn make_phasor(&mut self, workers: &Workers, signal: &Signal) {
        let turns = Turns::new(signal);
        let tasks = self.re.chunks_mut(TASK).zip(self.im.chunks_mut(TASK)).enumerate().collect();
        workers.run(tasks, |(t, (re, im)): (usize, (&mut [f32], &mut [f32])), _| {
            for (k, (re, im)) in re.chunks_mut(SYMBOL_SAMPLES).zip(im.chunks_mut(SYMBOL_SAMPLES)).enumerate() {
                turns.make_phasor(re, im, t*SYMBOL_TASK + k);
            }
        });
    }

    /// Subtracts the signal with the amplitude in estimate and the phasor in re and im.
    fn apply(&self, workers: &Workers, audio: &mut [f32], start: i32) {
        workers.run(audio[at_signal(start)].chunks_mut(TASK).enumerate().collect(), |(t, x), _| {
            self.estimate.remove(x, t*TASK, start, &self.re, &self.im);
        });
    }

    /// Removes all signals from the audio, which has all of them. starts: as remove has found them; a signal without one is left out.
    ///
    /// With F the low-pass filter, F(x c_k*) is the amplitude a_k of signal k, but where signal l overlaps it that also has the share
    /// a_l F(c_l c_k*) of the other one, which is known but for a_l:
    ///
    /// ```text
    /// F(x c_k*) = a_k + sum over l of a_l G_kl,     G_kl = F(c_l c_k*)
    /// ```
    ///
    /// At every point of time these are as many equations as unknown amplitudes. They are solved in rounds: each amplitude from the newest
    /// values of the others (Gauss-Seidel). G is smooth and the phases of the signals differ slowly, so for G one sample of c in
    /// each block is enough, and one point in TOGETHER_STEP samples.
    pub fn remove_together(&mut self, workers: &Workers, audio: &mut [f32], signals: &[Signal], starts: &[Option<i32>]) {
        let list: Vec<(&Signal, i32)> = signals.iter().zip(starts).filter_map(|(signal, start)| start.map(|start| (signal, start))).collect();
        let is_near = |k: usize, l: usize| k != l && (list[k].0.freq - list[l].0.freq).abs() < TOGETHER_NEAR;
        let every = 0..list.len();
        let recording: &[f32] = audio;
        let mut stations = workers.run(every.clone().collect(), |k: usize, _| {
            Station::measure(recording, list[k].0, list[k].1, every.clone().any(|l| is_near(k, l)))
        });
        let pairs: Vec<(usize, usize)> = every.clone().flat_map(|k| (k + 1..list.len()).filter(move |l| is_near(k, *l)).map(move |l| (k, l))).collect();
        let shares = workers.run(pairs.clone(), |(k, l), _| stations[k].share_of(&stations[l]));
        // for each station: the others that overlap it, their share, and its sign, as G_lk is the conjugate of G_kl
        let mut others: Vec<Vec<(usize, usize, f32)>> = vec![Vec::new(); list.len()];
        for (p, (k, l)) in pairs.iter().enumerate() {
            others[*k].push((*l, p, 1.0));
            others[*l].push((*k, p, -1.0));
        }
        let solved = workers.run((0..POINTS.div_ceil(TOGETHER_TASK)).collect(), |t: usize, _| solve(t*TOGETHER_TASK, &stations, &shares, &others));
        for (k, station) in stations.iter_mut().enumerate() {
            if !others[k].is_empty() {
                let change = |p: usize| {                     // what the others have changed
                    let ([re, im], q) = (&solved[p/TOGETHER_TASK][k], p%TOGETHER_TASK);
                    (re[q] - station.at_points[0][p], im[q] - station.at_points[1][p])
                };
                for q in 0..=SUB_BLOCKS {
                    let t = station.start + (q*SUB_BLOCK) as i32;
                    if !(0..SLOT_SAMPLES as i32).contains(&t) { continue; }
                    let (p, v) = (t as usize/TOGETHER_STEP, (t as usize%TOGETHER_STEP) as f32/TOGETHER_STEP as f32);
                    let ((r0, i0), (r1, i1)) = (change(p), change(p + 1));
                    station.re[q] += r0 + v*(r1 - r0);
                    station.im[q] += i0 + v*(i1 - i0);
                }
            }
            self.make_phasor(workers, list[k].0);
            std::mem::swap(&mut self.estimate.re, &mut station.re);
            std::mem::swap(&mut self.estimate.im, &mut station.im);
            self.apply(workers, audio, station.start);
        }
    }
}

// ---- all signals at once -------------------------------------------------------------------

const SLOT_BLOCKS: usize = SLOT_SAMPLES/SUB_BLOCK;
const POINT_BLOCKS: usize = TOGETHER_STEP/SUB_BLOCK;
const POINTS: usize = SLOT_SAMPLES/TOGETHER_STEP + 2;

/// One of the signals that are removed together.
struct Station {
    start: i32,
    /// Its amplitude at its own block edges.
    re: Vec<f32>,
    im: Vec<f32>,
    /// If it overlaps another one: one sample of c for each block of the recording, ...
    c: [Vec<f32>; 2],
    /// ... the blocks it is in, ...
    blocks: std::ops::Range<usize>,
    /// ... and at the points: 1/F(|c|^2), or 0 where the signal is not, and the amplitude.
    share: Vec<f32>,
    at_points: [Vec<f32>; 2],
}

impl Station {
    fn measure(audio: &[f32], signal: &Signal, start: i32, overlaps: bool) -> Self {
        let (turns, x) = (Turns::new(signal), &audio[at_signal(start)]);
        let (mut re, mut im, mut estimate) = ([0.0; SYMBOL_SAMPLES], [0.0; SYMBOL_SAMPLES], Estimate::new());
        let block_of = |sample: i32| (sample - SUB_BLOCK as i32/2 + SUB_BLOCK as i32 - 1).div_euclid(SUB_BLOCK as i32).clamp(0, SLOT_BLOCKS as i32) as usize;
        let blocks = block_of(start)..block_of(start + SIGNAL_SAMPLES as i32);
        let none = || if overlaps { vec![0.0; SLOT_BLOCKS] } else { Vec::new() };
        let mut c = [none(), none()];
        for (s, sums) in estimate.sums.chunks_mut(SYMBOL_BLOCKS).enumerate() {
            turns.make_phasor(&mut re, &mut im, s);
            sum_blocks(&NORMAL, &x[s*SYMBOL_SAMPLES..(s + 1)*SYMBOL_SAMPLES], &re, &im, sums);
            if !overlaps { continue; }
            // the samples that are in the middle of a block of the recording
            let first = start + (s*SYMBOL_SAMPLES) as i32;
            for b in blocks.start.max(block_of(first))..blocks.end.min(block_of(first + SYMBOL_SAMPLES as i32)) {
                let i = ((b*SUB_BLOCK + SUB_BLOCK/2) as i32 - first) as usize;
                (c[0][b], c[1][b]) = (re[i], im[i]);
            }
        }
        estimate.amplitude(&NORMAL);
        let mut station = Self { start, re: estimate.re, im: estimate.im, c, blocks, share: Vec::new(), at_points: [Vec::new(), Vec::new()] };
        if !overlaps { return station; }
        let [filled, _] = station.share_of(&station);
        station.share = vec![0.0; POINTS];
        station.at_points = [vec![0.0; POINTS], vec![0.0; POINTS]];
        for (p, filled) in filled.iter().enumerate() {
            let u = ((p*TOGETHER_STEP) as i32 - start) as f32/SUB_BLOCK as f32;
            let q = u.floor();
            if q < 0.0 || q >= SUB_BLOCKS as f32 || *filled <= TOGETHER_LEAST { continue; }
            let (v, q) = (u - q, q as usize);
            station.share[p] = 1.0/filled;
            for (at, a) in station.at_points.iter_mut().zip([&station.re, &station.im]) { at[p] = a[q] + v*(a[q + 1] - a[q]); }
        }
        station
    }

    /// F(c_l c_k*) at the points for this station k and another one l.
    fn share_of(&self, other: &Self) -> [Vec<f32>; 2] {
        let from = self.blocks.start.max(other.blocks.start);
        let to = self.blocks.end.min(other.blocks.end).max(from);
        let y: Vec<(f64, f64)> = (from..to).map(|b| {
            let (kr, ki, lr, li) = (self.c[0][b], self.c[1][b], other.c[0][b], other.c[1][b]);
            ((lr*kr + li*ki) as f64, (li*kr - lr*ki) as f64)
        }).collect();
        window_sums(&y, from)
    }
}

/// F(y) at the points from its samples in the middle of the blocks of the recording, the first one in block from. In the others it is 0.
fn window_sums(y: &[(f64, f64)], from: usize) -> [Vec<f32>; 2] {
    let (filter, to) = (&*NORMAL, from + y.len());
    let (blocks, half) = (filter.blocks, filter.blocks/2);
    let (half_sin, half_cos) = (PI/blocks as f64).sin_cos();  // from the edge of a block to its middle
    let (mut re, mut im) = (Vec::with_capacity(POINTS), Vec::with_capacity(POINTS));
    let (mut w, mut low, mut high) = ([0.0; 6], from, from);  // sums of y, y cos and y sin over the blocks low ... high - 1
    let turned = |b: usize| {
        let ((r, i), c, s) = (y[b - from], filter.turn_cos[b%blocks], filter.turn_sin[b%blocks]);
        [r, i, r*c, i*c, r*s, i*s]
    };
    for at in (0..POINTS).map(|p| p*POINT_BLOCKS) {
        let (start, end) = (at.saturating_sub(half).max(from), (at + half).min(to));
        while high < end {
            for (w, v) in w.iter_mut().zip(turned(high)) { *w += v; }
            high += 1;
        }
        while low < start && low < high {
            for (w, v) in w.iter_mut().zip(turned(low)) { *w -= v; }
            low += 1;
        }
        if low >= high { w = [0.0; 6]; }
        let (c, s) = (filter.turn_cos[at%blocks], filter.turn_sin[at%blocks]);
        let (cos, sin) = (c*half_cos + s*half_sin, s*half_cos - c*half_sin);
        re.push(((w[0] + w[2]*cos + w[4]*sin)/blocks as f64) as f32);
        im.push(((w[1] + w[3]*cos + w[5]*sin)/blocks as f64) as f32);
    }
    [re, im]
}

/// The amplitudes of the stations that overlap, real and imaginary parts, at the points from ... from + TOGETHER_TASK - 1.
fn solve(from: usize, stations: &[Station], shares: &[[Vec<f32>; 2]], others: &[Vec<(usize, usize, f32)>]) -> Vec<[[f32; TOGETHER_TASK]; 2]> {
    let mut z = vec![[[0.0; TOGETHER_TASK]; 2]; stations.len()];
    let part = |v: &[f32]| -> [f32; TOGETHER_TASK] { std::array::from_fn(|i| v.get(from + i).copied().unwrap_or(0.0)) };
    let shares: Vec<_> = shares.iter().map(|[re, im]| (part(re), part(im))).collect();
    let equations: Vec<_> = stations.iter().zip(others).enumerate().filter(|(_, (_, others))| !others.is_empty())
        .map(|(k, (station, others))| (k, others, part(&station.share), part(&station.at_points[0]), part(&station.at_points[1]))).collect();
    for _ in 0..TOGETHER_ROUNDS {
        for (k, others, share, mr, mi) in &equations {
            let (mut r, mut i) = ([0.0; TOGETHER_TASK], [0.0; TOGETHER_TASK]);
            for (other, pair, sign) in *others {
                let ((gr, gi), [zr, zi]) = (&shares[*pair], &z[*other]);
                for p in 0..TOGETHER_TASK {
                    let q = sign*gi[p];
                    r[p] += gr[p]*zr[p] - q*zi[p];
                    i[p] += gr[p]*zi[p] + q*zr[p];
                }
            }
            let [zr, zi] = &mut z[*k];
            for p in 0..TOGETHER_TASK {
                zr[p] = (mr[p] - share[p]*r[p])/(1.0 + TOGETHER_DAMP);
                zi[p] = (mi[p] - share[p]*i[p])/(1.0 + TOGETHER_DAMP);
            }
        }
    }
    z
}

/// The phase of a signal.
struct Turns<'a> {
    signal: &'a Signal,
    speed: f64,
    /// At the start of each symbol.
    phases: [f64; SYMBOLS],
}

impl<'a> Turns<'a> {
    fn new(signal: &'a Signal) -> Self {
        let speed = TWO_PI*signal.freq as f64/SAMPLE_RATE as f64;
        let mut phase = 0.0;
        let phases = std::array::from_fn(|s| {
            let now = phase;
            phase = (phase + speed*SYMBOL_SAMPLES as f64 + pulses(neighbours(&signal.tones, s), PHASE_BLOCKS))%TWO_PI;
            now
        });
        Self { signal, speed, phases }
    }
    /// The phasor of symbol s.
    fn make_phasor(&self, re: &mut [f32], im: &mut [f32], s: usize) {
        make_phasor(re, im, s, self.phases[s], self.speed, neighbours(&self.signal.tones, s));
    }
}

/// sin and cos of 0 ... 200
#[inline(always)]
fn sin_cos(x: f32x8) -> (f32x8, f32x8) {
    let n = (x*all(TWO_OVER_PI) + all(0.5)).fast_trunc_int();
    let k = f32x8::from_i32x8(n);
    let x = x - k*all(HALF_PI_A) - k*all(HALF_PI_B) - k*all(HALF_PI_C);
    let y = x*x;
    let s = x + x*y*(all(SIN_X3) + y*(all(SIN_X5) + y*all(SIN_X7)));
    let c = all(1.0) + y*all(COS_X2) + y*y*(all(COS_X4) + y*(all(COS_X6) + y*all(COS_X8)));
    let (one, two) = (i32x8::splat(1), i32x8::splat(2));
    let odd = (n & one).simd_eq(one);
    let sign = |quarter: i32x8| f32x8::from_bits(wide::bytemuck::cast((quarter & two) << SIGN_SHIFT));
    (odd.select(c, s) ^ sign(n), odd.select(s, c) ^ sign(n + one))
}

/// The phasor of symbol s, whose phase at the start is phase.
fn make_phasor(re: &mut [f32], im: &mut [f32], s: usize, phase: f64, speed: f64, tones: [f64; PULSE_SYMBOLS]) {
    let table = &*PHASES;
    let count = f32x8::from_array(std::array::from_fn(|i| i as f32));
    let ([after, now, before], [vl, vt, vr]) = (&table.phase_in, tones.map(|tone| all(tone as f32)));
    for b in 0..PHASE_BLOCKS {
        // the phase at the start of the block in double precision, then small steps in single precision
        let p = phase + speed*(b*PHASE_BLOCK) as f64 + pulses(tones, b);
        let start = all((p - TWO_PI*(p/TWO_PI).floor()) as f32);
        for t in (0..PHASE_BLOCK).step_by(LANES) {
            let u = b*PHASE_BLOCK + t;
            let steady = all(speed as f32)*(count + all(t as f32));
            let (sin, cos) = sin_cos(start + (steady + (vl*load(before, u) + vt*load(now, u) + vr*load(after, u))));
            store(cos, re, u);
            store(sin, im, u);
        }
    }
    let scale = |part: &mut [f32], gain: &dyn Fn(f32) -> f32| for (v, ramp) in part.iter_mut().zip(&table.ramp) { *v *= gain(*ramp); };
    for part in [re, im] {
        if s == 0 { scale(&mut part[..RAMP], &|ramp| ramp); }
        if s == SYMBOLS - 1 { scale(&mut part[SYMBOL_SAMPLES - RAMP..], &|ramp| 1.0 - ramp); }
    }
}

// ---- the filter ----------------------------------------------------------------------------

/// For each block of 16 samples of y = x c*: the sums of y, y cos and y sin.
fn sum_blocks(filter: &Filter, x: &[f32], re: &[f32], im: &[f32], sums: &mut [Sums]) {
    let ([c0, c1], [s0, s1]) = (filter.block_cos, filter.block_sin);
    let blocks = x.chunks_exact(SUB_BLOCK).zip(re.chunks_exact(SUB_BLOCK)).zip(im.chunks_exact(SUB_BLOCK));
    for (sums, ((x, re), im)) in sums.iter_mut().zip(blocks) {
        let (x0, x1) = (load(x, 0), load(x, LANES));
        let (r0, r1, q0, q1) = (x0*load(re, 0), x1*load(re, LANES), x0*load(im, 0), x1*load(im, LANES));
        *sums = [sum(r0 + r1), -sum(q0 + q1), sum(r0*c0 + r1*c1), -sum(q0*c0 + q1*c1), sum(r0*s0 + r1*s1), -sum(q0*s0 + q1*s1)];
    }
}

impl Estimate {
    /// The amplitude of the signal at the edges of the blocks.
    fn amplitude(&mut self, filter: &Filter) {
        let (blocks, half) = (filter.blocks, filter.blocks/2);
        let mut total = [0.0; 6];                             // running totals of y, y cos and y sin
        let mut slot = 0;
        for edge in 0..=SUB_BLOCKS + half {
            self.ring[slot] = total;                          // the totals at the last edges
            slot = if slot == blocks { 0 } else { slot + 1 };
            if edge >= half {
                let q = edge - half;                          // its window covers the blocks q - half ... q + half - 1
                let mut window = total;
                if q >= half { for (v, old) in window.iter_mut().zip(&self.ring[slot]) { *v -= old; } }
                let mut gain = 0.5/(filter.length/2) as f64;
                if q <= half { gain *= filter.start_gain[q]; }
                if SUB_BLOCKS - q <= half { gain *= filter.stop_gain[SUB_BLOCKS - q]; }
                let (cos, sin) = (filter.turn_cos[q%blocks], filter.turn_sin[q%blocks]);
                self.re[q] = ((window[0] + window[2]*cos + window[4]*sin)*gain) as f32;
                self.im[q] = ((window[1] + window[3]*cos + window[5]*sin)*gain) as f32;
            }
            if let Some(sums) = self.sums.get(edge) {
                let b = sums.map(f64::from);
                let (c, s) = (filter.turn_cos[edge%blocks], filter.turn_sin[edge%blocks]);
                let turned = [b[0], b[1], b[2]*c + -b[4]*s, b[3]*c + -b[5]*s, b[4]*c + b[2]*s, b[5]*c + b[3]*s];
                for (total, v) in total.iter_mut().zip(turned) { *total += v; }
            }
        }
    }

    /// Subtracts the signal from the samples x, which begin at a block edge first samples after its start. Only from those
    /// that are in the recording.
    fn remove(&self, x: &mut [f32], first: usize, start: i32, re: &[f32], im: &[f32]) {
        let line: [f32; SUB_BLOCK] = std::array::from_fn(|i| i as f32/SUB_BLOCK as f32);
        let recorded = |i: usize| (0..SLOT_SAMPLES as i32).contains(&(start + i as i32));
        for (k, x) in x.chunks_exact_mut(SUB_BLOCK).enumerate() {
            let i = first + k*SUB_BLOCK;
            let b = i/SUB_BLOCK;
            let (r0, q0) = (self.re[b], self.im[b]);
            let (dr, dq) = (self.re[b + 1] - r0, self.im[b + 1] - q0);
            let (re, im) = (&re[i..i + SUB_BLOCK], &im[i..i + SUB_BLOCK]);
            if recorded(i) && recorded(i + SUB_BLOCK - 1) {
                for t in [0, LANES] {
                    let f = load(&line, t);
                    let (r, q) = (all(r0) + all(dr)*f, all(q0) + all(dq)*f);
                    store(load(x, t) - all(2.0)*(r*load(re, t) - q*load(im, t)), x, t);
                }
                continue;
            }
            for t in (0..SUB_BLOCK).filter(|t| recorded(i + t)) {
                x[t] -= 2.0*((r0 + dr*line[t])*re[t] - (q0 + dq*line[t])*im[t]);
            }
        }
    }
}

// ---- the start time ------------------------------------------------------------------------

impl Trial {
    fn new() -> Self {
        Self { estimate: Estimate::new(), rest: vec![0.0; REST_LENGTH], z: vec![ZERO; TRIAL_FFT], ffts: [None, None] }
    }

    /// Power that is left in the band of the signal if it is removed at a start time.
    ///
    /// With fix, that is the power of the whole signal, as in WSJT-X, but see band_power. By default it is what the original express8 measured:
    /// an FFT over the first 7.5 s only, read at twice the frequency of the signal, and raw samples past the end of the FFT.
    fn power_left(&mut self, audio: &[f32], start: i32, re: &[f32], im: &[f32], freq: f32, fix: bool) -> f32 {
        let half = TRIAL_FFT;
        let x = &audio[at_signal(start)];
        sum_blocks(&NORMAL, x, re, im, &mut self.estimate.sums);
        self.estimate.amplitude(&NORMAL);
        // the samples of the signal that are in the recording, the first one at 0; after the signal it is always 0
        let rest = &mut self.rest;
        rest[..SIGNAL_SAMPLES].copy_from_slice(x);
        self.estimate.remove(&mut rest[..SIGNAL_SAMPLES], 0, start, re, im);
        for (i, v) in rest[..SIGNAL_SAMPLES].iter_mut().enumerate() {
            if !(0..SLOT_SAMPLES as i32).contains(&(start + i as i32)) { *v = 0.0; }
        }
        let df = SAMPLE_RATE as f32/SLOT_SAMPLES as f32;
        let (low, high) = (((freq - BAND_BELOW*BAUD)/df) as usize, ((freq + BAND_ABOVE*BAUD)/df) as usize);
        let fft = self.ffts[fix as usize].get_or_insert_with(|| Transform::forward(if fix { ZOOM_FFT } else { half }));
        if fix { return band_power(rest, fft, &mut self.z[..ZOOM_FFT], low, high); }
        let z = &mut self.z[..half];
        for (z, x) in z.iter_mut().zip(rest.chunks_exact(2)) { *z = Complex32::new(x[0], x[1]); }
        fft.run(z);
        let power = |i: usize| {
            if i > half { return (rest[2*i] as f64).powi(2) + (rest[2*i + 1] as f64).powi(2); }
            let (a, b, (sin, cos)) = (z[i%half], z[(half - i)%half], (PI*i as f64/half as f64).sin_cos());
            let (dr, di) = ((a.im + b.im) as f64, (b.re - a.re) as f64);
            let re = 0.5*((a.re + b.re) as f64 + cos*dr + sin*di);
            let im = 0.5*((a.im - b.im) as f64 + cos*di - sin*dr);
            re*re + im*im
        };
        (low..=high).map(power).sum::<f64>() as f32
    }
}
