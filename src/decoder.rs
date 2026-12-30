// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The decoder: what is done with a recording, and in which order.

use std::collections::HashSet;

use crate::band::{Band, Failure};
use crate::callsigns::Callsigns;
use crate::constants::*;
use crate::demodulator::{Apriori, Context, Demodulator, Noise, Signal, snr_of};
use crate::expected::ExpectedFinder;
use crate::ldpc_code::Message as MessageBits;
use crate::memory::Memory;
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
    /// All of that, then weaker candidates and harder error correction on what is left.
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
    /// At depth Normal, one more stage with a corrected time refinement, which only adds messages.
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
    /// Strength of the synchronisation tones relative to the noise. If expected: how far it is above chance, in standard deviations.
    pub sync: f32,
    /// Near 1 is a clean decode, near 0 or negative is marginal and more likely false. If expected: share of the symbols whose strongest
    /// tone is the right one.
    pub quality: f32,
    /// Type of a-priori information used, 0 if none.
    pub apriori_type: i32,
    /// Only the extra deep steps found it.
    pub extra_deep: bool,
    /// It was only found because the memory expected it, see [`Decoder::decode_next`].
    pub expected: bool,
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
/// Depth Normal has three stages, like WSJT-X while the audio is coming in: decode; subtract those signals from fresh audio;
/// decode what is left. Each decoding stage makes up to 3 passes of search, decode every candidate, subtract the signals found.
/// For everything beyond depth Normal one more stage follows: all signals found so far are taken out of fresh audio, with the
/// corrected time refinement, and depth Deep or the channel tracker (`extra_deep`) looks at what is left. With the tracker
/// it then runs once more, with a longer filter for the subtraction, which leaves more of the stations that are almost on top
/// of another one. Before the last stage of `extra_deep` the amplitudes of all stations that overlap are found together, and the tracker
/// looks once more. These stages only add messages, so nothing that the ones before have decoded can be lost.
///
/// Every signal that is subtracted changes a little what is found after it, and now and then a message gets lost by that. So the finds
/// of the methods that were added last (`Signal::extra`) wait for the last stage of `extra_deep`.
///
/// With a memory it looks at last for messages that are expected from the slots before, see [`decode_next`](Self::decode_next).
///
/// All candidates of a pass see the same audio, so they are decoded in parallel. Their results are then used in the order of
/// the candidates, so the messages do not depend on the number of threads.
pub struct Decoder {
    /// The callsigns heard so far. They stay from one recording to the next.
    pub callsigns: Callsigns,
    workers: Workers,
    demodulators: PerWorker<Demodulator>,
    finders: PerWorker<ExpectedFinder>,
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
    /// The refined start of each signal, once it is known, see Subtractor::remove.
    starts: Vec<Option<i32>>,
    /// For how many of them it has been looked for.
    refined: usize,
    /// Finds that wait for the last stage, and their text.
    extras: Vec<(Signal, String)>,
    /// Which signals this stage knows.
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

/// What a stage does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// One of depth 1 or 2.
    Normal,
    /// One more with the methods of depth 3, or with the corrected time refinement.
    Beyond,
    /// One more with the channel tracker, and after that with the longer filter for the subtraction, too.
    Tracker,
    TrackerLong,
    /// The tracker once more, after a cleaner subtraction of the stations that overlap.
    Last,
}

impl Stage {
    fn tracks(self) -> bool {
        matches!(self, Self::Tracker | Self::TrackerLong | Self::Last)
    }
}

/// Power of the noise at a frequency, from the levels of the search.
fn power_of(noise: &[f32], freq: f32) -> f32 {
    DB_PER_BEL.powf(BEL_PER_DB*(noise[(freq/SPEC_DF + 0.5).floor() as usize - 1] - BASE_REF_DB))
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
            finders: PerWorker::new(&workers, ExpectedFinder::new),
            band: Band::new(),
            search: Search::new(&workers),
            subtractor: Subtractor::new(),
            received: vec![0.0; AUDIO_LENGTH],
            audio: vec![0.0; AUDIO_LENGTH],
            middle: vec![0.0; AUDIO_LENGTH],
            signals: Vec::new(),
            messages: Vec::new(),
            starts: Vec::new(),
            refined: 0,
            extras: Vec::new(),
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
        self.run(samples, options, None)
    }

    /// The same for one of several slots that follow each other: it also looks for messages that are expected from what was heard in the
    /// slots before, best with extra_deep. The memory is the same for all of them. slot is the number of this one, for example its UTC time
    /// in seconds divided by 15; the next one has the next number.
    pub fn decode_next<S: Sample>(&mut self, samples: &[S], options: &DecodeOptions, memory: &mut Memory, slot: i64) -> Vec<Message> {
        self.run(samples, options, Some((memory, slot)))
    }

    fn run<S: Sample>(&mut self, samples: &[S], options: &DecodeOptions, memory: Option<(&mut Memory, i64)>) -> Vec<Message> {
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
        self.starts.clear();
        self.refined = 0;
        self.extras.clear();
        self.band.reuse = REUSE_CHANGE;
        self.band.reset();
        self.sync = None;
        self.audio.copy_from_slice(&self.received);
        if options.depth == Depth::Fast {
            self.passes(&settings, PASSES_FAST, SYNCMIN_NORMAL, &apriori, 0, Stage::Normal);
        } else {
            self.passes(&settings, PASSES_FULL, SYNCMIN_EARLY, &[], 0, Stage::Normal);
            self.full_stage(&settings, &apriori);
            if settings.extra_deep {
                self.one_more_stage(&settings, &apriori, Stage::Tracker);
                self.one_more_stage(&settings, &apriori, Stage::TrackerLong);
            }
            // the tracker misses a few messages that the methods of depth 3 find
            if options.depth == Depth::Deep || options.refine_fix && !settings.extra_deep { self.one_more_stage(&settings, &apriori, Stage::Beyond); }
            if settings.extra_deep { self.last_stage(&settings, &apriori); }
        }
        self.merge_doubles();
        if let Some((memory, slot)) = memory { self.expected(&settings, memory, slot); }
        std::mem::take(&mut self.messages)
    }

    /// Adds the messages that are expected from the slots before and are in what is left of the recording.
    fn expected(&mut self, settings: &Settings, memory: &mut Memory, slot: i64) {
        let mut places = memory.places(slot, &self.signals);
        if !places.is_empty() {                               // for the spectrum and the noise
            let audio = &self.audio[LEAD_IN..];
            let candidates = self.search.run(&self.workers, audio, &mut self.band, settings.range, SYNCMIN_NORMAL, settings.qso_freq);
            if candidates.is_none() { places.clear(); }
        }
        let (band, demodulators, finders, known) = (&self.band, &self.demodulators, &self.finders, &*memory);
        let finds = self.workers.run(places.iter().collect(), |place, worker| {
            finders.of(worker).find(&mut demodulators.of(worker), band, place, &known.expect(slot, place.last.text))
        });
        for find in memory.keep(slot, &self.signals, &places, finds) {
            let (text, heard) = message::unpack(find.place.text.message, &self.callsigns, &settings.my_call, &settings.his_call).unwrap_or_default();
            for call in heard { self.callsigns.add(&call); }
            self.messages.push(Message {
                text,
                snr: round(snr_of(find.power, power_of(&self.search.noise, find.place.freq)).max(SNR_MIN)),
                time_offset: find.place.time - NOMINAL_START,
                frequency: find.place.freq,
                sync: find.clear,
                quality: find.share,
                apriori_type: 0,
                extra_deep: false,
                expected: true,
            });
        }
    }

    /// The middle and the full stage of depth 2, after the first one.
    fn full_stage(&mut self, settings: &Settings, apriori: &[Apriori]) {
        self.middle.copy_from_slice(&self.received);
        for signal in self.signals.iter().filter(|signal| is_early(signal)) {
            self.subtractor.remove(&self.workers, &mut self.middle, signal, false, false, None, false);
        }
        // continue from there, with the end as received
        let (start, end) = self.audio.split_at_mut(LEAD_IN + MIDDLE_SAMPLES);
        start.copy_from_slice(&self.middle[..LEAD_IN + MIDDLE_SAMPLES]);
        end.copy_from_slice(&self.received[LEAD_IN + MIDDLE_SAMPLES..]);
        for signal in self.signals.iter().filter(|signal| !is_early(signal)) {
            self.subtractor.remove(&self.workers, &mut self.audio, signal, true, false, None, false);
        }
        self.passes(settings, PASSES_FULL, SYNCMIN_NORMAL, apriori, self.signals.len(), Stage::Normal);
    }

    /// What goes beyond depth 2, on what is left of the recording.
    fn one_more_stage(&mut self, settings: &Settings, apriori: &[Apriori], stage: Stage) {
        self.band.reuse = REUSE_CHANGE_DEEP;
        self.remove_all(stage == Stage::TrackerLong);
        let threshold = if stage.tracks() { SYNCMIN_TRACK } else if settings.depth == DEPTH_DEEP { SYNCMIN_DEEP } else { SYNCMIN_NORMAL };
        self.passes(settings, PASSES_FULL, threshold, apriori, 0, stage);
    }

    /// Takes all signals out of fresh audio, and finds the starts that are not known yet.
    fn remove_all(&mut self, is_long: bool) {
        self.audio.copy_from_slice(&self.received);
        for (signal, start) in self.signals.iter().zip(&mut self.starts) {
            *start = self.subtractor.remove(&self.workers, &mut self.audio, signal, true, true, *start, is_long);
        }
        self.refined = self.signals.len();
    }

    /// The last stage of extra_deep.
    fn last_stage(&mut self, settings: &Settings, apriori: &[Apriori]) {
        for (signal, text) in std::mem::take(&mut self.extras) {  // now they take part, too
            let is_known = self.messages.iter().zip(&self.signals).any(|(message, other)| message.text == text || other.message == signal.message);
            if !is_known && self.messages.len() < MAX_DECODES { self.keep(signal, text, true); }
        }
        if self.refined < self.signals.len() { self.remove_all(false); }
        self.audio.copy_from_slice(&self.received);
        self.band.reuse = REUSE_CHANGE_LAST;
        self.subtractor.remove_together(&self.workers, &mut self.audio, &self.signals, &self.starts);
        self.passes(settings, PASSES_FULL, SYNCMIN_TRACK, apriori, 0, Stage::Last);
    }

    /// Decodes and subtracts the signals in the audio.
    ///
    /// * count: most passes to make
    /// * threshold: least strength of a candidate
    /// * known: how many of the signals were already known at the start
    fn passes(&mut self, settings: &Settings, count: usize, threshold: f32, apriori: &[Apriori], known: usize, stage: Stage) {
        let (track, is_long) = (stage.tracks(), stage == Stage::TrackerLong);
        let full = if stage == Stage::Normal { settings.depth.min(DEPTH_NORMAL) } else { settings.depth };
        self.mine = (0..known).collect();
        let mut found_before = 0;
        for pass in 1..=count {
            if pass > 1 {
                if self.mine.len() == found_before { break; } // nothing new was subtracted
                found_before = self.mine.len();
            }
            let depth = if pass == 1 && track { DEPTH_NORMAL } else { full };
            let method = if track { TRIED_TRACKER + depth } else { depth };
            let audio = &self.audio[LEAD_IN..];
            let candidates = self.search.run(&self.workers, audio, &mut self.band, settings.range, threshold, settings.qso_freq);
            let Some(mut candidates) = candidates else { return };
            if self.sync.is_none() { self.sync = Some(self.search.curve(threshold)); }

            candidates.retain(|candidate| !self.band.would_fail(candidate, method, !apriori.is_empty()));
            let context = Context {
                band: &self.band,
                depth,
                extra_deep: track,
                calls: &self.callsigns,
                apriori,
                qso_freq: settings.qso_freq,
            };
            let (search, demodulators) = (&self.search, &self.demodulators);
            let results = self.workers.run(candidates.iter().collect(), |candidate, worker| {
                let printed = power_of(&search.noise, candidate.freq);
                let least = if settings.extra_deep && stage != Stage::Normal { printed.min(power_of(&search.noise_in_parts, candidate.freq)) } else { printed };
                let again = track && depth == DEPTH_DEEP && context.band.would_fail(candidate, TRIED_TRACKER + DEPTH_NORMAL, !apriori.is_empty());
                demodulators.of(worker).decode(candidate, Noise { printed, least }, again, &context)
            });
            for (candidate, result) in candidates.into_iter().zip(results) {
                match result {
                    Ok(signal) => {
                        if let Some(failure) = signal.extra && failure != Failure::TryAgain { self.band.record_failure(candidate, method, failure); }
                        if signal.extra.is_none() || stage == Stage::Last {
                            self.subtractor.remove(&self.workers, &mut self.audio, &signal, false, false, None, is_long);
                        }
                        self.add(signal, settings, stage);
                    }
                    Err(Failure::TryAgain) => {}
                    Err(failure) => self.band.record_failure(candidate, method, failure),
                }
            }
        }
    }

    /// Keeps a decoded signal if its message is new.
    fn add(&mut self, signal: Signal, settings: &Settings, stage: Stage) {
        let read = message::unpack(signal.message, &self.callsigns, &settings.my_call, &settings.his_call);
        let (text, heard) = read.unwrap_or_default();
        for call in heard { self.callsigns.add(&call); }
        // beyond depth 2 a <...> may read differently, so compare the message bits too
        let is_same = |other: &Signal| stage != Stage::Normal && other.message == signal.message;
        let known = self.messages.iter().zip(&self.signals).position(|(message, other)| message.text == text || is_same(other));
        if let Some(i) = known && is_same(&self.signals[i]) { self.messages[i].text.clone_from(&text); }  // it may know the callsign
        if signal.extra.is_some() && stage != Stage::Last {
            if known.is_none() && self.extras.iter().all(|(other, _)| other.message != signal.message) { self.extras.push((signal, text)); }
            return;
        }
        if known.is_none() && self.messages.len() >= MAX_DECODES { return; }
        self.mine.insert(known.unwrap_or(self.messages.len()));
        if known.is_none() { self.keep(signal, text, stage.tracks()); }
    }

    /// A new signal, and what is reported about it.
    fn keep(&mut self, signal: Signal, text: String, extra_deep: bool) {
        self.messages.push(Message {
            text,
            snr: round(signal.snr),
            time_offset: signal.time - NOMINAL_START,
            frequency: signal.freq,
            sync: signal.sync,
            quality: 1.0 - (signal.errors as f32 + signal.distance)/QUAL_SCALE,
            apriori_type: signal.apriori,
            extra_deep,
            expected: false,
        });
        self.signals.push(signal);
        self.starts.push(None);
    }

    /// A callsign that was <...> at first can be known later in the slot, so a message can be there twice, with the same bits but
    /// another text. Both are subtracted, because taking out what is left of the signal uncovers others. Here the first one stays,
    /// with the newer text.
    fn merge_doubles(&mut self) {
        let mut places: Vec<(MessageBits, usize)> = Vec::new();
        let mut merged: Vec<Message> = Vec::new();
        for (message, signal) in std::mem::take(&mut self.messages).into_iter().zip(&self.signals) {
            if let Some((_, place)) = places.iter().find(|(bits, _)| *bits == signal.message) {
                merged[*place].text = message.text;
            } else {
                places.push((signal.message, merged.len()));
                merged.push(message);
            }
        }
        self.messages = merged;
    }
}
