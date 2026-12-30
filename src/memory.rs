// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! What was heard in the last slots, and what is expected from it.

use std::collections::{HashMap, HashSet};

use crate::constants::*;
use crate::demodulator::Signal;
use crate::ldpc_code::Message;
use crate::message::pack_grid4;

/// A message that was heard or is expected. Standard ones have two callsigns, each with its /R or /P, and what follows. The other
/// kinds are only expected again as they were.
#[derive(Clone, Copy)]
pub struct Text {
    pub message: Message,
    is_standard: bool,
    /// The type, and in a standard message the callsigns, the R before what follows, and the locator or report.
    i3: u32,
    to: u32,
    from: u32,
    roger: bool,
    end: i32,
}

/// RR73, which is sent as a locator.
fn rr73() -> i32 {
    pack_grid4(WORD_RR73) as i32
}

impl Text {
    fn new(message: Message) -> Self {
        let field = |from: usize, width: usize| (message >> (MSG_BITS - from - width) & ((1 << width) - 1)) as u32;
        let i3 = field(I3_BIT, TYPE_BITS);
        Self {
            message,
            is_standard: matches!(i3, I3_STANDARD | I3_STANDARD_P),
            i3,
            to: field(0, AP_CALL_BITS),
            from: field(AP_CALL_BITS, AP_CALL_BITS),
            roger: field(ROGER_BIT, 1) != 0,
            end: field(GRID4_BIT, GRID4_BITS) as i32,
        }
    }

    /// A standard message.
    fn of(i3: u32, to: u32, from: u32, roger: bool, end: i32) -> Self {
        let calls = (to as Message) << AP_CALL_BITS | from as Message;
        let rest = (roger as Message) << (GRID4_BITS + TYPE_BITS) | (end as Message) << TYPE_BITS | i3 as Message;
        Self::new(calls << (1 + GRID4_BITS + TYPE_BITS) | rest)
    }

    fn has_locator(&self) -> bool {
        self.end < MAX_GRID4 && self.end != rr73() && !self.roger
    }
    fn has_report(&self) -> bool {
        self.end >= MAX_GRID4 + REPORT_FIRST
    }
    /// Is it to a station, and not CQ, DE or QRZ?
    fn is_call(&self) -> bool {
        self.to >= 2*TOKENS
    }
    fn has_sender_of(&self, other: &Self) -> bool {
        if self.is_standard { other.is_standard && other.from == self.from } else { other.message == self.message }
    }
}

/// Where and when a text was sent.
#[derive(Clone, Copy)]
pub struct Heard {
    pub text: Text,
    pub freq: f32,
    /// Start in s from the beginning of the recording.
    pub time: f32,
}

impl Heard {
    fn new(signal: &Signal) -> Self {
        Self { text: Text::new(signal.message), freq: signal.freq, time: signal.time }
    }
}

/// Where to look for a station.
#[derive(Clone, Copy)]
pub struct Place {
    pub last: Heard,
    pub freq: f32,
    /// Not where it was heard last, but on the frequency of a partner.
    has_moved: bool,
}

/// A message that was found.
#[derive(Clone, Copy)]
pub struct Find {
    pub place: Heard,
    /// How far above chance it is, in standard deviations.
    pub clear: f32,
    /// Share of the symbols that fit.
    pub share: f32,
    /// Of the signal.
    pub power: f32,
}

/// What a station may send, without repetition, and whether it is a report that it has not sent yet.
struct Expected {
    i3: u32,
    me: u32,
    known: HashSet<Message>,
    texts: Vec<(Text, bool)>,
}

impl Expected {
    fn add(&mut self, text: Text, is_report: bool) {
        if self.texts.len() < MEMORY_TEXTS && self.known.insert(text.message) { self.texts.push((text, is_report)); }
    }
    /// The three ways to end a contact.
    fn add_ends(&mut self, to: u32) {
        for end in [rr73(), MAX_GRID4 + REPORT_73, MAX_GRID4 + REPORT_RRR] { self.add(Text::of(self.i3, to, self.me, false, end), false); }
    }
    fn add_reports(&mut self, to: u32, roger: bool) {
        for db in MEMORY_REPORTS { self.add(Text::of(self.i3, to, self.me, roger, MAX_GRID4 + REPORT_OFFSET + db), true); }
    }
}

/// Whom a station has called: does it get an R with a report next, or a report?
struct Partner {
    call: u32,
    is_asked: bool,
    is_told: bool,
}

/// What was heard in the last slots, to find messages that are expected from it. For a program that decodes slots that follow each
/// other: make one, and give it to every decoding, see [`Decoder::decode_next`](crate::Decoder::decode_next).
///
/// To read a message that can be anything, a signal has to be strong enough to tell its 91 bits. To tell whether a message that is known
/// already is there takes much less. So when the decoder is done with a slot and has subtracted all it has found, each station that
/// was heard at this time of the minute in the last 8 slots, and not now, is looked for in what is left, near its last frequency and
/// time, and on the frequency of its partner, where some go to call or to answer. These are the texts it may send:
///
/// * what it has sent already;
/// * to the stations it has called: RR73, 73, RRR, and R with a report if it has sent a locator, or another report if it has sent one,
///   because it may have changed;
/// * CQ with its locator;
/// * to those that have just called it: RR73, 73, RRR, and a report.
///
/// What was found goes into the memory as well. A station that is not there any more is not found again, whatever the memory says.
#[derive(Default)]
pub struct Memory {
    slots: HashMap<i64, Vec<Heard>>,
}

impl Memory {
    /// Makes an empty memory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets everything, for another receiver or band.
    pub fn clear(&mut self) {
        self.slots.clear();
    }

    fn heard(&self, slot: i64) -> &[Heard] {
        self.slots.get(&slot).map_or(&[], |heard| heard)
    }
    /// What was heard this many slots back, the last ones first.
    fn before(&self, slot: i64, first: i64, last: i64) -> impl Iterator<Item = (i64, &Heard)> {
        (first..=last).step_by(2).flat_map(move |back| self.heard(slot - back).iter().map(move |heard| (back, heard)))
    }

    /// Where to look for whom in this slot, when these signals were found.
    pub(crate) fn places(&self, slot: i64, signals: &[Signal]) -> Vec<Place> {
        let now: Vec<Text> = signals.iter().map(|signal| Text::new(signal.message)).collect();
        let mut places: Vec<Place> = Vec::new();
        for (_, last) in self.before(slot, 2, MEMORY_SLOTS) { // each station as it was heard last
            if places.len() == MEMORY_STATIONS { break; }
            let is_known = |place: &Place| last.text.has_sender_of(&place.last.text) && (place.freq - last.freq).abs() < MEMORY_NEAR;
            if !places.iter().any(is_known) { places.push(Place { last: *last, freq: last.freq, has_moved: false }); }
        }
        places.retain(|place| !now.iter().any(|text| place.last.text.has_sender_of(text)));
        for i in 0..places.len() { self.add_partners(slot, places[i].last, &mut places); }
        places
    }

    /// Adds the frequencies where its partners were heard sending in the last slots: those it has called, and those that have called it.
    fn add_partners(&self, slot: i64, last: Heard, places: &mut Vec<Place>) {
        let text = &last.text;
        if !text.is_standard { return; }
        for (_, other) in self.before(slot, 1, MEMORY_ANSWERS) {
            if places.len() == MEMORY_STATIONS { return; }
            if !other.text.is_standard || other.text.from != text.to && other.text.to != text.from { continue; }
            let is_known = |place: &Place| {
                place.last.text.is_standard && place.last.text.from == text.from && (place.freq - other.freq).abs() <= MEMORY_DF as f32*MEMORY_HZ
            };
            if !places.iter().any(is_known) { places.push(Place { last, freq: other.freq, has_moved: true }); }
        }
    }

    /// What the station that was heard with this text may send, and whether that is a report that it has not sent yet.
    pub(crate) fn expect(&self, slot: i64, last: Text) -> Vec<(Text, bool)> {
        if !last.is_standard { return vec![(last, false)]; }
        let me = last.from;
        let mut list = Expected { i3: last.i3, me, known: HashSet::new(), texts: Vec::new() };
        let (mut partners, mut locator, mut cq): (Vec<Partner>, _, _) = (Vec::new(), None, None);
        for (back, Heard { text, .. }) in self.before(slot, 2, MEMORY_SLOTS) {              // what it has sent
            if !text.is_standard || text.from != me { continue; }
            list.add(*text, false);
            if text.has_locator() { locator = Some(text.end); }
            if !text.is_call() {
                cq = cq.or(Some(text.to));
                continue;
            }
            let i = partners.iter().position(|partner| partner.call == text.to).unwrap_or(partners.len());
            if i == MEMORY_PARTNERS { continue; }
            if i == partners.len() { partners.push(Partner { call: text.to, is_asked: false, is_told: false }); }
            partners[i].is_asked |= text.has_locator() && back <= MEMORY_SLOTS/2 || text.has_report() && text.roger;
            partners[i].is_told |= text.has_report() && !text.roger;
        }
        for partner in &partners { list.add_ends(partner.call); }
        if let Some(locator) = locator { list.add(Text::of(last.i3, cq.unwrap_or(2*TOKEN_CQ), me, false, locator), false); }
        for (_, Heard { text, .. }) in self.before(slot, 1, MEMORY_ANSWERS) {               // who has called it
            if !text.is_standard || text.to != me { continue; }
            list.add_ends(text.from);
            if text.has_locator() { list.add_reports(text.from, false); }
            else if text.has_report() && !text.roger { list.add_reports(text.from, true); }
        }
        for partner in &partners {
            if partner.is_asked { list.add_reports(partner.call, true); }
            if partner.is_told { list.add_reports(partner.call, false); }
        }
        list.texts
    }

    /// Keeps the signals of this slot and what was found at the places. Returns the finds that count.
    pub(crate) fn keep(&mut self, slot: i64, signals: &[Signal], places: &[Place], finds: Vec<Option<Find>>) -> Vec<Find> {
        let mut now: Vec<Heard> = signals.iter().map(Heard::new).collect();
        let (mut kept, mut found) = (Vec::new(), HashSet::new());                          // found: the callsigns
        for (place, find) in places.iter().zip(finds) {
            let (Some(find), last) = (find, &place.last.text) else { continue };
            if place.has_moved && found.contains(&last.from) { continue; } // a station that was found near its last frequency has not moved
            if last.is_standard { found.insert(last.from); }
            if now.iter().any(|heard| heard.text.message == find.place.text.message) { continue; }                      // a station at two places
            now.push(find.place);
            kept.push(find);
        }
        self.slots.insert(slot, now);
        self.slots.retain(|old, _| (slot - MEMORY_SLOTS + 1..=slot).contains(old));
        kept
    }
}
