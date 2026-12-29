// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! A KiwiSDR receiver as the source of 15 s slots.
//!
//! ```text
//! Protocol, as in the KiwiSDR project's own client (github.com/jks-prv/kiwiclient):
//!   ws://HOST:PORT/time/SND
//!   -> SET auth t=kiwi p=            (t=prot p=PASSWORD with a password)
//!   from there: "MSG" and a byte, then name=value name=value ...
//!        audio_rate=N    -> SET AR OK in=N out=44100
//!        sample_rate=R   -> the settings of the receiver
//!        too_busy, badp, down, redirect: refused
//!   and "SND", flags (1 byte), sequence number (4), S-meter (2, big-endian), then the samples:
//!        16 bits, big-endian, or IMA ADPCM with 4 bits
//!   -> SET keepalive, once a second
//! ```
//!
//! Timing: the audio has no time stamps, so a sample's time is an anchor plus the number of samples before it. Audio can arrive
//! late but never early. So the anchor follows the earliest arrivals: audio earlier than expected moves it back at once; it
//! moves forward only if everything in a window of WINDOW_MS came late, by more than DRIFT_S (the receiver's clock is slower
//! than it says) or GAP_S (audio is missing). Samples go into the slot at their own time, so a gap stays silent and what follows
//! is not shifted. Small corrections wait for the next slot, because a jump in the middle of a signal makes it weaker.
//!
//! What delays all the audio, the receiver's buffer and the network, cannot be seen from this. The program finds it from the
//! time offsets of the messages, and set_delay corrects it.
//!
//! With a list, any failure moves on to the next receiver, in random order; the address given is tried first. A slot never holds
//! audio of two receivers.

use std::hash::{BuildHasher, RandomState};
use std::sync::mpsc::{self, Receiver as Channel, Sender};
use std::thread;
use std::time::{Duration, Instant};

use express8rust::{SAMPLE_RATE, SLOT_SAMPLES};

use crate::connection::{Connection, End, Event};
use crate::constants::*;
use crate::log::{self, Kind, say, utc_now};
use crate::receiver::Receiver;

const RATE: f64 = SAMPLE_RATE as f64;

/// What to receive.
pub struct Settings {
    /// The receiver, or None for those of the list.
    pub address: Option<Receiver>,
    pub freq_khz: f64,
    pub centre_hz: i32,
    pub width_hz: i32,
    pub user: String,
    /// Only sent to the address.
    pub password: String,
}

/// 15 s of audio for the decoder.
pub struct Slot {
    /// Start of the slot, in seconds since 1970.
    pub start: u64,
    /// Part of the slot that has audio.
    pub coverage: f64,
    /// Mean S-meter reading, dBm.
    pub level: f64,
    /// Delay of the audio in s, already corrected in this slot.
    pub delay: f64,
    /// Label of the receiver.
    pub receiver: String,
    /// 12000 per second.
    pub samples: Vec<i16>,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Stopped,
    WaitRetry,
    Connecting,
    WaitAudio,
    Streaming,
}

/// The slot that is being filled.
struct Filling {
    number: i64,
    samples: Vec<i16>,
    /// The next position, and how many samples are there.
    pos: usize,
    placed: usize,
    level_sum: f64,
    levels: usize,
}

/// When the audio arrives.
struct Timing {
    anchor: f64,
    received: u64,
    least_late: f64,
    window_at: Instant,
}

/// A receiver as the source of slots. All is for one thread, and on_slot is called on it too: it should not decode there, that
/// would hold up the audio.
pub struct Source {
    settings: Settings,
    list: Vec<Receiver>,
    on_slot: Box<dyn FnMut(Slot)>,

    now: Receiver,
    other_port_tried: bool,
    picked: bool,
    any_audio: bool,
    redirects: i32,
    next: usize,
    tried: usize,
    state: State,
    connection: Option<Connection>,
    /// All connections that still do something hold the first one.
    working: (Sender<()>, Channel<()>),
    retry_at: Instant,
    connect_at: Instant,
    audio_at: Instant,
    keepalive_at: Instant,
    backoff: u64,
    /// A converter in front of the receiver; its highest frequency.
    offset_khz: f64,
    range_khz: f64,
    sample_rate: f64,
    /// ADPCM
    step: i32,
    last_sample: i32,

    timing: Option<Timing>,
    delay: f64,
    slot: Option<Filling>,
    closed: i64,
}

fn is_over(since: Instant, ms: u64) -> bool {
    since.elapsed() >= Duration::from_millis(ms)
}

/// The text with %XX replaced by the characters they stand for.
fn unescaped(text: &str) -> String {
    let mut parts = text.split('%');
    let mut bytes = parts.next().unwrap_or("").as_bytes().to_vec();
    for part in parts {
        match part.get(..2).and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) => {
                bytes.push(byte);
                bytes.extend(&part.as_bytes()[2..]);
            }
            None => {
                bytes.push(b'%');
                bytes.extend(part.as_bytes());
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Source {
    /// Without a list there has to be an address.
    pub fn new(settings: Settings, list: Vec<Receiver>, on_slot: Box<dyn FnMut(Slot)>) -> Self {
        let now = Instant::now();
        Self {
            now: settings.address.clone().unwrap_or_else(|| list[0].clone()),
            settings,
            list,
            on_slot,
            other_port_tried: false,
            picked: false,
            any_audio: false,
            redirects: 0,
            next: 0,
            tried: 0,
            state: State::Stopped,
            connection: None,
            working: mpsc::channel(),
            retry_at: now,
            connect_at: now,
            audio_at: now,
            keepalive_at: now,
            backoff: BACKOFF_MIN_MS,
            offset_khz: 0.0,
            range_khz: RANGE_DEFAULT,
            sample_rate: 0.0,
            step: 0,
            last_sample: 0,
            timing: None,
            delay: 0.0,
            slot: None,
            closed: -1,
        }
    }

    // ---- slots -----------------------------------------------------------------------------

    fn close_slot(&mut self) {
        let Some(slot) = self.slot.take() else { return };
        self.closed = slot.number;
        let (start, coverage) = (slot.number as u64*SLOT_SECONDS as u64, (slot.placed as f64/SLOT_SAMPLES as f64).min(1.0));
        if slot.placed < COVER_MIN {
            return log::write(start, &[(Kind::Skip, format!("receiver={} received={coverage:.2}, too little", self.now.label()))]);
        }
        (self.on_slot)(Slot {
            start,
            coverage,
            level: slot.level_sum/slot.levels.max(1) as f64,
            delay: self.delay,
            receiver: self.now.label(),
            samples: slot.samples,
        });
    }

    fn add_samples(&mut self, samples: &[i16], level: f64) {
        let rate = if self.sample_rate > 0.0 { self.sample_rate } else { RATE };
        let (utc, n) = (utc_now(), samples.len());
        let timing = self.timing.get_or_insert_with(|| {
            Timing { anchor: utc - n as f64/rate, received: 0, least_late: f64::INFINITY, window_at: Instant::now() }
        });
        let late = utc - (timing.anchor + (timing.received + n as u64) as f64/rate);
        if late < 0.0 { timing.anchor += late; }
        timing.least_late = timing.least_late.min(late.max(0.0));
        if is_over(timing.window_at, WINDOW_MS) {
            if timing.least_late > GAP_S { say(&format!("{}: {:.1} s of audio are missing", self.now.label(), timing.least_late)); }
            if timing.least_late > DRIFT_S { timing.anchor += timing.least_late; }
            timing.least_late = f64::INFINITY;
            timing.window_at = Instant::now();
        }
        let time = timing.anchor + timing.received as f64/rate - self.delay;
        timing.received += n as u64;
        // where a time is in a slot; before its start it is negative
        let at = |time: f64, number: i64| ((time - number as f64*SLOT_SECONDS)*RATE).round() as i64;
        let mut number = (time/SLOT_SECONDS).floor() as i64;
        let mut pos = at(time, number);
        if let Some(slot) = &self.slot {
            let slip = (number - slot.number)*SLOT_SAMPLES as i64 + pos - slot.pos as i64;    // against the end of the last samples
            if slot.pos < SLOT_SAMPLES && (slip.abs() as f64) < SLIP_S*RATE { (number, pos) = (slot.number, slot.pos as i64); }
        }
        for (i, sample) in samples.iter().enumerate() {
            if pos >= SLOT_SAMPLES as i64 {                   // the next slot starts at its exact time
                let start = at(time + i as f64/rate, number + 1);
                if start < 0 { continue; }
                pos = start;
                number += 1;
            }
            let filling = self.slot.as_ref().map(|slot| slot.number);
            if filling != Some(number) {
                if filling.is_some_and(|filling| number < filling) || number <= self.closed {         // the anchor went back over the end of a slot
                    pos += 1;
                    continue;
                }
                self.close_slot();
                self.slot = Some(Filling { number, samples: vec![0; SLOT_SAMPLES], pos: 0, placed: 0, level_sum: 0.0, levels: 0 });
            }
            if let Some(slot) = &mut self.slot {
                slot.samples[pos as usize] = *sample;
                slot.placed += 1;
                slot.pos = pos as usize + 1;
            }
            pos += 1;
        }
        if let Some(slot) = &mut self.slot {
            slot.level_sum += level;
            slot.levels += 1;
        }
    }

    /// The audio of this receiver arrives so late, in s. Corrects the slot being received, too.
    pub fn set_delay(&mut self, receiver: &str, delay: f64) {
        if self.state == State::Stopped || receiver != self.now.label() || delay.abs() > DELAY_MAX { return; }
        let later = ((delay - self.delay)*RATE).round() as i64;
        self.delay = delay;
        let Some(slot) = &mut self.slot else { return };
        // what is already in the slot belongs that much earlier
        let size = later.unsigned_abs() as usize;
        if later > 0 {
            slot.samples.copy_within(size.., 0);
            slot.samples[SLOT_SAMPLES - size..].fill(0);
        } else {
            slot.samples.copy_within(..SLOT_SAMPLES - size, size);
            slot.samples[..size].fill(0);
        }
        slot.pos = (slot.pos as i64 - later).clamp(0, SLOT_SAMPLES as i64) as usize;
        slot.placed = slot.placed.min(slot.pos);
    }

    // ---- which receiver, and when ----------------------------------------------------------

    fn retry_after(&mut self, ms: u64) {
        self.connection = None;
        self.state = State::WaitRetry;
        self.retry_at = Instant::now() + Duration::from_millis(ms);
    }

    fn set_receiver(&mut self, receiver: Receiver) {
        if !receiver.is_same(&self.now) { self.delay = 0.0; }
        self.now = receiver;
        self.other_port_tried = false;
    }

    fn pick_next(&mut self) -> bool {
        while let Some(receiver) = self.list.get(self.next).cloned() {
            self.next += 1;
            if self.settings.address.as_ref().is_some_and(|address| address.is_same(&receiver)) { continue; }
            self.set_receiver(receiver);
            self.tried += 1;
            self.picked = true;
            return true;
        }
        false
    }

    fn first_of_list(&mut self) {
        let random = RandomState::new();                      // new keys each time, so the order is random
        self.list.sort_by_cached_key(|receiver| random.hash_one(receiver.label()));
        (self.next, self.tried, self.any_audio) = (0, 0, false);
        match self.settings.address.clone() {
            None => { self.pick_next(); }
            Some(address) => {
                self.set_receiver(address);
                self.tried = 1;
            }
        }
    }

    /// This receiver does not work: the next one of the list, or without a list the same one again.
    fn failed(&mut self, wait: Wait, why: &str) {
        self.connection = None;
        let error = format!("error: {}: {why}", self.now.label());
        self.redirects = 0;
        if !self.list.is_empty() {
            self.close_slot();
            say(&error);
            let mut pause = MOVE_ON_MS;
            if !self.pick_next() {
                if !self.any_audio {
                    pause = PASS_MS;
                    say(&format!("none of the {} receivers gave audio, starting again in {} s", self.tried, PASS_MS/MS_PER_S));
                }
                self.first_of_list();
            }
            self.retry_after(pause);
            return;
        }
        let pause = match wait {
            Wait::Never => {
                say(&error);
                self.state = State::Stopped;
                return;
            }
            Wait::Longer => {
                let pause = self.backoff;
                self.backoff = (2*pause).min(BACKOFF_MAX_MS);
                pause
            }
            Wait::Ms(ms) => ms,
        };
        say(&format!("{error}; trying again in {} s", pause/MS_PER_S));
        if let Some(address) = self.settings.address.clone() { self.set_receiver(address); }
        self.retry_after(pause);
    }

    /// The connection has ended by itself.
    fn ended(&mut self, end: End) {
        if let Some(location) = end.location { return self.redirected(&location); }
        // an address without a port can mean the KiwiSDR's own port as well
        let other = self.state == State::Connecting && !self.now.has_port && !self.now.is_secure && self.now.port != KIWI_PORT;
        if other && !end.is_unknown_host && !self.other_port_tried {
            say(&format!("error: {}: {}", self.now.label(), end.reason));
            self.other_port_tried = true;
            self.now.port = KIWI_PORT;
            self.retry_after(MOVE_ON_MS);
        } else {
            self.failed(Wait::Longer, &end.reason);
        }
    }

    /// A receiver that is full can name another one, and a web server can name the receiver's real address.
    fn redirected(&mut self, to: &str) {
        let Some(receiver) = Receiver::parse(to) else {
            return self.failed(Wait::Ms(BUSY_MS), &format!("it sends us to \"{to}\", which is not an address"));
        };
        self.redirects += 1;
        if self.redirects > MAX_REDIRECTS { return self.failed(Wait::Ms(BUSY_MS), &format!("{MAX_REDIRECTS} redirects, and no receiver")); }
        let from = self.now.label();
        self.close_slot();
        self.set_receiver(receiver);
        say(&format!("{from} sends us to {}", self.now.label()));
        self.retry_after(REDIRECT_MS);
    }

    fn connect(&mut self) {
        (self.offset_khz, self.range_khz, self.sample_rate) = (0.0, RANGE_DEFAULT, 0.0);
        (self.step, self.last_sample, self.timing) = (0, 0, None);
        self.state = State::Connecting;
        self.connect_at = Instant::now();
        say(&format!("connecting to {}{}", self.now.label(), if self.picked { ", chosen at random" } else { "" }));
        self.picked = false;
        // the time only has to be new for each connection
        let address = format!("{}://{}/{}/SND", if self.now.is_secure { "wss" } else { "ws" }, self.now.label(), utc_now() as u64);
        self.connection = Some(Connection::new(&self.now.host, self.now.port, address, self.working.0.clone()));
    }

    // ---- messages of the receiver ----------------------------------------------------------

    fn set(&self, command: &str) {
        if let Some(connection) = &self.connection { connection.send(format!("SET {command}")); }
    }

    fn refused(&mut self, code: i32) {
        let (wait, why) = match code {
            0 => return,                                      // accepted
            1 if self.settings.password.is_empty() => (Wait::Never, "it wants a password, or all places without one are taken".into()),
            1 => (Wait::Never, "the password is wrong".into()),
            2 => (Wait::Ms(ADDRESS_MS), "it is still looking up its own address".into()),
            5 => (Wait::Ms(BUSY_MS), "it allows one connection from each address and has one from yours".into()),
            6 => (Wait::Ms(UPDATE_MS), "it is updating its database".into()),
            _ => (Wait::Ms(BUSY_MS), format!("it refused the connection (badp={code})")),
        };
        self.failed(wait, &why);
    }

    fn tune(&mut self) {
        let (khz, centre, half) = (self.settings.freq_khz - self.offset_khz, self.settings.centre_hz, self.settings.width_hz/2);
        if !(0.0..=self.range_khz).contains(&khz) {
            self.failed(Wait::Never, &format!("it does not receive {:.3} kHz", self.settings.freq_khz));
        } else {
            self.set(&format!("mod=usb low_cut={} high_cut={} freq={khz:.3}", centre - half, centre + half));
        }
    }

    fn on_setting(&mut self, name: &str, value: &str) {
        let number: f64 = value.parse().unwrap_or(0.0);
        match name {
            "audio_rate" => self.set(&format!("AR OK in={} out=44100", number as i32)),
            "sample_rate" => self.on_sample_rate(number),
            "bandwidth" => if number > 0.0 { self.range_khz = number/HZ_PER_KHZ; },
            "freq_offset" => {
                let is_new = self.offset_khz != number;
                self.offset_khz = number;
                if is_new && self.state != State::Connecting { self.tune(); }
            }
            "too_busy" => self.failed(Wait::Ms(BUSY_MS), &format!("all {value} places are taken")),
            "monitor" => self.failed(Wait::Ms(BUSY_MS), "all places are taken"),
            "ip_limit" => {
                let minutes = value.split(',').next().unwrap_or("0");
                self.failed(Wait::Never, &format!("your address has used up its {minutes} minutes for today"));
            }
            "badp" => self.refused(number as i32),
            "down" => self.failed(Wait::Ms(BUSY_MS), "it is switched off"),
            "redirect" => self.redirected(&unescaped(value)),
            _ => {}
        }
    }

    fn on_sample_rate(&mut self, rate: f64) {
        self.sample_rate = rate;
        if (rate - RATE).abs() > RATE_SPREAD {
            return self.failed(Wait::Never, &format!("its audio has {rate:.0} samples/s, only {SAMPLE_RATE} are supported"));
        }
        for command in ["squelch=0 max=0", "genattn=0", "gen=0 mix=-1"] { self.set(command); }
        self.set(&format!("ident_user={}", self.settings.user));
        self.tune();
        self.set("agc=1 hang=0 thresh=-100 slope=6 decay=1000 manGain=50");
        self.set("compression=0");                            // compressing would add noise
        self.set("keepalive");
        self.keepalive_at = Instant::now();
        if self.state == State::Connecting { (self.state, self.audio_at) = (State::WaitAudio, Instant::now()); }
    }

    fn adpcm(&mut self, code: u8) -> i16 {
        let step = ADPCM_STEPS[self.step as usize];
        let part = |bit: u8, shift: u32| if code & bit != 0 { step >> shift } else { 0 };
        let change = (step >> 3) + part(1, 2) + part(2, 1) + part(4, 0);
        self.step = (self.step + ADPCM_MOVES[(code & 7) as usize]).clamp(0, ADPCM_STEPS.len() as i32 - 1);
        self.last_sample = (self.last_sample + if code & 8 != 0 { -change } else { change }).clamp(i16::MIN.into(), i16::MAX.into());
        self.last_sample as i16
    }

    fn on_audio(&mut self, data: &[u8]) {
        let Some((&[flags, _, _, _, _, high, low], data)) = data.split_first_chunk::<SND_HEADER>() else { return };
        if data.is_empty() || flags & FLAG_STEREO != 0 { return; }
        let is_compressed = flags & FLAG_ADPCM != 0;
        let level = METER_SCALE*u16::from_be_bytes([high, low]) as f64 + METER_ZERO;
        if self.state != State::Streaming {
            (self.state, self.backoff, self.redirects, self.any_audio) = (State::Streaming, BACKOFF_MIN_MS, 0, true);
            let kind = if is_compressed { ", compressed" } else { "" };
            say(&format!("receiving {}, {:.3} kHz USB, {level:.0} dBm{kind}", self.now.label(), self.settings.freq_khz));
        }
        self.audio_at = Instant::now();
        let read = if flags & FLAG_LITTLE != 0 { i16::from_le_bytes } else { i16::from_be_bytes };
        let samples: Vec<i16> = if is_compressed { data.iter().flat_map(|b| [self.adpcm(b & 0x0f), self.adpcm(b >> 4)]).collect() }
            else { data.as_chunks().0.iter().map(|v| read(*v)).collect() };
        if !samples.is_empty() { self.add_samples(&samples, level); }
    }

    fn on_message(&mut self, message: &[u8]) {
        let Some((tag, data)) = message.split_at_checked(TAG_LEN).filter(|(_, data)| !data.is_empty()) else { return };
        match tag {
            b"SND" => self.on_audio(data),
            b"MSG" => {
                let text = String::from_utf8_lossy(&data[1..]);
                for part in text.split([' ', '\0']).filter(|part| !part.is_empty()) {
                    if self.connection.is_none() { return; }  // it has refused us
                    let (name, value) = part.split_once('=').unwrap_or((part, ""));
                    self.on_setting(name, value);
                }
            }
            _ => {}
        }
    }

    // ---- from the program ------------------------------------------------------------------

    pub fn start(&mut self) {
        if !self.list.is_empty() { self.first_of_list(); }
        self.connect();
    }

    /// Does the work of the next STEP_MS; to be called all the time. False if there is nothing left to try.
    pub fn step(&mut self) -> bool {
        if self.connection.is_none() && self.state != State::Stopped { thread::sleep(Duration::from_millis(STEP_MS)); }
        // waits only for the first event; those that are here already are read as well
        let mut wait = STEP_MS;
        while let Some(event) = self.connection.as_ref().and_then(|connection| connection.next(wait)) {
            wait = 0;
            match event {
                Event::Open => {
                    let is_ours = self.settings.address.as_ref().is_some_and(|address| address.is_same(&self.now));
                    if is_ours && !self.settings.password.is_empty() { self.set(&format!("auth t=prot p={}", self.settings.password)); }
                    else { self.set("auth t=kiwi p="); }
                }
                Event::Message(message) => self.on_message(&message),
                Event::End(end) => self.ended(end),
            }
        }
        let is_late = |slot: &Filling| utc_now() > (slot.number + 1) as f64*SLOT_SECONDS + self.delay + FLUSH_S;
        if self.slot.as_ref().is_some_and(is_late) { self.close_slot(); }
        match self.state {
            State::WaitRetry => if Instant::now() >= self.retry_at { self.connect(); },
            State::Connecting => {
                let limit = if self.list.is_empty() { CONNECT_MS } else { CONNECT_LIST_MS };
                if is_over(self.connect_at, limit) { self.ended(End { reason: "no answer".into(), ..End::default() }); }
            }
            State::WaitAudio | State::Streaming => {
                if is_over(self.audio_at, STALL_MS) { self.failed(Wait::Longer, &format!("no audio for {} s", STALL_MS/MS_PER_S)); }
                else if is_over(self.keepalive_at, KEEPALIVE_MS) {
                    self.set("keepalive");
                    self.keepalive_at = Instant::now();
                }
            }
            State::Stopped => {}
        }
        self.state != State::Stopped
    }

    /// Goes on to another receiver of the list now.
    pub fn next(&mut self) {
        if self.list.is_empty() { return say("there is no list of receivers to choose from"); }
        self.connection = None;
        self.close_slot();
        self.redirects = 0;
        let before = self.now.clone();
        for _ in 0..2 {
            if !self.pick_next() { self.first_of_list(); }
            if !self.now.is_same(&before) { break; }
        }
        self.retry_after(0);
    }

    /// This receiver brought no message for a while: goes on to another one, if it is still the one in use and there is a list.
    pub fn leave(&mut self, receiver: &str) {
        if self.list.is_empty() || receiver != self.now.label() { return; }
        say(&format!("{receiver}: no message in {QUIET_SLOTS} slots, going on to another receiver"));
        self.next();
    }

    /// Says goodbye to the receiver, and waits a little until that is done.
    pub fn stop(mut self) {
        self.connection = None;
        let (working, ended) = self.working;
        drop(working);
        let _ = ended.recv_timeout(Duration::from_millis(2*CLOSE_MS));
    }
}

/// When to try a receiver again.
enum Wait {
    Never,
    Ms(u64),
    /// Longer each time.
    Longer,
}
