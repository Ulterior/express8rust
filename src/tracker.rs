// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The channel tracker: soft bits that use all 79 symbols together.
//!
//! The other soft bits compare tones within groups of 1, 2 or 3 symbols, and know nothing of the phase from one group to the
//! next. But the phase of a transmission is continuous, and it only drifts slowly on its way, so what the other symbols say
//! about the phase helps to tell the tones of this one apart. The 21 sync symbols, whose tones are known, help most.
//!
//! The channel multiplies the signal by a complex gain: one of TRACK_LEVELS amplitudes and TRACK_PHASES phases, which wander
//! from symbol to symbol. The forward-backward algorithm gives the probability of every tone of every symbol, given all the
//! others. How fast the gain wanders is not known, nor the last bit of frequency offset, so several models are run and
//! averaged, each with the probability that it explains the recording. That probability against noise alone also tells if
//! there is a signal at all.
//!
//! Models that are alike run side by side, one in each lane of a vector, see [`Family`].

use std::sync::LazyLock;

use crate::constants::*;
use crate::ldpc_decoder::SoftBits;
use crate::simd::{all, f32x8, largest, load, sum};

const PHASES: usize = TRACK_PHASES;
const HALF: usize = PHASES/2;
const SETS: usize = TRACK_LEVELS + 1;
/// Vectors with all steady models.
const STEADY_VECTORS: usize = (2*TRACK_STEADY_OFFSETS as usize + 1).div_ceil(LANES);

/// Power of each tone of each symbol.
pub type Power = [[f32; TONES]; SYMBOLS];
/// Amplitudes, in the order of the bits they stand for.
pub type Amplitude = [(f32x8, f32x8); SYMBOLS];
pub type Tones = [u8; SYMBOLS];

/// Something for each phase of a steady signal, and then of each amplitude of a fading one.
type OfGain = [f32; SETS*PHASES];
/// The same as vectors, for each number that the bits of a symbol can have.
type OfTone = [[f32x8; SETS*PHASES/LANES]; TONES];
/// Vectors with one model per lane: of fading models one for each amplitude, of steady ones as many as it takes for all.
type Row<const V: usize> = [f32x8; V];
/// The gain: a probability for each phase, amplitude and model.
type State<const V: usize> = [Row<V>; PHASES];

// ---- models --------------------------------------------------------------------------------

/// How the gain changes from one symbol to the next.
struct Model {
    /// Standard deviation of the phase.
    step: f32,
    /// Probability that the amplitude stays.
    stay: f32,
    /// Of the frequency, in steps.
    offset: i32,
    /// Logarithm of the probability of this model.
    odds: f32,
}

impl Model {
    fn all(step: f32, stay: f32, offsets: i32) -> impl Iterator<Item = Self> {
        (-offsets..=offsets).map(move |offset| Self { step, stay, offset, odds: -((2*offsets + 1) as f64).ln() as f32 })
    }

    /// The probability of a turn by h - HALF phases, for each h.
    fn turns(&self) -> [f64; PHASES] {
        let chance = |h: usize, whole: f64| {
            let phase = TWO_PI*((h as f64 - HALF as f64)/PHASES as f64 + whole);
            (-0.5*((phase - self.offset as f64*TRACK_OFFSET)/self.step as f64).powi(2)).exp()
        };
        let mut p: [f64; PHASES] = std::array::from_fn(|h| [-1.0, 0.0, 1.0].iter().map(|whole| chance(h, *whole)).sum());
        let limit = TRACK_TAP_MIN*p.iter().sum::<f64>();
        for (h, p) in p.iter_mut().enumerate() { if h == 0 || *p < limit { *p = 0.0; } }  // half a turn has no direction
        let kept: f64 = p.iter().sum();
        p.map(|p| p/kept)
    }
}

/// Models with the same amplitudes that run side by side.
struct Family<const V: usize> {
    models: Vec<Model>,
    fades: bool,
    /// The probability of a turn by low + h phases, for each h.
    low: isize,
    taps: Vec<Row<V>>,
    stay: f32x8,
    share: f32x8,
}

/// A value for each model, one per lane, and 0 where there is none.
fn lanes(models: &[Model], first: usize, value: impl Fn(&Model) -> f64) -> f32x8 {
    f32x8::from_array(std::array::from_fn(|i| models.get(first + i).map_or(0.0, &value) as f32))
}

impl<const V: usize> Family<V> {
    fn new(fades: bool, models: Vec<Model>) -> Self {
        let turns: Vec<_> = models.iter().map(Model::turns).collect();
        let used: Vec<usize> = (0..PHASES).filter(|h| turns.iter().any(|t| t[*h] > 0.0)).collect();
        let (from, to) = (used[0], used[used.len() - 1]);
        let row = |h: usize| std::array::from_fn(|v| {
            let first = if fades { 0 } else { v*LANES };
            f32x8::from_array(std::array::from_fn(|i| turns.get(first + i).map_or(0.0, |t| t[h] as f32)))
        });
        Self {
            fades,
            low: from as isize - HALF as isize,
            taps: (from..=to).map(row).collect(),
            stay: lanes(&models, 0, |m| m.stay as f64),
            share: lanes(&models, 0, |m| (1.0 - m.stay as f64)/TRACK_LEVELS as f64),
            models,
        }
    }
}

// The first of these, where the gain fades fast, serves alone for a first test.
static FADING: LazyLock<Family<TRACK_LEVELS>> = LazyLock::new(|| {
    Family::new(true, Model::all(TRACK_FAST_STEP, TRACK_FAST_STAY, 0).chain(Model::all(TRACK_SLOW_STEP, TRACK_SLOW_STAY, TRACK_SLOW_OFFSETS))
        .chain(Model::all(TRACK_LOOSE_STEP, TRACK_LOOSE_STAY, 0)).collect())
});
static STEADY: LazyLock<Family<STEADY_VECTORS>> = LazyLock::new(|| {
    Family::new(false, Model::all(TRACK_STEADY_STEP, 1.0, TRACK_STEADY_OFFSETS).collect())
});

// ---- mathematics ---------------------------------------------------------------------------

/// e^x for x up to 0, with a relative error below 1e-4. Everything below TRACK_LOG_MIN counts as that: a symbol that is hit by
/// something else must not rule out the right tones.
#[inline(always)]
fn exp(x: f32x8) -> f32x8 {
    let x = x.fast_max(all(TRACK_LOG_MIN));
    let n = x*all(ONE_OVER_LN_2) + all(FLOAT_TO_INT);         // the lowest bits are now a whole number
    let k = n - all(FLOAT_TO_INT);
    let f = x - k*all(LN_2_A) - k*all(LN_2_B);
    let p = (((all(EXP_X4)*f + all(EXP_X3))*f + all(0.5))*f + all(1.0))*f + all(1.0);
    f32x8::from_bits(p.to_bits() + (n.to_bits() << FLOAT_EXP_SHIFT))
}

/// Natural logarithm, with a relative error below 1e-9. Those of the operating systems differ in the last digit, and so would
/// the decodes.
fn ln(x: f64) -> f64 {
    let bits = x.to_bits();
    let mut e = (bits >> DOUBLE_EXP_SHIFT) as i32 - DOUBLE_EXP_BIAS;
    let mut m = f64::from_bits(bits & DOUBLE_FRACTION | 1f64.to_bits());
    if m > SQRT_2 {
        m *= 0.5;
        e += 1;
    }
    let s = (m - 1.0)/(m + 1.0);                              // ln m = 2 artanh((m - 1)/(m + 1))
    let q = s*s;
    e as f64*LN_2 + 2.0*s*(1.0 + q*(1.0/3.0 + q*(1.0/5.0 + q*(1.0/7.0 + q*(1.0/9.0 + q*(1.0/11.0))))))
}

/// The logarithm of a product of many small numbers.
struct Product {
    log: f64,
    rest: f64,
}

impl Product {
    #[inline(always)]
    fn times(&mut self, x: f64) {
        self.rest *= x;
        if self.rest < TINY_PRODUCT { *self = Self { log: self.log + ln(self.rest), rest: 1.0 }; }
    }
    fn ln(&self) -> f32 {
        (self.log + ln(self.rest)) as f32
    }
}

#[inline(always)]
fn inverse(x: f32x8) -> f32x8 {
    x.simd_gt(all(0.0)).select(all(1.0)/x, all(0.0))
}

// ---- symbols -------------------------------------------------------------------------------

/// The number of a symbol in its Costas array, if it is a sync symbol.
#[inline(always)]
fn sync_of(k: usize) -> Option<usize> {
    Some(k%COSTAS_STEP).filter(|i| *i < COSTAS_LEN)
}
/// The data symbols: the number of each, and among all symbols.
fn data_symbols() -> impl Iterator<Item = (usize, usize)> {
    (0..SYMBOLS).filter(|k| sync_of(*k).is_none()).enumerate()
}
/// The number that the bits of a tone have.
fn number_of(tone: usize) -> usize {
    GRAY_MAP.iter().position(|t| *t == tone).unwrap_or(0)
}
/// Is the symbol outside the recording?
#[inline(always)]
fn is_erased(p: &[f32; TONES]) -> bool {
    p[0] + p[1] == 0.0
}

/// Power of the noise in a tone, and of the signal.
#[derive(Clone, Copy)]
struct Levels {
    noise: f32,
    signal: f32,
}

impl Levels {
    /// Measures them in the sync symbols. Symbols with far more noise than most, from a pulse, do not count.
    fn of_sync(power: &Power) -> Self {
        let heard = power.iter().enumerate().filter_map(|(k, p)| sync_of(k).map(|i| (p, COSTAS[i]))).filter(|(p, _)| !is_erased(p));
        let pairs: Vec<(f32, f32)> = heard.map(|(p, tone)| (p[tone], sum(load(p, 0)) - p[tone])).collect();
        let mut sorted: Vec<f32> = pairs.iter().map(|(_, off)| *off).collect();
        sorted.sort_by(f32::total_cmp);
        let limit = TRACK_PULSE*sorted.get(sorted.len()/2).copied().unwrap_or(0.0);
        let (mut on, mut off, mut count) = (0.0, 0.0, 0);
        for pair in pairs.iter().filter(|(_, off)| *off <= limit) {
            on += pair.0;
            off += pair.1;
            count += 1;
        }
        let count = count.max(1);
        let noise = off/((TONES - 1)*count) as f32;
        let signal = (on/count as f32 - noise).max(TRACK_SNR_MIN*noise);
        let noise = noise.max(signal/TRACK_SNR_MAX);          // no need to tell strong signals apart
        Self { noise: if noise > 0.0 { noise } else { 1.0 }, signal }
    }

    /// Measures them with a known message: the noise in all other tones, for each tone by itself.
    fn of_message(power: &Power, tones: &Tones, sync: Self) -> (Self, [f32; TONES]) {
        let heard = || power.iter().zip(tones).filter(|(p, _)| !is_erased(p));
        let (mut noises, mut total, mut count) = ([sync.noise; TONES], 0.0, 0);
        for (t, noise) in noises.iter_mut().enumerate() {
            let (sum, n) = heard().filter(|(_, tone)| **tone as usize != t).fold((0.0, 0), |(sum, n), (p, _)| (sum + p[t], n + 1));
            if n > 0 { *noise = sum/n as f32; }
            total += sum;
            count += n;
        }
        let noise = if count > 0 { total/count as f32 } else { sync.noise };
        for v in &mut noises { *v = v.max(TRACK_TONE_NOISE_MIN*noise); }
        let (on, n) = heard().fold((0.0, 0), |(on, n), (p, tone)| (on + (p[*tone as usize] - noises[*tone as usize]), n + 1));
        let signal = (if n > 0 { on/n as f32 } else { 0.0 }).max(TRACK_SNR_MIN*noise);
        let low = signal/(TRACK_SNR_MAX*noise);
        if low > 1.0 { for v in &mut noises { *v *= low; } }
        (Self { noise, signal }, noises)
    }

    /// How much more noise a symbol has than usual: 1 unless it is far more, which is a pulse.
    #[inline(always)]
    fn pulse(self, p: &[f32; TONES]) -> f32 {
        let v = load(p, 0);
        let more = (sum(v) - largest(v))/(TRACK_WEAK_TONES*self.noise);
        if more >= TRACK_PULSE { more } else { 1.0 }
    }
}

/// A quick test for a signal: the log of its probability against noise alone, from the powers of the tones, as if the gain
/// changed completely from symbol to symbol.
pub fn quick_test(power: &Power) -> f32 {
    let levels = Levels::of_sync(power);
    let (mut total, mut product) = (0.0, Product { log: 0.0, rest: 1.0 });
    for (k, p) in power.iter().enumerate().filter(|(_, p)| !is_erased(p)) {
        let noise = levels.noise*levels.pulse(p);
        let snr = levels.signal/noise;
        let g = snr/(1.0 + snr)/noise;
        let (v, most) = (load(p, 0), largest(load(p, 0)));
        let e = exp((v - all(most))*all(g));
        product.times((sync_of(k).map_or(sum(e)/TONES as f32, |i| e.to_array()[COSTAS[i]])/(1.0 + snr)) as f64);
        total += most*g;
    }
    total + product.ln()
}

/// The log of the likelihood of the powers of a symbol, relative to the noise, if there is only noise and a few tones are hit,
/// against the usual noise.
#[inline(always)]
fn less_likely(ratio: f32x8) -> f32x8 {
    let x = ratio*all(1.0 - 1.0/TRACK_HIT_NOISE);
    let some = exp(-x)*all(1.0 - TRACK_HIT) + all(TRACK_HIT/TRACK_HIT_NOISE);
    -x - f32x8::from_array(some.to_array().map(|v| ln(v as f64) as f32))
}

/// The noise of each tone relative to the mean, from the weakest of its powers: the signal is in it only now and then.
pub fn uneven_noise(power: &Power) -> [f32; TONES] {
    let calm: [f64; TONES] = std::array::from_fn(|t| {
        let is_free = |k: usize| !is_erased(&power[k]) && sync_of(k).is_none_or(|i| COSTAS[i] != t);
        let mut powers: Vec<f32> = (0..SYMBOLS).filter(|k| is_free(*k)).map(|k| power[k][t]).collect();
        powers.sort_by(f32::total_cmp);
        let few = (TRACK_CALM*powers.len() as f32) as usize;
        if few > 0 { powers[..few].iter().map(|p| *p as f64).sum::<f64>()/few as f64 } else { 0.0 }
    });
    let mean = calm.iter().sum::<f64>()/TONES as f64;
    calm.map(|calm| if mean > 0.0 { ((calm/mean) as f32).max(TRACK_UNEVEN_MIN) } else { 1.0 })
}

// ---- from symbol to symbol -----------------------------------------------------------------

/// The gain times the likelihood of a symbol, summed over the tones, and its sum for each model: one vector for fading models,
/// else as many as a row has.
#[inline(always)]
fn hear<const V: usize>(fades: bool, gain: &State<V>, sums: &OfGain) -> (State<V>, Row<V>) {
    let (mut product, mut total) = (*gain, [all(0.0); V]);
    for (q, row) in product.iter_mut().enumerate() {
        for (v, p) in row.iter_mut().enumerate() {
            *p *= all(sums[if fades { (1 + v)*PHASES + q } else { q }]);
            total[if fades { 0 } else { v }] += *p;
        }
    }
    (product, total)
}

/// The gain one symbol further, or back. What is less than TRACK_GAIN_MIN becomes 0.
#[inline(always)]
fn wander<const V: usize>(family: &Family<V>, from: &State<V>, scale: &Row<V>, back: bool) -> State<V> {
    let mut to = [[all(0.0); V]; PHASES];
    let least = scale.map(|scale| inverse(scale)*all(TRACK_GAIN_MIN));
    // turned by h phases: phase q gets what was at q - h. Two rows at a time keep the processor busy.
    let (first, step) = if back { (family.low, 1) } else { (-family.low, usize::MAX) };
    for (n, rows) in to.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let mut at = (2*n).wrapping_add_signed(first);
        let mut sums = [[all(0.0); V]; 2];
        for tap in &family.taps {
            let (a, b) = (&from[at%PHASES], &from[at.wrapping_add(1)%PHASES]);
            for v in 0..V {
                sums[0][v] += tap[v]*a[v];
                sums[1][v] += tap[v]*b[v];
            }
            at = at.wrapping_add(step);
        }
        for (row, sum) in rows.iter_mut().zip(&sums) {
            let others = if family.fades { sum.iter().fold(all(0.0), |others, v| others + *v)*family.share } else { all(0.0) };
            for v in 0..V {
                let (sum, model) = if family.fades { (family.stay*sum[v] + others, 0) } else { (sum[v], v) };
                row[v] = (sum & sum.simd_gt(least[model]))*scale[model];
            }
        }
    }
    to
}

/// The working space of a family.
struct Run<const V: usize> {
    family: &'static Family<V>,
    /// The gain on the way through the symbols, before each one.
    forward: Vec<State<V>>,
    evidence: Vec<f32>,
    /// Models that are not far less likely than the best.
    useful: Vec<bool>,
}

impl<const V: usize> Run<V> {
    fn new(family: &'static Family<V>) -> Self {
        let models = family.models.len();
        Self { family, forward: vec![[[all(0.0); V]; PHASES]; SYMBOLS], evidence: vec![0.0; models], useful: vec![true; models] }
    }

    /// Through all symbols. Sets the evidence: the log of the probability of the recording against noise alone.
    fn go_forward(&mut self, sums: &[OfGain], top: f32) {
        self.evidence.fill(f32::NEG_INFINITY);
        if !self.useful.contains(&true) { return; }
        let family = self.family;
        let mut products: Vec<Product> = family.models.iter().map(|m| Product { log: (m.odds + top) as f64, rest: 1.0 }).collect();
        let mut gain = [[all(1.0/(PHASES*if family.fades { TRACK_LEVELS } else { 1 }) as f32); V]; PHASES];
        for (before, sums) in self.forward.iter_mut().zip(sums) {
            *before = gain;
            let (heard, total) = hear(family.fades, &gain, sums);
            for (product, s) in products.iter_mut().zip(total.map(|t| t.to_array()).as_flattened()) {
                product.times(if *s > 0.0 { *s } else { TINY } as f64/TRACK_SCALE as f64);
            }
            gain = wander(family, &heard, &total.map(inverse), false);
        }
        for ((evidence, product), useful) in self.evidence.iter_mut().zip(&products).zip(&self.useful) {
            if *useful { *evidence = product.ln(); }
        }
    }

    /// The way back. Sets the states: the probability of the gain of every data symbol without its own tones, for each model as
    /// much as its share.
    fn go_back(&self, sums: &[OfGain], most: f32, states: &mut [OfGain]) {
        if !self.useful.contains(&true) { return; }
        let family = self.family;
        let share = |m: usize| if self.useful.get(m) == Some(&true) { exp(all(self.evidence[m] - most)).to_array()[0] } else { 0.0 };
        let shares: Row<V> = std::array::from_fn(|v| f32x8::from_array(std::array::from_fn(|i| share(v*LANES + i))));
        let mut gain = [[all(1.0); V]; PHASES];
        for k in (COSTAS_LEN..SYMBOLS).rev() {
            if sync_of(k).is_none() {
                let mut both = gain;
                for (both, before) in both.iter_mut().zip(&self.forward[k]) { for v in 0..V { both[v] *= before[v]; } }
                let (_, total) = hear(family.fades, &both, &sums[k]);
                let scale: Row<V> = std::array::from_fn(|v| inverse(total[v])*all(TRACK_SCALE)*shares[v]);
                for (q, row) in both.iter().enumerate() {
                    if family.fades { for (v, p) in row.iter().enumerate() { states[k][(1 + v)*PHASES + q] = sum(*p*scale[0]); } }
                    else { states[k][q] = sum((0..V).fold(all(0.0), |sum, v| sum + row[v]*scale[v])); }
                }
            }
            let (heard, total) = hear(family.fades, &gain, &sums[k]);
            gain = wander(family, &heard, &total.map(inverse), true);
        }
    }

    /// Forgets models that are much less likely than the best. Returns the sum of the others.
    fn choose(&mut self, most: f32) -> f32 {
        let mut total = 0.0;
        for (evidence, useful) in self.evidence.iter().zip(&mut self.useful) {
            if *evidence < most - TRACK_UNLIKELY { *useful = false; }
            else { total += exp(all(*evidence - most)).to_array()[0]; }
        }
        total
    }
}

/// What is known about the tones from elsewhere.
#[derive(Clone, Copy)]
pub enum Known<'a> {
    Nothing,
    /// All of them.
    Tones(&'a Tones),
    /// The log-likelihood ratios of the bits.
    Bits(&'a SoftBits),
}

/// Working memory. An object is for one thread.
pub struct Tracker {
    fading: Run<TRACK_LEVELS>,
    steady: Run<STEADY_VECTORS>,
    /// For each symbol the likelihoods, divided by the largest one of the symbol, whose logarithm is in top, for a steady signal
    /// and a fading one.
    like: Vec<OfTone>,
    top: [(f32, f32); SYMBOLS],
    /// The likelihoods summed over the tones, times TRACK_SCALE, and the probability of the gain without this symbol.
    sums: Vec<OfGain>,
    states: Vec<OfGain>,
    /// Probability of each tone from elsewhere, by the number of its bits.
    chance: [[f32; TONES]; SYMBOLS],
    /// The run through the fading models is still right.
    is_ready: bool,
}

impl Tracker {
    pub fn new() -> Self {
        Self {
            fading: Run::new(&FADING),
            steady: Run::new(&STEADY),
            like: vec![[[all(0.0); SETS*PHASES/LANES]; TONES]; SYMBOLS],
            top: [(0.0, 0.0); SYMBOLS],
            sums: vec![[0.0; SETS*PHASES]; SYMBOLS],
            states: vec![[0.0; SETS*PHASES]; SYMBOLS],
            chance: [[0.0; TONES]; SYMBOLS],
            is_ready: false,
        }
    }

    /// Prepares the likelihoods of the symbols. tones: those of the message, if one is known.
    pub fn prepare(&mut self, power: &Power, amplitude: &Amplitude, tones: Option<&Tones>) {
        self.prepare_for(power, amplitude, tones, &[1.0; TONES], false);
    }

    /// The same if there may be other stations in the way. uneven: the noise of each tone relative to the mean. hit: a small
    /// share of the tones may have far more noise than usual. A tone much stronger than the signal can be then says little,
    /// instead of being strong evidence.
    pub fn prepare_for(&mut self, power: &Power, amplitude: &Amplitude, tones: Option<&Tones>, uneven: &[f32; TONES], hit: bool) {
        static AMPLITUDES: LazyLock<[f32; SETS]> = LazyLock::new(|| {
            // of fading: equally likely, with a Rayleigh distribution of mean square 1
            std::array::from_fn(|l| if l == 0 { 1.0 } else { (-(1.0 - (l as f64 - 0.5)/TRACK_LEVELS as f64).ln()).sqrt() as f32 })
        });
        let circle = |part: fn(f64) -> f64| f32x8::from_array(std::array::from_fn(|q| part(TWO_PI*q as f64/PHASES as f64) as f32));
        let (cos, sin) = (circle(f64::cos), circle(f64::sin));
        self.fading.useful.fill(true);
        self.steady.useful.fill(true);
        self.is_ready = false;
        let sync = Levels::of_sync(power);
        let (levels, noises) = tones.map_or((sync, [sync.noise; TONES]), |tones| Levels::of_message(power, tones, sync));
        let noises = load(&noises, 0)*load(uneven, 0);
        let root = levels.signal.sqrt();
        for (k, p) in power.iter().enumerate() {
            let like = &mut self.like[k];
            if is_erased(p) {
                *like = [[all(1.0); SETS*PHASES/LANES]; TONES];
                self.top[k] = (0.0, 0.0);
                continue;
            }
            let v = load(p, 0);
            let more = match tones {
                None => levels.pulse(p),
                Some(tones) => {
                    let (r, tone) = (v/noises, tones[k] as usize);
                    let r = (sum(r) - r.to_array()[tone])/(TONES - 1) as f32;
                    if r >= TRACK_PULSE { r } else { 1.0 }
                }
            };
            let (noise, size) = (noises*all(more), v.sqrt());
            let less = if hit { less_likely(v/noise) } else { all(0.0) };
            let top = AMPLITUDES.map(|a| largest((all(2.0*a*root)*size - all(a*root*(a*root)))/noise + less));
            let top_fading = top[1..].iter().fold(f32::NEG_INFINITY, |most, v| most.max(*v));
            self.top[k] = (top[0], top_fading);
            let less = less.to_array();
            let (noise, r, i) = (noise.to_array(), amplitude[k].0.to_array(), amplitude[k].1.to_array());
            for (b, like) in like.iter_mut().enumerate() {
                let n = noise[GRAY_MAP[b]];
                for (l, pair) in like.as_chunks_mut::<{ PHASES/LANES }>().0.iter_mut().enumerate() {
                    let a = AMPLITUDES[l]*root;
                    let slope = 2.0*a/n;
                    let z = all(-a*a/n - if l == 0 { top[0] } else { top_fading } + less[GRAY_MAP[b]]);
                    let x = all(slope*r[b])*cos + all(slope*i[b])*sin;
                    *pair = [exp(z + x), exp(z - x)];         // the second one is half a turn further
                }
            }
        }
    }

    /// Sets the probabilities of the tones before the recording is heard, and sums the likelihoods over the tones.
    fn sum_tones(&mut self, known: Known) {
        let mut data = 0;
        for k in 0..SYMBOLS {
            let tone = sync_of(k).map(|i| COSTAS[i]).or(if let Known::Tones(tones) = known { Some(tones[k] as usize) } else { None });
            let like = &self.like[k];
            let row = if let Some(tone) = tone {
                let number = number_of(tone);
                self.chance[k] = std::array::from_fn(|t| (t == number) as u8 as f32);
                like[number]
            } else {
                if let Known::Bits(prior) = known {
                    let bit = |t: usize, b: usize| if t >> (SYMBOL_BITS - 1 - b) & 1 != 0 { prior[data + b] } else { -prior[data + b] };
                    let x = f32x8::from_array(std::array::from_fn(|t| 0.5*(bit(t, 0) + bit(t, 1) + bit(t, 2))));
                    let e = exp(x - all(largest(x)));
                    self.chance[k] = (e/all(sum(e))).to_array();
                } else {
                    self.chance[k] = [1.0/TONES as f32; TONES];
                }
                let chance = &self.chance[k];
                std::array::from_fn(|i| (0..TONES).fold(all(0.0), |sum, t| sum + all(chance[t])*like[t][i]))
            };
            if sync_of(k).is_none() { data += SYMBOL_BITS; }
            for (to, v) in self.sums[k].as_chunks_mut::<LANES>().0.iter_mut().zip(row) { *to = (v*all(TRACK_SCALE)).to_array(); }
        }
    }

    fn run_fading(&mut self, known: Known) {
        self.sum_tones(known);
        self.fading.go_forward(&self.sums, self.top.iter().fold(0.0, |sum, top| sum + top.1));
    }

    /// The evidence of the first model alone, for a first test.
    pub fn first(&mut self) -> f32 {
        self.run_fading(Known::Nothing);
        self.is_ready = true;
        self.fading.evidence[0]
    }

    /// Runs all models that were likely enough every time since prepare. Returns the log of the probability of the recording
    /// against noise alone.
    pub fn evidence(&mut self, known: Known) -> f32 {
        let (most, total) = self.run(known);
        most + ln(total as f64) as f32
    }

    fn run(&mut self, known: Known) -> (f32, f32) {
        if !self.is_ready || !matches!(known, Known::Nothing) { self.run_fading(known); }
        self.is_ready = false;
        self.steady.go_forward(&self.sums, self.top.iter().fold(0.0, |sum, top| sum + top.0));
        let most = self.fading.evidence.iter().chain(&self.steady.evidence).fold(f32::NEG_INFINITY, |most, e| most.max(*e));
        (most, self.fading.choose(most) + self.steady.choose(most))
    }

    /// The same. Also sets the soft bits, without what was known about them.
    pub fn track(&mut self, known: Known, soft: &mut SoftBits) -> f32 {
        let (most, total) = self.run(known);
        self.states.fill([0.0; SETS*PHASES]);
        self.fading.go_back(&self.sums, most, &mut self.states);
        self.steady.go_back(&self.sums, most, &mut self.states);
        for (n, k) in data_symbols() {
            let states: [f32x8; SETS*PHASES/LANES] = std::array::from_fn(|i| load(&self.states[k], i*LANES));
            let of_tone = |t: usize| states.iter().zip(&self.like[k][t]).fold(all(0.0), |sum, (state, like)| sum + *state**like);
            let post: [f32; TONES] = std::array::from_fn(|t| sum(of_tone(t))*self.chance[k][t]);
            for b in 0..SYMBOL_BITS {
                let (mut on, mut off) = (TINY, TINY);
                for (t, p) in post.iter().enumerate() { if t >> (SYMBOL_BITS - 1 - b) & 1 != 0 { on += p; } else { off += p; } }
                let i = SYMBOL_BITS*n + b;
                soft[i] = ln((on/off) as f64) as f32 - if let Known::Bits(prior) = known { prior[i] } else { 0.0 };
            }
        }
        most + ln(total as f64) as f32
    }
}
