// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The callsigns heard so far.

use std::collections::BTreeMap;
use std::fmt;

use crate::constants::*;

/// The callsigns heard so far. FT8 sends some callsigns only as a hash of 10, 12 or 22 bits, which is resolved with this
/// table.
///
/// `to_string()` gives the table as text, one entry per line: size of the hash, hash, callsign. It is the same format as that
/// of the versions in other languages.
#[derive(Clone, Debug, Default)]
pub struct Callsigns {
    hash10: BTreeMap<u32, String>,
    hash12: BTreeMap<u32, String>,
    /// The newest first.
    hash22: Vec<(u32, String)>,
}

/// Hash of a callsign.
pub(crate) fn hash(call: &str, bits: u32) -> u32 {
    let mut characters = call.chars();
    let n = (0..CALL_LEN).fold(0u64, |n, _| {
        // other characters count as -1, as in the C version
        let place = characters.next().map_or(0, |c| HASH_CHARS.find(c).map_or(u64::MAX, |place| place as u64));
        n.wrapping_mul(HASH_CHARS.len() as u64).wrapping_add(place)
    });
    (HASH_MULTIPLIER.wrapping_mul(n) >> (u64::BITS - bits)) as u32
}

impl Callsigns {
    /// Makes an empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of callsigns in the table.
    pub fn len(&self) -> usize {
        self.hash22.len()
    }

    /// Is the table empty?
    pub fn is_empty(&self) -> bool {
        self.hash22.is_empty()
    }

    /// Remembers a callsign, which may stand in < >.
    pub fn add(&mut self, call: &str) {
        if call.starts_with(UNKNOWN_CALL) { return; }
        let call = call.strip_prefix('<').unwrap_or(call);
        let call = call.split('>').next().unwrap_or("").trim_end();
        if call.chars().count() < MIN_CALL_LEN || call.starts_with(' ') { return; }
        self.hash10.insert(hash(call, HASH10), call.into());
        self.hash12.insert(hash(call, HASH12), call.into());
        let hash22 = hash(call, HASH22);
        match self.hash22.iter_mut().find(|entry| entry.0 == hash22) {
            Some(entry) => entry.1 = call.into(),
            None => {
                self.hash22.insert(0, (hash22, call.into()));
                self.hash22.truncate(MAX_CALLS);
            }
        }
    }

    /// The callsign with a hash of 10, 12 or 22 bits, as `<CALL>`, or `<...>` if it is not known.
    pub fn find(&self, hash: u32, bits: u32) -> String {
        let call = match bits {
            HASH10 => self.hash10.get(&hash),
            HASH12 => self.hash12.get(&hash),
            HASH22 => self.hash22.iter().find(|entry| entry.0 == hash).map(|entry| &entry.1),
            _ => None,
        };
        call.map_or(UNKNOWN_CALL.into(), |call| format!("<{call}>"))
    }

    /// Reads a table made by `to_string()`. Replaces the 22-bit entries and adds to the others. Returns how many entries were
    /// read.
    pub fn load(&mut self, text: &str) -> usize {
        self.hash22.clear();
        text.lines().filter(|line| self.load_line(line).is_some()).count()
    }

    fn load_line(&mut self, line: &str) -> Option<()> {
        let mut words = line.split_whitespace();
        let (bits, hash) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);          // not so in the header
        let call: String = words.next()?.chars().take(WORD_LEN).collect();
        match bits {
            HASH22 if self.hash22.len() < MAX_CALLS => self.hash22.push((hash, call)),
            HASH10 if hash < 1 << HASH10 => { self.hash10.insert(hash, call); }
            HASH12 if hash < 1 << HASH12 => { self.hash12.insert(hash, call); }
            _ => return None,
        }
        Some(())
    }
}

impl fmt::Display for Callsigns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{HASH_FILE_HEADER}")?;
        for (hash, call) in &self.hash22 { writeln!(f, "{HASH22} {hash} {call}")?; }
        for (bits, table) in [(HASH10, &self.hash10), (HASH12, &self.hash12)] {
            for (hash, call) in table { writeln!(f, "{bits} {hash} {call}")?; }
        }
        Ok(())
    }
}
