// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The decoder: what is done with a recording, and in which order.

use std::collections::HashSet;

use crate::band::{Band, Failure};
use crate::callsigns::Callsigns;
use crate::constants::*;
use crate::demodulator::{Apriori, Context, Demodulator, Signal};
use crate::message;
use crate::search::Search;
use crate::simd::round;
use crate::subtractor::Subtractor;
use crate::workers::{PerWorker, Workers};

/// How hard to search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Depth {
    /// One stage, basic error correction.
    Fast = DEPTH_FAST as isize,
    /// Three stages, stronger error correction.
    #[default]
    Normal = DEPTH_NORMAL as isize,
    /// Also weaker candidates, and harder error correction.
    Deep = DEPTH_DEEP as isize,
}

/// How far a contact has got, for a-priori decoding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum QsoState {
    /// Calling CQ, or listening.
    #[default]
    Calling,
    /// Replying to a call.
    Replying,
    /// Sending a report.
    Report,
    /// Sending R and a report.
    RogerReport,
    /// Sending RRR or RR73.
    Rogers,
    /// Sending 73.
    Signoff,
}

/// Settings of [`Decoder::decode`].
///
/// ```
/// use express8rust::{DecodeOptions, Depth};
/// let options = DecodeOptions { depth: Depth::Deep, extra_deep: true, ..Default::default() };
/// ```
#[derive(Clone, Debug)]
pub struct DecodeOptions {
    /// How hard to search.
    pub depth: Depth,
    /// Lower end of the band to search in Hz, for the lowest tone of a signal. Not below 100.
    pub low_frequency: i32,
    /// Upper end of the band to search in Hz. Not above 4910.
    pub high_frequency: i32,
    /// Signals within 10 Hz of this frequency are tried first.
    pub qso_frequency: i32,
    /// Decode weaker signals. This takes longer. Not at depth Fast.
    pub extra_deep: bool,
    /// Repeat the last stages with a corrected time refinement, which only adds messages. Not at depth Fast. Part of extra_deep
    /// at depth Deep.
    pub refine_fix: bool,
    /// Use what is known about the contact to decode weaker signals.
    pub apriori: bool,
    /// Your callsign: for apriori, and to recognise it when it is sent as a hash.
    pub my_call: String,
    /// Callsign of the other station.
    pub his_call: String,
    /// How far the contact has got, for apriori.
    pub qso_state: QsoState,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self {
            depth: Depth::default(),
            low_frequency: BAND_LOW,
            high_frequency: BAND_HIGH,
            qso_frequency: QSO_FREQ,
            extra_deep: false,
            refine_fix: false,
            apriori: false,
            my_call: String::new(),
            his_call: String::new(),
            qso_state: QsoState::default(),
        }
    }
}

/// A decoded message.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    /// Decoded text.
    pub text: String,
    /// Signal-to-noise ratio in dB in 2500 Hz bandwidth, not below -24.
    pub snr: i32,
    /// Start time in seconds relative to the nominal start, which is 0.5 s into the slot.
    pub time_offset: f32,
    /// Frequency of the lowest tone in Hz.
    pub frequency: f32,
    /// Strength of the synchronisation tones relative to the noise.
    pub sync: f32,
    /// Near 1 is a clean decode, near 0 or negative is marginal and more likely false.
    pub quality: f32,
    /// Type of a-priori information used, 0 if none.
    pub apriori_type: i32,
}

/// How well each frequency matched the sync tones in the first search, for the curve in the spectrogram.
#[derive(Clone, Debug)]
pub struct SyncCurve {
    /// Strength relative to the noise, for each bin of 3.125 Hz.
    pub matches: Vec<f32>,
    /// Number of the first bin.
    pub first_bin: usize,
    /// Strength from which on the decoder tries to decode.
    pub threshold: f32,
}

/// Recordings can have 16-bit samples, or f32 ones from -1 to 1.
pub trait Sample: Copy {
    /// The value on the scale of 16-bit samples.
    fn to_level(self) -> f32;
}

impl Sample for i16 {
    fn to_level(self) -> f32 {
        self as f32
    }
}

impl Sample for f32 {
    fn to_level(self) -> f32 {
        self*SAMPLE_MAX
    }
}

/// Decodes FT8 recordings of 15 s. Keep a decoder from slot to slot: it remembers callsigns. For several recordings at once
/// use several decoders.
///
/// At depth Normal and Deep there are three stages, like in WSJT-X while the audio is coming in: decode; subtract those
/// signals from fresh audio; decode what is left. Each decoding stage makes up to 3 passes of search, decode every candidate,
/// subtract the signals found. With `refine_fix` the last two stages are repeated. The second round starts again from the
/// decodes of the first stage, subtracts them with the corrected time refinement, and reports only messages that the first
/// round did not. The first round is not affected by it, so nothing it decodes can be lost. With `extra_deep` the first round
/// has the corrected refinement and the second round, at depth Deep, the other one.
///
/// All candidates of a pass see the same audio, so they are decoded in parallel. Their results are then used in the order of
/// the candidates, so the messages do not depend on the number of threads.
pub struct Decoder {
    /// The callsigns heard so far. They stay from one recording to the next.
    pub callsigns: Callsigns,
    workers: Workers,
    demodulators: PerWorker<Demodulator>,
    band: Band,
    search: Search,
    subtractor: Subtractor,
    // The audio as received, as it is in this stage, and as it was after the middle stage.
    received: Vec<f32>,
    audio: Vec<f32>,
    middle: Vec<f32>,
    /// What was found so far, and as it is reported.
    signals: Vec<Signal>,
    messages: Vec<Message>,
    /// Which of them this round knows.
    mine: HashSet<usize>,
    sync: Option<SyncCurve>,
}

/// The settings that all stages share.
struct Settings {
    depth: i32,
    extra_deep: bool,
    range: (i32, i32),
    qso_freq: i32,
    my_call: String,
    his_call: String,
}

/// Keeps the band clear of the edges of the filter.
fn limit_band(low: i32, high: i32) -> (i32, i32) {
    let high = high.max(low);
    let width = high.saturating_sub(low).min(BAND_MIN_WIDTH);
    let (low, high) = if low < BAND_LOW_LIMIT { (BAND_LOW_LIMIT, high.max(BAND_LOW_LIMIT + width)) } else { (low, high) };
    if high > BAND_HIGH_LIMIT { (low.min(BAND_HIGH_LIMIT - width), BAND_HIGH_LIMIT) } else { (low, high) }
}

/// Has the end of a signal arrived by the middle stage?
fn is_early(signal: &Signal) -> bool {
    signal.time - NOMINAL_START < EARLY_MAX_DT
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    /// Makes a decoder that uses 4 threads, or as many as there are processors if that is less.
    pub fn new() -> Self {
        Self::with_threads(std::thread::available_parallelism().map_or(1, |n| n.get()).min(DEFAULT_THREADS))
    }

    /// Makes a decoder that uses this number of threads. With 1 (or 0) it does everything on the calling thread.
    pub fn with_threads(threads: usize) -> Self {
        let workers = Workers::new(threads);
        Self {
            callsigns: Callsigns::new(),
            demodulators: PerWorker::new(&workers, Demodulator::new),
            band: Band::new(),
            search: Search::new(&workers),
            subtractor: Subtractor::new(),
            received: vec![0.0; AUDIO_LENGTH],
            audio: vec![0.0; AUDIO_LENGTH],
            middle: vec![0.0; AUDIO_LENGTH],
            signals: Vec::new(),
            messages: Vec::new(),
            mine: HashSet::new(),
            sync: None,
            workers,
        }
    }

    /// The match with the sync tones in the last recording.
    pub fn sync(&self) -> Option<&SyncCurve> {
        self.sync.as_ref()
    }

    /// Decodes one slot of 15 s, from the slot boundary on (seconds 0, 15, 30 or 45): 12000 samples per second. A shorter
    /// recording is filled up with silence, and a longer one is cut. If low_frequency is above high_frequency, only the
    /// former is searched. Returns at most 200 messages, in the order they were decoded.
    pub fn decode<S: Sample>(&mut self, samples: &[S], options: &DecodeOptions) -> Vec<Message> {
        // before and after the slot there is always silence
        let (slot, silence) = self.received[LEAD_IN..LEAD_IN + SLOT_SAMPLES].split_at_mut(samples.len().min(SLOT_SAMPLES));
        for (level, sample) in slot.iter_mut().zip(samples) { *level = sample.to_level(); }
        silence.fill(0.0);
        let call = |text: &str| text.trim().to_uppercase();
        let settings = Settings {
            depth: options.depth as i32,
            extra_deep: options.extra_deep && options.depth != Depth::Fast,
            range: limit_band(options.low_frequency, options.high_frequency),
            qso_freq: options.qso_frequency,
            my_call: call(&options.my_call),
            his_call: call(&options.his_call),
        };
        for call in [&settings.my_call, &settings.his_call] { self.callsigns.add(call); }
        let apriori = if options.apriori { message::known(&settings.my_call, &settings.his_call, options.qso_state as usize) } else { Vec::new() };
        self.signals.clear();
        self.messages.clear();
        self.band.reset();
        self.sync = None;
        self.audio.copy_from_slice(&self.received);
        if options.depth == Depth::Fast {
            self.passes(&settings, PASSES_FAST, SYNCMIN_NORMAL, &apriori, 0, false);
        } else {
            let (extra_deep, deep) = (settings.extra_deep, options.depth == Depth::Deep);
            self.passes(&settings, PASSES_FULL, if extra_deep { SYNCMIN_TRACK } else { SYNCMIN_EARLY }, &[], 0, false);
            let early = self.signals.len();
            self.last_stages(&settings, early, &apriori, false);
            // The second round would do nothing new if no signal of the first stage is refined.
            let refined = extra_deep || deep || self.signals[..early].iter().any(|signal| !is_early(signal));
            if (options.refine_fix || extra_deep && deep) && refined { self.last_stages(&settings, early, &apriori, true); }
        }
        std::mem::take(&mut self.messages)
    }

    /// The middle and the full stage. early: how many signals the first stage found.
    fn last_stages(&mut self, settings: &Settings, early: usize, apriori: &[Apriori], second_round: bool) {
        let (extra_deep, deep) = (settings.extra_deep, settings.depth == DEPTH_DEEP);
        let (refine, fix) = (extra_deep || deep, extra_deep != second_round);
        if refine || !second_round {                          // else this stage refines nothing, so it is the same in both rounds
            self.middle.copy_from_slice(&self.received);
            for signal in self.signals[..early].iter().filter(|signal| is_early(signal)) {
                self.subtractor.remove(&self.workers, &mut self.middle, signal, refine, fix);
            }
        }
        // continue from there, with the end as received
        let (start, end) = self.audio.split_at_mut(LEAD_IN + MIDDLE_SAMPLES);
        start.copy_from_slice(&self.middle[..LEAD_IN + MIDDLE_SAMPLES]);
        end.copy_from_slice(&self.received[LEAD_IN + MIDDLE_SAMPLES..]);
        for signal in self.signals[..early].iter().filter(|signal| !is_early(signal)) {
            self.subtractor.remove(&self.workers, &mut self.audio, signal, true, fix);
        }
        let threshold = if extra_deep { SYNCMIN_TRACK } else if deep { SYNCMIN_DEEP } else { SYNCMIN_NORMAL };
        self.passes(settings, PASSES_FULL, threshold, apriori, early, second_round);
    }

    /// Decodes and subtracts the signals in the audio.
    ///
    /// * count: most passes to make
    /// * threshold: least strength of a candidate
    /// * known: how many of the signals were already known at the start of this round
    fn passes(&mut self, settings: &Settings, count: usize, threshold: f32, apriori: &[Apriori], known: usize, second_round: bool) {
        self.mine = (0..known).collect();
        let mut found_before = 0;
        for pass in 1..=count {
            if pass > 1 {
                if self.mine.len() == found_before { break; } // nothing new was subtracted
                found_before = self.mine.len();
            }
            let depth = if pass == 1 && settings.depth == DEPTH_DEEP { DEPTH_NORMAL } else { settings.depth };
            let audio = &self.audio[LEAD_IN..];
            let candidates = self.search.run(&self.workers, audio, &mut self.band, settings.range, threshold, settings.qso_freq);
            let Some(mut candidates) = candidates else { return };
            if self.sync.is_none() { self.sync = Some(self.search.curve(threshold)); }

            candidates.retain(|candidate| !self.band.would_fail(candidate, depth, !apriori.is_empty()));
            let context = Context {
                band: &self.band,
                depth,
                extra_deep: settings.extra_deep,
                calls: &self.callsigns,
                apriori,
                qso_freq: settings.qso_freq,
            };
            let (noise, demodulators) = (&self.search.noise, &self.demodulators);
            let results = self.workers.run(candidates.iter().collect(), |candidate, worker| {
                let level = noise[(candidate.freq/SPEC_DF + 0.5).floor() as usize - 1];
                demodulators.of(worker).decode(candidate, DB_PER_BEL.powf(BEL_PER_DB*(level - BASE_REF_DB)), &context)
            });
            for (candidate, result) in candidates.into_iter().zip(results) {
                match result {
                    Ok(signal) => {
                        self.subtractor.remove(&self.workers, &mut self.audio, &signal, false, false);
                        self.add(signal, settings, second_round);
                    }
                    Err(Failure::TryAgain) => {}
                    Err(failure) => self.band.record_failure(candidate, depth, failure),
                }
            }
        }
    }

    /// Keeps a decoded signal if its message is new.
    fn add(&mut self, signal: Signal, settings: &Settings, second_round: bool) {
        let read = message::unpack(signal.message, &self.callsigns, &settings.my_call, &settings.his_call);
        let (text, heard) = read.unwrap_or_default();
        for call in heard { self.callsigns.add(&call); }
        let mut known = self.messages.iter().position(|message| message.text == text);
        if known.is_none() && second_round {                  // a <...> may read differently, so compare the message bits too
            known = self.signals.iter().position(|other| other.message == signal.message);
        }
        if known.is_none() && self.messages.len() >= MAX_DECODES { return; }
        self.mine.insert(known.unwrap_or(self.messages.len()));
        if known.is_some() { return; }
        self.messages.push(Message {
            text,
            snr: round(signal.snr),
            time_offset: signal.time - NOMINAL_START,
            frequency: signal.freq,
            sync: signal.sync,
            quality: 1.0 - (signal.errors as f32 + signal.distance)/QUAL_SCALE,
            apriori_type: signal.apriori,
        });
        self.signals.push(signal);
    }
}
