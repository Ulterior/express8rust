// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The country of the station that sends a message.

use std::collections::HashMap;
use std::path::Path;
use std::{fs, io};

use crate::constants::*;
use crate::programs::from_latin1;

/// What is known about the country of a callsign.
#[derive(Clone, Debug, PartialEq)]
pub struct Country {
    /// Full name, as in cty.dat.
    pub name: String,
    /// Its main prefix.
    pub prefix: String,
    /// EU, AS, AF, NA, SA, OC or AN.
    pub continent: String,
    /// CQ zone.
    pub cq_zone: i32,
    /// ITU zone.
    pub itu_zone: i32,
    /// Degrees north.
    pub latitude: f64,
    /// Degrees east.
    pub longitude: f64,
    /// Local time in hours ahead of UTC.
    pub utc_offset: f64,
    /// Only the Worked All Europe award counts it as a country.
    pub wae_only: bool,
}

/// The countries of the file cty.dat, <https://www.country-files.com>
///
/// The search is that of WSJT-X and of <https://github.com/Ulterior/Callsign-lookup>: a callsign that the file lists by itself, or
/// else the longest prefix that fits.
#[derive(Clone, Debug)]
pub struct Countries {
    countries: Vec<Country>,
    /// By prefix, or = and a callsign: the number of the country, and marks for values that differ from it:
    /// (CQ zone) [ITU zone] <latitude/longitude> {continent} ~hours behind UTC~
    entries: HashMap<String, (usize, String)>,
}

/// The number at the start of a text.
fn number(text: &str) -> f64 {
    let end = text.find(|c| !CTY_NUMBER.contains(c)).unwrap_or(text.len());
    text[..end].parse().unwrap_or(0.0)
}

/// The number behind a mark.
fn marked(marks: &str, mark: char) -> Option<f64> {
    marks.split_once(mark).map(|(_, rest)| number(rest))
}

fn is_callsign(word: &str) -> bool {
    CTY_CALL_LEN.contains(&word.len()) && word.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase() || b == b'/')
        && word.bytes().any(|b| b.is_ascii_digit()) && word.bytes().any(|b| b.is_ascii_uppercase())
}

/// After a slash: does it say nothing about the country?
fn is_no_prefix(text: &str) -> bool {
    (text.len() == 1 && CTY_NO_PREFIX_LETTERS.contains(text)) || CTY_NO_PREFIX.contains(&text)
        || text.strip_prefix(CTY_LOW_POWER).is_some_and(|rest| rest.bytes().all(|b| b == b'P'))
}

/// The parts of a callsign that can tell the country, the likely one first: LY1H/P -> LY1H, KH6/LY1H -> KH6 LY1H. The second one is for the
/// case that the first is no prefix after all, as in W1MA/1MA.
fn country_parts(callsign: &str) -> Vec<&str> {
    match callsign.split_once('/') {
        None => vec![callsign],
        Some((left, right)) if is_no_prefix(right) => vec![left],
        Some((left, right)) => if right.len() >= left.len() { vec![left, right] } else { vec![right, left] },
    }
}

impl Countries {
    /// Reads the content of a cty.dat. None if it is something else.
    pub fn new(text: &str) -> Option<Self> {
        let (mut countries, mut entries) = (Vec::new(), HashMap::new());
        for part in text.split(CTY_COUNTRY_END) {
            let fields: Vec<&str> = part.split(CTY_FIELD_END).map(str::trim).collect();
            let &[name, cq, itu, continent, latitude, longitude, utc, prefix, prefixes, ..] = &fields[..] else { continue };
            for entry in prefixes.split(CTY_PREFIX_END).map(str::trim).filter(|entry| !entry.is_empty()) {
                let (key, marks) = entry.split_at(entry.find(CTY_MARKS).unwrap_or(entry.len()));
                entries.insert(key.to_string(), (countries.len(), marks.to_string()));
            }
            countries.push(Country {
                name: name.into(),
                prefix: prefix.trim_start_matches(CTY_WAE).into(),
                continent: continent.into(),
                cq_zone: number(cq) as i32,
                itu_zone: number(itu) as i32,
                latitude: number(latitude),
                longitude: 0.0 - number(longitude),
                utc_offset: 0.0 - number(utc),
                wae_only: prefix.starts_with(CTY_WAE),
            });
        }
        (!entries.is_empty()).then_some(Self { countries, entries })
    }

    /// Reads a cty.dat.
    pub fn read(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::new(&from_latin1(&fs::read(path)?)).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a cty.dat"))
    }

    fn by_prefix(&self, part: &str) -> Option<&(usize, String)> {
        let is_other = part.starts_with(CTY_GUANTANAMO) && !CTY_GUANTANAMO_LEN.contains(&part.len());
        let part = if is_other { CTY_GUANTANAMO_OTHERS } else { part };
        (1..=part.len()).rev().find_map(|length| self.entries.get(&part[..length]))
    }

    /// The country of a callsign in capital letters. None if it is in none, or unknown.
    pub fn find(&self, callsign: &str) -> Option<Country> {
        if !callsign.is_ascii() || callsign.len() > *CTY_CALL_LEN.end() || CTY_NOWHERE.iter().any(|end| callsign.ends_with(end)) { return None; }
        let whole = self.entries.get(&format!("{CTY_WHOLE}{callsign}"));
        let (country, marks) = whole.or_else(|| country_parts(callsign).iter().find_map(|part| self.by_prefix(part)))?;
        let mut country = self.countries[*country].clone();
        if let Some(cq) = marked(marks, '(') { country.cq_zone = cq as i32; }
        if let Some(itu) = marked(marks, '[') { country.itu_zone = itu as i32; }
        if let Some(latitude) = marked(marks, '<') { country.latitude = latitude; }
        if let Some(longitude) = marked(marks, '/') { country.longitude = 0.0 - longitude; }
        if let Some(utc) = marked(marks, '~') { country.utc_offset = 0.0 - utc; }
        if let Some((_, rest)) = marks.split_once('{') { country.continent = rest.chars().take(CTY_CONTINENT_LEN).collect(); }
        Some(country)
    }

    /// The callsign of the station that sends a message, without < and >. None if it is unknown. It is the second one of a
    /// message, or the first after CQ.
    pub fn sender_of(message: &str) -> Option<&str> {
        let unknown = UNKNOWN_CALL.trim_matches(['<', '>']);
        let mut words: Vec<&str> = message.split(' ').map(|word| word.trim_matches(['<', '>'])).filter(|word| !word.is_empty()).collect();
        words.resize(words.len() + 4, "");
        let sender = if words[1] == WORD_RR73_NEXT { words[3] } // K1ABC RR73; W9XYZ <KH1/KH7Z> -08: one station answers two
        else {
            let words = &words[(words[0] == WORD_TU) as usize..];
            let is_call = |word: &str| word == unknown || is_callsign(word);
            match words[0] {
                WORD_CQ => if is_call(words[1]) { words[1] } else { words[2] },
                word if [WORD_DE, WORD_QRZ].contains(&word) || is_call(word) => words[1],
                _ => "",
            }
        };
        is_callsign(sender).then_some(sender)
    }
}
