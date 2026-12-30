// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Demodulates and decodes one candidate.

use rustfft::num_complex::Complex32;

use crate::band::{Band, Failure};
use crate::callsigns::Callsigns;
use crate::constants::*;
use crate::fft::{Transform, ZERO};
use crate::ldpc_code::{self, Message, message_of};
use crate::ldpc_decoder::{KnownBits, LdpcDecoder, SoftBits, Tries};
use crate::message;
use crate::search::Candidate;
use crate::simd::{all, f32x4, f32x8, larger, largest, load, split, store, sum};
use crate::tables::TABLES;
use crate::tracker::{self, Known, Tracker};

/// A decoded signal.
pub struct Signal {
    pub message: Message,
    pub tones: [u8; SYMBOLS],
    pub freq: f32,
    /// Start in s from the beginning of the recording.
    pub time: f32,
    pub snr: f32,
    pub sync: f32,
    pub errors: i32,
    pub distance: f32,
    pub apriori: i32,
    /// Only the methods that came last have found it, see Decoder. This is how it would have failed without them.
    pub extra: Option<Failure>,
}

/// Power of the noise in a bin of the sync search: for the SNR, and the lowest it may be.
#[derive(Clone, Copy)]
pub struct Noise {
    pub printed: f32,
    pub least: f32,
}

/// A message that is partly known.
pub struct Apriori {
    pub kind: i32,
    pub message: Message,
    pub known: KnownBits,
}

impl Apriori {
    fn is_set(&self, bit: usize) -> bool {
        self.message >> (MSG_BITS - 1 - bit) & 1 != 0
    }
}

/// What all candidates of a pass share.
pub struct Context<'a> {
    pub band: &'a Band,
    pub depth: i32,
    pub extra_deep: bool,
    pub calls: &'a Callsigns,
    pub apriori: &'a [Apriori],
    pub qso_freq: i32,
}

/// For the finder of expected messages, see expected.rs: the amplitudes of all tones of all symbols, divided by the noise, and the power of
/// that noise.
pub struct ToneAmplitudes {
    pub re: [[f32; TONES]; SYMBOLS],
    pub im: [[f32; TONES]; SYMBOLS],
    pub noise: [[f32; TONES]; SYMBOLS],
}

impl ToneAmplitudes {
    pub fn new() -> Self {
        let zero = [[0.0; TONES]; SYMBOLS];
        Self { re: zero, im: zero, noise: zero }
    }
}

/// Working memory. An object is for one thread; several of them work at once and only read what they share.
pub struct Demodulator {
    fft: Transform,
    ldpc: LdpcDecoder,
    /// Made when it is first needed.
    tracker: Option<Box<Tracker>>,
    z: Vec<Complex32>,
    /// The signal at 200 samples per second.
    re: Vec<f32>,
    im: Vec<f32>,
    /// Power of each tone of each symbol.
    power: tracker::Power,
    /// Amplitudes, in the order of the bits they stand for.
    amplitude: tracker::Amplitude,
    /// Soft bits: from 1, 2 and 3 symbols, and ratios.
    soft: [SoftBits; LLR_SETS],
    /// A signal that only the lower noise level lets through. What else there is to try may find a better one.
    kept: Option<Signal>,
    /// The attempts of the error correction that have failed on the same data in an earlier pass.
    failed: usize,
    /// What the soft bits of the tracker promised in the first round.
    hope: f32,
}

impl Demodulator {
    pub fn new() -> Self {
        Self {
            fft: Transform::backward(DOWN_FFT),
            ldpc: LdpcDecoder::new(),
            tracker: None,
            z: vec![ZERO; DOWN_FFT],
            re: vec![0.0; DOWN_SAMPLES + LANES],
            im: vec![0.0; DOWN_SAMPLES + LANES],
            power: [[0.0; TONES]; SYMBOLS],
            amplitude: [(all(0.0), all(0.0)); SYMBOLS],
            soft: [[0.0; BIT_PAD]; LLR_SETS],
            kept: None,
            failed: 0,
            hope: 0.0,
        }
    }

    /// Returns the signal, or why there is none. again: the tracker of depth 2 has failed with it on the same data
    pub fn decode(&mut self, candidate: &Candidate, noise: Noise, again: bool, context: &Context) -> Result<Signal, Failure> {
        const MIDDLE: usize = FREQ_OFFSETS/2;
        self.kept = None;
        self.failed = if again { TRACK_OSD_TRIES } else { 0 };
        let mut freq = candidate.freq;
        self.downsample(context.band, freq);
        // time within +-50 ms, then frequency within +-2.5 Hz
        let nominal = ((candidate.time + NOMINAL_START)*DOWN_RATE as f32 + 0.5).floor() as i32;
        let mut start = 0;
        let mut most = 0.0;
        for i in nominal - TIME_SEARCH..=nominal + TIME_SEARCH {
            let power = self.sync_power(i, MIDDLE);
            if power > most { (most, start) = (power, i); }
        }
        let mut offset = MIDDLE;
        most = 0.0;
        for f in 0..FREQ_OFFSETS {
            let power = self.sync_power(start, f);
            if power > most { (most, offset) = (power, f); }
        }
        if offset != MIDDLE {
            freq += (offset as f32 - MIDDLE as f32)*FREQ_STEP;
            self.downsample(context.band, freq);
        }
        // time again, within +-20 ms
        most = f32::MIN;
        for i in start - TIME_REFINE..=start + TIME_REFINE {
            let power = self.sync_power(i, MIDDLE);
            if power > most { (most, start) = (power, i); }
        }

        let good = self.sync_symbols(start);
        if good <= SYNC_REJECT { return Err(Failure::Sync); }
        self.data_symbols(start);
        self.soft_bits();
        let away = (freq - context.qso_freq as f32).abs();
        let known = context.apriori.iter().filter(|apriori| apriori.kind < AP_BOTH_CALLS || away <= AP_WIDTH);
        let place = Place { freq, start, good, sync: candidate.sync, noise, is_second: false };
        let signal = if context.extra_deep { self.track(&place, context, known, away <= QSO_NEAR)? } else { self.correct(&place, context, known)? };
        let failure = if context.apriori.is_empty() { Failure::Decode } else { Failure::TryAgain };
        signal.or_else(|| self.kept.take().map(|signal| Signal { extra: Some(failure), ..signal })).ok_or(failure)
    }

    /// Error correction with one set of soft bits after the other.
    fn correct<'a>(&mut self, place: &Place, context: &Context, known: impl Iterator<Item = &'a Apriori>) -> Result<Option<Signal>, Failure> {
        let tries = match context.depth { DEPTH_FAST => Tries::Nothing, DEPTH_NORMAL => Tries::Received, _ => Tries::Sums(OSD_TRIES_DEEP) };
        for set in 0..LLR_SETS {
            if self.ldpc.decode(&self.soft[set], &NOTHING_KNOWN, tries) && let Some(signal) = self.accept(place, context, None)? { return Ok(Some(signal)); }
        }
        for apriori in known {
            if self.ldpc.decode(&with_known(&self.soft[0], apriori), &apriori.known, tries)
                && let Some(signal) = self.accept(place, context, Some(apriori))? { return Ok(Some(signal)); }
        }
        Ok(if context.depth != DEPTH_FAST && place.good >= SYNC_SECOND_TRY { self.second_try(place, context) } else { None })
    }

    /// The same with the channel tracker. is_near: is this the frequency of the contact, where known bits may help even if there
    /// seems to be no signal?
    fn track<'a>(&mut self, place: &Place, context: &Context, known: impl Iterator<Item = &'a Apriori>, is_near: bool)
        -> Result<Option<Signal>, Failure> {
        let (is_deep, tries) = (context.depth == DEPTH_DEEP, tracker_tries(context.depth));
        let mut tracked = [0.0; BIT_PAD];
        let is_signal = tracker::quick_test(&self.power) >= TRACK_QUICK && {
            let tracker = made(&mut self.tracker);
            tracker.prepare(&self.power, &self.amplitude, None);
            tracker.first() >= TRACK_FIRST && tracker.track(Known::Nothing, &mut tracked) >= TRACK_ALL
        };
        if !is_signal && !is_near { return Err(Failure::Sync); }

        if is_signal {
            // Soft bits from 1 symbol are enough for strong signals. After those of the tracker the rest finds few more, so depth 2
            // leaves it out, and depth 3 only tries it if the tracker's promise much.
            if self.ldpc.decode(&self.soft[0], &NOTHING_KNOWN, Tries::Nothing) && let Some(signal) = self.accept(place, context, None)? { return Ok(Some(signal)); }
            if self.decode_tracked(&mut tracked, tries, self.failed) && let Some(signal) = self.accept(place, context, None)? { return Ok(Some(signal)); }
            for set in if is_deep && self.hope >= TRACK_LEAST_OTHERS { 1..LLR_SETS } else { 0..0 } {
                if self.ldpc.decode(&self.soft[set], &NOTHING_KNOWN, tries) && let Some(signal) = self.accept(place, context, None)? { return Ok(Some(signal)); }
            }
        }
        for apriori in known {
            // known bits mean known tones, which help the tracker like the sync symbols do
            let mut prior = [0.0; BIT_PAD];
            for i in (0..MSG_BITS).filter(|i| apriori.known[*i] != 0) { prior[i] = if apriori.is_set(i) { TRACK_KNOWN } else { -TRACK_KNOWN }; }
            let tracker = made(&mut self.tracker);
            tracker.prepare(&self.power, &self.amplitude, None);
            tracker.track(Known::Bits(&prior), &mut tracked);
            if self.ldpc.decode(&with_known(&tracked, apriori), &apriori.known, tries)
                && let Some(signal) = self.accept(place, context, Some(apriori))? { return Ok(Some(signal)); }
        }
        // the tracker has told that there is a signal
        if !is_signal { return Ok(None); }
        let (even, uneven) = ([1.0; TONES], tracker::uneven_noise(&self.power));
        let first = (self.power, self.amplitude);
        let found = self.try_with_interference(place, context, &[(even, true), (uneven, false)]).or_else(|| self.second_try(place, context));
        if found.is_none() && self.kept.is_none() {
            (self.power, self.amplitude) = first;             // as it was before the second tries
            if let Some(signal) = self.try_with_interference(place, context, &[(uneven, true)]) { self.kept = Some(signal); }
        }
        Ok(found)
    }

    /// A signal is there, but it did not decode. Try again as if other stations were in the way: with this much noise in
    /// each tone, and maybe with single tones that are hit by them.
    fn try_with_interference(&mut self, place: &Place, context: &Context, ways: &[([f32; TONES], bool)]) -> Option<Signal> {
        let same = Place { is_second: true, ..*place };
        for (uneven, hit) in ways {
            let (tracker, mut tracked) = (made(&mut self.tracker), [0.0; BIT_PAD]);
            tracker.prepare_for(&self.power, &self.amplitude, None, uneven, *hit);
            if tracker.track(Known::Nothing, &mut tracked) >= TRACK_ALL && self.decode_tracked(&mut tracked, tracker_tries(context.depth), self.failed)
                && let Some(signal) = self.accept_or_keep(&same, context) { return Some(signal); }
        }
        None
    }

    /// A signal is there, but it did not decode. The best time and frequency for the sync symbols is not always the best for the
    /// others: another signal, noise or fading may have moved it. So try again a little beside it.
    fn second_try(&mut self, place: &Place, context: &Context) -> Option<Signal> {
        let steps: &[(i32, i32)] = if context.extra_deep { &TRACK_TRY_STEPS } else { &SECOND_TRY_STEPS };
        let count = if context.depth == DEPTH_DEEP { steps.len() } else if context.extra_deep { TRACK_TRIES } else { SECOND_TRIES };
        let mut shift = 0;                                    // of the band that is in re and im
        for (i, &(time, frequency)) in steps[..count].iter().enumerate() {
            let (freq, start) = (place.freq + frequency as f32*SECOND_TRY_HZ, place.start + time);
            if frequency != shift { self.downsample(context.band, freq); }
            shift = frequency;
            let good = self.sync_symbols(start);
            if good <= SYNC_REJECT { continue; }
            self.data_symbols(start);
            let beside = Place { freq, start, good, is_second: true, ..*place };
            if context.extra_deep {
                let (tracker, mut tracked) = (made(&mut self.tracker), [0.0; BIT_PAD]);
                tracker.prepare(&self.power, &self.amplitude, None);
                if tracker.track(Known::Nothing, &mut tracked) >= TRACK_ALL && self.decode_tracked(&mut tracked, tracker_tries(context.depth), if i < TRACK_TRIES { self.failed } else { 0 })
                    && let Some(signal) = self.accept_or_keep(&beside, context) { return Some(signal); }
            } else {
                self.soft_bits();
                // a small change of frequency only matters over 2 or 3 symbols
                for set in if shift == 0 { 0..LLR_SETS } else { 1..3 } {
                    if self.ldpc.decode(&self.soft[set], &NOTHING_KNOWN, Tries::Received)
                        && let Some(signal) = self.accept_or_keep(&beside, context) { return Some(signal); }
                }
            }
        }
        None
    }

    /// The same for the second tries, where one that is too weak to be believed does not end the search.
    fn accept_or_keep(&mut self, place: &Place, context: &Context) -> Option<Signal> {
        let signal = self.accept(place, context, None).ok()??;
        if signal.extra.is_none() { return Some(signal); }
        self.kept.get_or_insert(signal);
        None
    }

    /// The error correction has found a codeword: is it a message? What only depth 3 or a second try finds is checked more
    /// strictly. So are a free text, because any random bits are one, and rare kinds of message. Fails if the message is too weak to be believed; other
    /// soft bits will not help then. apriori: what was known
    fn accept(&mut self, place: &Place, context: &Context, apriori: Option<&Apriori>) -> Result<Option<Signal>, Failure> {
        let message = message_of(&self.ldpc.word);
        if message::unpack(message, context.calls, "", "").is_none() { return Ok(None); }
        let (tones, errors) = (ldpc_code::tones(message), self.ldpc.errors);
        let (is_rare, is_free_text) = (message::is_rare(message), message::is_free_text(message));
        let is_strict = is_rare || is_free_text || context.extra_deep || place.is_second || context.depth == DEPTH_DEEP;
        let (most_errors, slack, share) = if is_rare { (TRACK_CHECK_ERRORS_RARE, -TRACK_CHECK_LEAST_RARE, 0.0) }
            else if is_free_text { (TRACK_CHECK_ERRORS_RARE, -TRACK_CHECK_LEAST_TEXT, 0.0) }
            else { (TRACK_CHECK_ERRORS, TRACK_CHECK_SLACK, TRACK_CHECK_SHARE) };
        let known = apriori.map_or(&NOTHING_KNOWN, |apriori| &apriori.known);
        if is_strict && errors > most_errors && !self.is_believable(&tones, known, slack, share) { return Ok(None); }
        let snr = self.snr(&tones, place.noise.printed);
        let is_weak = place.good <= SYNC_WEAK && snr < SNR_MIN;
        if is_weak && self.snr(&tones, place.noise.least) < SNR_MIN { return Err(Failure::TryAgain); }
        let extra = is_weak.then_some(Failure::TryAgain);
        let time = (place.start - 1) as f32*(1.0/DOWN_RATE as f32);
        let kind = apriori.map_or(0, |apriori| apriori.kind);
        Ok(Some(Signal { message, tones, freq: place.freq, time, snr: snr.max(SNR_MIN), sync: place.sync, errors, distance: self.ldpc.distance, apriori: kind, extra }))
    }

    /// Error correction of the soft bits of the tracker. If it fails, what it has learnt about the bits helps the tracker to tell
    /// the tones apart, and it tries again, unless the soft bits are hopeless. failed: see LdpcDecoder::decode_if
    fn decode_tracked(&mut self, soft: &mut SoftBits, tries: Tries, failed: usize) -> bool {
        let (tracker, ldpc) = (made(&mut self.tracker), &mut self.ldpc);
        ldpc.learnt = [0.0; BIT_PAD];                         // belief propagation can end before it is written
        let is_found = ldpc.decode_if(soft, &NOTHING_KNOWN, tries, TRACK_LEAST_FIRST, failed);
        self.hope = ldpc.hope;
        if is_found { return true; }
        if ldpc.promise < TRACK_LEAST_ROUNDS { return false; }
        (1..=TRACK_ROUNDS).any(|round| {
            let prior = std::array::from_fn(|i| (TRACK_FEEDBACK*(ldpc.learnt[i] - soft[i])).clamp(-TRACK_FEEDBACK_MAX, TRACK_FEEDBACK_MAX));
            tracker.track(Known::Bits(&prior), soft);
            ldpc.decode_if(soft, &NOTHING_KNOWN, if round == TRACK_ROUNDS { tries } else { Tries::Nothing }, TRACK_LEAST_LAST, failed)
        })
    }

    /// Is this message a much better explanation of the recording than a random one? The error correction finds some codeword near
    /// any soft bits if it searches long enough. Among 2^77 messages one is by chance better than the average by a factor of 2^77,
    /// so a real one has to be better than that; by less if some bits were known. slack: a real one between strong neighbours can
    /// miss that by a little, and by a share of the evidence for a signal.
    fn is_believable(&mut self, tones: &tracker::Tones, known: &KnownBits, slack: f32, share: f32) -> bool {
        let unknown = known[..MSG_BITS].iter().filter(|known| **known == 0).count();
        let tracker = made(&mut self.tracker);
        tracker.prepare(&self.power, &self.amplitude, Some(tones));
        let (message, any) = (tracker.evidence(Known::Tones(tones)), tracker.evidence(Known::Nothing));
        tracker.prepare(&self.power, &self.amplitude, None);  // as it was
        message - any - LN_2 as f32*unknown as f32 >= -slack - share*any
    }

    /// Cuts the band freq - 1.5 ... freq + 8.5 tones out of the spectrum of the recording, moves freq to zero and transforms
    /// back: 2812 samples, 200 per second.
    pub fn downsample(&mut self, band: &Band, freq: f32) {
        let bin = |freq: f32| (freq/(SAMPLE_RATE as f32/BAND_FFT as f32) + 0.5).floor() as usize;
        let (zero, last, first) = (bin(freq), bin(freq + BAND_ABOVE*BAUD), bin(freq - BAND_BELOW*BAUD));
        let (count, below) = (last - first + 1, zero - first); // the first ones are negative frequencies
        let place = |q: usize| if q < below { DOWN_FFT - below + q } else { q - below };
        self.z[count - below..DOWN_FFT - below].fill(ZERO);
        let part = band.re()[first..=last].iter().zip(&band.im()[first..=last]).map(|(re, im)| Complex32::new(*re, *im));
        for (q, value) in part.enumerate() { self.z[place(q)] = value; }
        for (q, taper) in TABLES.taper.iter().rev().enumerate() {             // both edges are tapered over 6.25 Hz
            self.z[place(q)] *= *taper;
            self.z[place(count - 1 - q)] *= *taper;
        }
        self.fft.run(&mut self.z);
        let scale = all(1.0/(BAND_FFT as f32*DOWN_FFT as f32).sqrt());
        for i in (0..DOWN_SAMPLES).step_by(LANES) {
            let (re, im) = split(&self.z, i);
            store(re*scale, &mut self.re, i);
            store(im*scale, &mut self.im, i);
        }
    }

    /// After downsample: mean power of a tone in the band.
    pub fn noise_of_tone(&self) -> f32 {
        let samples = self.re[..DOWN_SAMPLES].iter().zip(&self.im[..DOWN_SAMPLES]);
        let power = samples.fold(0.0, |sum, (re, im)| sum + (re*re + im*im) as f64);
        (power/DOWN_SAMPLES as f64*DOWN_SYMBOL as f64*DOWN_RATE as f64/((BAND_BELOW + BAND_ABOVE)*BAUD) as f64) as f32
    }

    /// After downsample: the amplitudes of all tones of a signal that begins at start. The noise of a tone is the mean of half the power
    /// of the others and half of noise. All is 0 outside the recording.
    pub fn tone_amplitudes(&self, start: i32, noise: f32, to: &mut ToneAmplitudes) {
        for k in 0..SYMBOLS {
            let Some(at) = Self::place(start, k) else {
                (to.re[k], to.im[k], to.noise[k]) = ([0.0; TONES], [0.0; TONES], [0.0; TONES]);
                continue;
            };
            let (r, i) = symbol_tones(&self.re[at..at + DOWN_SYMBOL], &self.im[at..at + DOWN_SYMBOL]);
            let power: [f32; TONES] = std::array::from_fn(|t| r[t]*r[t] + i[t]*i[t]);
            let all: f32 = power.iter().sum();
            let level = power.map(|power| (all - power)*(0.5/(TONES - 1) as f32) + 0.5*noise);
            let scale = level.map(|level| if level > 0.0 { 1.0/level.sqrt() } else { 0.0 });
            to.re[k] = std::array::from_fn(|t| r[t]*scale[t]);
            to.im[k] = std::array::from_fn(|t| i[t]*scale[t]);
            to.noise[k] = level;
        }
    }

    /// Where a symbol is, if all of it is in the recording.
    fn place(start: i32, symbol: usize) -> Option<usize> {
        let at = start + (symbol*DOWN_SYMBOL) as i32;
        (0..=(DOWN_SAMPLES - DOWN_SYMBOL) as i32).contains(&at).then_some(at as usize)
    }

    /// Power in the 21 sync tones, if the signal starts at this sample.
    fn sync_power(&self, start: i32, offset: usize) -> f32 {
        let mut total = 0.0;
        let tones = TABLES.costas_r[offset].chunks_exact(DOWN_SYMBOL).zip(TABLES.costas_i[offset].chunks_exact(DOWN_SYMBOL));
        for (i, (cr, ci)) in tones.enumerate() {
            for a in 0..COSTAS_ARRAYS {
                let Some(at) = Self::place(start, i + a*COSTAS_STEP) else { continue };
                let (re, im) = (&self.re[at..at + DOWN_SYMBOL], &self.im[at..at + DOWN_SYMBOL]);
                let (mut zr, mut zi) = (all(0.0), all(0.0));
                for k in (0..DOWN_SYMBOL).step_by(LANES) {
                    let (ar, ai, br, bi) = (load(re, k), load(im, k), load(cr, k), load(ci, k));
                    zr += ar*br + ai*bi;
                    zi += ai*br - ar*bi;
                }
                let (r, q) = (sum(zr), sum(zi));
                total += r*r + q*q;
            }
        }
        total
    }

    // ---- demodulation ----------------------------------------------------------------------

    fn demodulate(&mut self, start: i32, symbol: usize) {
        let (r, i) = match Self::place(start, symbol) {
            Some(at) => symbol_tones(&self.re[at..at + DOWN_SYMBOL], &self.im[at..at + DOWN_SYMBOL]),
            None => ([0.0; TONES], [0.0; TONES]),
        };
        self.power[symbol] = std::array::from_fn(|t| r[t]*r[t] + i[t]*i[t]);
        self.amplitude[symbol] = (f32x8::from_array(GRAY_MAP.map(|t| r[t])), f32x8::from_array(GRAY_MAP.map(|t| i[t])));
    }

    /// Demodulates the sync symbols. Returns how many have their strongest tone in the right place.
    fn sync_symbols(&mut self, start: i32) -> usize {
        let mut good = 0;
        for a in 0..COSTAS_ARRAYS {
            for (n, tone) in COSTAS.iter().enumerate() {
                let k = n + a*COSTAS_STEP;
                self.demodulate(start, k);
                let power = &self.power[k];
                let best = (1..TONES).fold(0, |best, t| if power[t] > power[best] { t } else { best });
                good += (best == *tone) as usize;
            }
        }
        good
    }

    fn data_symbols(&mut self, start: i32) {
        for h in 0..2 {
            for k in 0..DATA_SYMBOLS/2 { self.demodulate(start, COSTAS_LEN + h*COSTAS_STEP + k); }
        }
    }

    /// Soft bits from the data symbols: for groups of 1, 2 and 3 symbols, the largest power of the sum of tone amplitudes
    /// over all tone patterns with a bit set, compared with the same for the bit clear. The largest powers are kept per tone
    /// of each symbol, which serves all its bits. A group that runs past the data borrows the next (sync) symbol, as in
    /// WSJT-X.
    fn soft_bits(&mut self) {
        const HALF: usize = DATA_SYMBOLS/2;
        for h in 0..2 {
            let (first, bit) = (COSTAS_LEN + h*COSTAS_STEP, h*HALF*SYMBOL_BITS);
            let [one, two, three, ratios] = &mut self.soft;
            let amplitude = &self.amplitude[first..];
            for k in 0..HALF {
                let (r, i) = amplitude[k];
                let (set, clear) = strongest(&(r*r + i*i).to_array());
                for b in 0..SYMBOL_BITS {
                    let (metric, most) = (set[b] - clear[b], larger(set[b], clear[b]));
                    one[bit + SYMBOL_BITS*k + b] = metric;
                    ratios[bit + SYMBOL_BITS*k + b] = if most > 0.0 { metric/most } else { 0.0 };
                }
            }
            for k in (0..HALF).step_by(2) {
                let ((r1, i1), (r2, i2)) = (amplitude[k], amplitude[k + 1]);
                let (r1, i1) = (r1.to_array(), i1.to_array());
                let (mut of_first, mut of_second) = ([0.0; TONES], all(-1.0));
                for i in 0..TONES {
                    let (a, b) = (all(r1[i]) + r2, all(i1[i]) + i2);
                    let p = a*a + b*b;
                    of_second = p.fast_max(of_second);
                    of_first[i] = largest(p);
                }
                group_metrics(&[of_first, of_second.to_array()], two, bit + SYMBOL_BITS*k);
            }
            for k in (0..HALF).step_by(3) {
                let ((r1, i1), (r2, i2), (r3, i3)) = (amplitude[k], amplitude[k + 1], amplitude[k + 2]);
                let (r1, i1, r2, i2) = (r1.to_array(), i1.to_array(), r2.to_array(), i2.to_array());
                let (mut of_first, mut of_second, mut of_third) = ([0.0; TONES], [all(-1.0); TONES], all(-1.0));
                for i in 0..TONES {
                    let mut row = all(-1.0);
                    for j in 0..TONES {
                        let (a, b) = (all(r1[i] + r2[j]) + r3, all(i1[i] + i2[j]) + i3);
                        let p = a*a + b*b;
                        row = p.fast_max(row);
                        of_second[j] = p.fast_max(of_second[j]);
                    }
                    of_first[i] = largest(row);
                    of_third = row.fast_max(of_third);
                }
                group_metrics(&[of_first, of_second.map(largest), of_third.to_array()], three, bit + SYMBOL_BITS*k);
            }
        }
        for soft in &mut self.soft { normalize(soft); }
    }

    /// Signal-to-noise ratio in dB.
    fn snr(&self, tones: &[u8; SYMBOLS], noise: f32) -> f32 {
        let signal = self.power.iter().zip(tones).fold(0.0, |sum, (power, tone)| sum + power[*tone as usize]);
        snr_of(signal, noise)
    }
}

/// Signal-to-noise ratio in dB, from the power in the tones of a signal.
pub fn snr_of(signal: f32, noise: f32) -> f32 {
    let ratio = signal/noise/SNR_NOISE_SCALE - 1.0;
    DB_PER_BEL*(if ratio > SNR_RATIO_MIN { ratio } else { SNR_RATIO_FLOOR }).log10() - SNR_BANDWIDTH_DB
}

const NOTHING_KNOWN: KnownBits = [0; LDPC_N];

/// Where a candidate is demodulated.
struct Place {
    freq: f32,
    /// First sample.
    start: i32,
    /// Number of good sync symbols.
    good: usize,
    /// Strength of the candidate in the search, and power of the noise there.
    sync: f32,
    noise: Noise,
    /// Is this a second try?
    is_second: bool,
}

/// The tracker, made when it is first needed.
fn made(tracker: &mut Option<Box<Tracker>>) -> &mut Tracker {
    tracker.get_or_insert_with(|| Box::new(Tracker::new()))
}

/// How hard the error correction tries with the tracker.
fn tracker_tries(depth: i32) -> Tries {
    Tries::Sums(if depth == DEPTH_DEEP { OSD_MAX_TRIES } else { TRACK_OSD_TRIES })
}

/// Bins 0 ... 7 of a DFT of 32 points: with n = a + 4b an FFT of 8 points over b, for the 4 values of a side by side, then a
/// sum over a with twiddle factors.
fn symbol_tones(re: &[f32], im: &[f32]) -> ([f32; TONES], [f32; TONES]) {
    let at = |v: &[f32], b: usize| f32x4::from_array([v[4*b], v[4*b + 1], v[4*b + 2], v[4*b + 3]]);
    let pair = |b: usize| {
        let (r0, i0, r1, i1) = (at(re, b), at(im, b), at(re, b + 4), at(im, b + 4));
        (r0 + r1, i0 + i1, r0 - r1, i0 - i1)
    };
    let half = f32x4::splat(HALF_SQRT2);
    let ((s0r, s0i, d0r, d0i), (s1r, s1i, d1r, d1i), (s2r, s2i, d2r, d2i), (s3r, s3i, d3r, d3i)) = (pair(0), pair(1), pair(2), pair(3));
    let (ar, ai, br, bi, cr, ci, dr, di) = (s0r + s2r, s0i + s2i, s1r + s3r, s1i + s3i, s0r - s2r, s0i - s2i, s1r - s3r, s1i - s3i);
    let (mr, mi, pr, pi) = ((d1r - d3r)*half, (d1i - d3i)*half, (d1r + d3r)*half, (d1i + d3i)*half);
    let (er, ei, fr, fi, gr, gi, hr, hi) = (d0r + d2i, d0i - d2r, mr + pi, mi - pr, d0r - d2i, d0i + d2r, pi - mr, -pr - mi);
    let y = [(ar + br, ai + bi), (er + fr, ei + fi), (cr + di, ci - dr), (gr + hr, gi + hi),
        (ar - br, ai - bi), (er - fr, ei - fi), (cr - di, ci + dr), (gr - hr, gi - hi)];
    let turned: [(f32x4, f32x4); TONES] = std::array::from_fn(|k| {
        let ((r, i), (c, s)) = (y[k], TABLES.tone_twiddle[k]);
        (r*c - i*s, r*s + i*c)
    });
    let add = |v: f32x4| {
        let [a, b, c, d] = v.to_array();
        (a + c) + (b + d)
    };
    (turned.map(|y| add(y.0)), turned.map(|y| add(y.1)))
}

/// For each of the three bits of a tone number, the strongest amplitude with the bit set and with it clear, from the largest
/// power m for each value of the number.
#[inline(always)]
fn strongest(m: &[f32; TONES]) -> ([f32; SYMBOL_BITS], [f32; SYMBOL_BITS]) {
    let of = |a: usize, b: usize| larger(m[a], m[b]);
    let (a01, a23, a45, a67) = (of(0, 1), of(2, 3), of(4, 5), of(6, 7));
    let (a02, a13, a46, a57) = (of(0, 2), of(1, 3), of(4, 6), of(5, 7));
    ([larger(a45, a67).sqrt(), larger(a23, a67).sqrt(), larger(a13, a57).sqrt()],
        [larger(a01, a23).sqrt(), larger(a01, a45).sqrt(), larger(a02, a46).sqrt()])
}

/// The bits of a group of symbols, as far as there are data bits. bit: number of the first one
fn group_metrics(m: &[[f32; TONES]], soft: &mut SoftBits, bit: usize) {
    for (n, m) in m.iter().enumerate() {
        let (set, clear) = strongest(m);
        for b in 0..SYMBOL_BITS {
            let at = bit + SYMBOL_BITS*n + b;
            if at < LDPC_N { soft[at] = set[b] - clear[b]; }
        }
    }
}

/// Scales the soft bits to the same spread.
fn normalize(soft: &mut SoftBits) {
    let (mut total, mut squares) = (all(0.0), all(0.0));
    for i in (0..BIT_PAD).step_by(LANES) {
        let v = load(soft, i);
        total += v;
        squares += v*v;
    }
    let (mean, square) = (sum(total)/LDPC_N as f32, sum(squares)/LDPC_N as f32);
    let variance = square - mean*mean;
    let spread = (if variance > 0.0 { variance } else { square }).sqrt();
    for v in &mut soft[..LDPC_N] { *v = LLR_SCALE*(*v/spread); }
}

/// The soft bits with the known ones made certain.
fn with_known(soft: &SoftBits, apriori: &Apriori) -> SoftBits {
    let most = soft[..LDPC_N].iter().fold(0.0, |most, v| larger(v.abs(), most))*AP_LLR_GAIN;
    let mut result = *soft;
    for i in (0..MSG_BITS).filter(|i| apriori.known[*i] != 0) {
        result[i] = if apriori.is_set(i) { most } else { -most };
    }
    result
}
