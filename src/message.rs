// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! From the text of a message to its 77 bits and back, after packjt77 of WSJT-X.

use crate::callsigns::{Callsigns, hash};
use crate::constants::*;
use crate::demodulator::Apriori;
use crate::ldpc_code::Message;

// ---- words ---------------------------------------------------------------------------------
//
// Messages are cleaned first: a word consists of single-byte characters, so that it can be cut at any place.

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}
fn is_letter(c: u8) -> bool {
    c.is_ascii_uppercase()
}
fn all(text: &str, kind: impl Fn(u8) -> bool) -> bool {
    text.bytes().all(kind)
}
fn is_hashed(word: &str) -> bool {
    word.starts_with('<')
}
/// A callsign in < >, with at least 3 characters.
fn is_hashed_call(word: &str) -> bool {
    is_hashed(word) && word.find('>').is_some_and(|end| end >= HASHED_MIN_LEN - 1)
}
fn starts_with_grid(word: &str) -> bool {
    matches!(word.as_bytes(), [b'A'..=GRID_FIELD_LAST, b'A'..=GRID_FIELD_LAST, b'0'..=b'9', b'0'..=b'9', ..])
}
fn is_token(word: &str) -> bool {
    matches!(word, WORD_DE | WORD_QRZ | WORD_CQ)
}
/// A whole number, with or without a sign.
fn integer(word: &str) -> Option<i64> {
    word.parse().ok()
}
/// A whole number of so many digits, without a sign.
fn number(word: &str, digits: std::ops::RangeInclusive<usize>) -> Option<i32> {
    if digits.contains(&word.len()) && all(word, is_digit) { word.parse().ok() } else { None }
}
fn in_brackets(word: &str) -> &str {
    &word[1..word.find('>').unwrap_or(1).max(1)]
}
fn report(db: i32) -> String {
    format!("{}{:02}", if db < 0 { '-' } else { '+' }, db.abs())
}
fn letter(n: u32) -> char {
    (b'A' + n as u8) as char
}
fn cut(text: &str, length: usize) -> &str {
    &text[..text.len().min(length)]
}

// ---- bits ----------------------------------------------------------------------------------

/// Appends fields to a message.
#[derive(Default)]
struct Writer {
    bits: Message,
    count: usize,
}

impl Writer {
    fn put(mut self, width: usize, value: impl Into<i128>) -> Self {
        self.bits = self.bits << width | (value.into() as u128 & ((1 << width) - 1));
        self.count += width;
        self
    }
    fn flag(self, value: bool) -> Self {
        self.put(1, value as u8)
    }
    /// Ends a message of a type with n3, which is i3 = 0.
    fn n3(self, n3: u32) -> Option<Message> {
        let gap = N3_BIT - self.count;
        Some(self.put(gap, 0).put(TYPE_BITS, n3).put(TYPE_BITS, I3_N3).bits)
    }
    fn i3(self, i3: u32) -> Option<Message> {
        let gap = I3_BIT - self.count;
        Some(self.put(gap, 0).put(TYPE_BITS, i3).bits)
    }
}

/// Takes fields from a message, one after the other.
struct Reader {
    bits: Message,
    left: usize,
}

impl Reader {
    fn new(bits: Message) -> Self {
        Self { bits, left: MSG_BITS }
    }
    fn get_long(&mut self, width: usize) -> u128 {
        self.left -= width;
        self.bits >> self.left & ((1 << width) - 1)
    }
    fn get(&mut self, width: usize) -> u32 {
        self.get_long(width) as u32
    }
    fn number(&mut self, width: usize) -> i32 {
        self.get_long(width) as i32
    }
    fn flag(&mut self) -> bool {
        self.get(1) != 0
    }
}

fn i3(bits: Message) -> u32 {
    (bits & TYPE_MASK) as u32
}
fn n3(bits: Message) -> u32 {
    (bits >> TYPE_BITS & TYPE_MASK) as u32
}
/// Is it a free text or telemetry? Any random bits are one.
pub fn is_free_text(bits: Message) -> bool {
    i3(bits) == I3_N3 && matches!(n3(bits), N3_FREE_TEXT | N3_TELEMETRY)
}

/// Is it of a kind that stations hardly send, but random bits often are? In a standard message /R at a callsign, /P at both, or R
/// with a locator; the contest messages; and a callsign of the greatest length.
pub fn is_rare(bits: Message) -> bool {
    let field = |from: usize, width: usize| bits >> (MSG_BITS - from - width) & ((1 << width) - 1);
    let (first, second) = (field(SUFFIX_1_BIT, 1) != 0, field(SUFFIX_2_BIT, 1) != 0);
    let is_roger_grid = field(ROGER_BIT, 1) != 0 && field(GRID4_BIT, GRID4_BITS) <= MAX_GRID4 as u128;
    match (i3(bits), n3(bits)) {
        (I3_N3, n3) => matches!(n3, N3_FIELD_DAY | N3_FIELD_DAY_2 | N3_WSPR),
        (I3_RTTY | I3_EU_VHF, _) => true,
        (I3_NONSTANDARD, _) => {                              // the callsign follows a hash; blanks can be on either side of it
            let call = field(HASH12 as usize, CALL58_BITS);
            call >= CALL58_LONG && !call.is_multiple_of(HASH_CHARS.len() as u128)
        }
        (I3_STANDARD, _) => first || second || is_roger_grid,
        _ => first && second || is_roger_grid,
    }
}

// ---- callsigns -----------------------------------------------------------------------------

/// The base callsign of a possibly compound one, if it is a valid callsign.
fn base_call(word: &str) -> Option<&str> {
    if word.is_empty() || word.len() > CALL_LEN || word.contains(['.', '+', '-', '?']) { return None; }
    let call = match word.split_once('/') {
        None if word.len() > BASE_CALL_LEN => return None,
        Some((before, after)) if before.len().max(after.len()) > BASE_CALL_LEN => return None,
        None | Some(("", _) | (_, "")) => word,
        Some((before, after)) => if before.len() <= after.len() { after } else { before },
    };
    // a letter among the first two, a digit second or third, then 1 to 3 letters
    let c = call.as_bytes();
    if c.len() < MIN_CALL_LEN || !(is_letter(c[0]) || is_letter(c[1])) || (c[0] == b'Q' && call != PLACEHOLDER_CALL) { return None; }
    let area = [CALL_AREA_MAX, CALL_AREA_MIN].into_iter().find(|place| is_digit(c[place - 1]))?;
    let suffix = &call[area..];
    ((1..=CALL_SUFFIX_MAX).contains(&suffix.len()) && all(suffix, is_letter)).then_some(call)
}

fn is_call(word: &str) -> bool {
    base_call(word).is_some()
}

/// Where the area digit is, if the callsign fits the 28-bit form (counted from 1).
fn standard_area(call: &str) -> Option<usize> {
    let area = call.bytes().rposition(is_digit)? + 1;
    let (prefix, suffix) = (&call[..area - 1], &call[area..]);
    let digits = prefix.bytes().filter(|c| is_digit(*c)).count();
    let letters = suffix.bytes().filter(|c| is_letter(*c)).count();
    ((CALL_AREA_MIN..=CALL_AREA_MAX).contains(&area) && prefix.bytes().any(is_letter) && digits < area - 1 && letters <= CALL_SUFFIX_MAX).then_some(area)
}

/// The number whose digits are the places of the characters in the alphabets. The last alphabet serves the rest.
fn pack_places(text: &str, alphabets: &[&str]) -> u32 {
    text.chars().enumerate().fold(0, |n, (i, c)| {
        let alphabet = alphabets[i.min(alphabets.len() - 1)];
        n*alphabet.len() as u32 + alphabet.find(c).unwrap_or(0) as u32
    })
}
fn unpack_places(mut n: u32, length: usize, alphabets: &[&str]) -> String {
    let mut text = vec![b' '; length];
    for i in (0..length).rev() {
        let alphabet = alphabets[i.min(alphabets.len() - 1)].as_bytes();
        text[i] = alphabet[n as usize%alphabet.len()];
        n /= alphabet.len() as u32;
    }
    String::from_utf8_lossy(&text).trim().into()
}

/// A callsign, <callsign>, CQ, DE, QRZ or CQ_ with a modifier as a 28-bit number.
fn pack_call(word: &str, calls: &mut Callsigns) -> u32 {
    match word {
        WORD_DE => return TOKEN_DE,
        WORD_QRZ => return TOKEN_QRZ,
        WORD_CQ => return TOKEN_CQ,
        _ => {}
    }
    if let Some(what) = word.strip_prefix(WORD_CQ_MOD) {
        if let Some(n) = number(what, CQ_NUM_DIGITS..=CQ_NUM_DIGITS) { return TOKEN_CQ_NUM + n as u32; }
        if (1..=CQ_ABC_LEN).contains(&what.len()) && all(what, is_letter) {
            return TOKEN_CQ_ABC + pack_places(&format!("{what:>CQ_ABC_LEN$}"), &[CALL_CHARS_4]);
        }
    }
    calls.add(word);
    if is_hashed(word) { return TOKENS + hash(in_brackets(word), HASH22); }
    let Some(area) = standard_area(word) else { return TOKENS + hash(word, HASH22) };
    let six = format!("{}{word:<BASE_CALL_LEN$}", if area == CALL_AREA_MIN { " " } else { "" });
    TOKENS + HASHES + pack_places(cut(&six, BASE_CALL_LEN), &CALL_ALPHABETS)
}

/// The reverse; None if the number stands for no callsign.
fn unpack_call(n: u32, calls: &Callsigns) -> Option<String> {
    let whole = |call: String| if call.contains(' ') { None } else { Some(call) };
    match n {
        TOKEN_DE => Some(WORD_DE.into()),
        TOKEN_QRZ => Some(WORD_QRZ.into()),
        TOKEN_CQ => Some(WORD_CQ.into()),
        TOKEN_CQ_NUM..=TOKEN_CQ_NUM_LAST => Some(format!("{WORD_CQ_MOD}{:0CQ_NUM_DIGITS$}", n - TOKEN_CQ_NUM)),
        TOKEN_CQ_ABC..=TOKEN_CQ_ABC_LAST => {
            whole(unpack_places(n - TOKEN_CQ_ABC, CQ_ABC_LEN, &[CALL_CHARS_4])).map(|what| format!("{WORD_CQ_MOD}{what}"))
        },
        _ if n < TOKENS + HASHES => Some(calls.find(n.wrapping_sub(TOKENS), HASH22)),
        _ => whole(unpack_places(n - TOKENS - HASHES, BASE_CALL_LEN, &CALL_ALPHABETS)),
    }
}

// ---- locators ------------------------------------------------------------------------------

pub fn pack_grid4(grid: &str) -> u32 {
    let g = grid.as_bytes();
    let (field, square) = (|i: usize| (g[i] - b'A') as u32, |i: usize| (g[i] - b'0') as u32);
    ((field(0)*GRID_FIELDS + field(1))*DIGIT_BASE + square(2))*DIGIT_BASE + square(3)
}
fn pack_grid6(grid: &str) -> u32 {
    let g = grid.as_bytes();
    (pack_grid4(grid)*SUBSQUARES + (g[4] - b'A') as u32)*SUBSQUARES + (g[5] - b'A') as u32
}
fn unpack_grid4(n: u32) -> Option<String> {
    let (fields, square) = (n/(DIGIT_BASE*DIGIT_BASE), n%(DIGIT_BASE*DIGIT_BASE));
    (fields < GRID_FIELDS*GRID_FIELDS).then(|| format!("{}{}{square:02}", letter(fields/GRID_FIELDS), letter(fields%GRID_FIELDS)))
}
/// size: SUBSQUARES, or SUBSQUARES_OPT if the last two letters can be missing
fn unpack_grid6(n: u32, size: u32) -> Option<String> {
    let grid = unpack_grid4(n/(size*size))?;
    let (a, b) = (n/size%size, n%size);
    Some(if (a, b) == (SUBSQUARES, SUBSQUARES) { grid } else { format!("{grid}{}{}", letter(a), letter(b)) })
}

// ---- free text -----------------------------------------------------------------------------

fn pack_text(text: &str) -> Option<Message> {
    let base = FREE_TEXT_CHARS.len() as i128;
    let place = |c: char| FREE_TEXT_CHARS.find(c).unwrap_or(0) as i128;
    let text = cut(text, FREE_TEXT_LEN).trim_end();
    Writer::default().put(N3_BIT, text.chars().fold(0, |n, c| n*base + place(c))).n3(N3_FREE_TEXT)
}
fn unpack_text(bits: Message) -> Option<String> {
    let (alphabet, mut n) = (FREE_TEXT_CHARS.as_bytes(), Reader::new(bits).get_long(N3_BIT));
    let mut text = [b' '; FREE_TEXT_LEN];
    for c in text.iter_mut().rev() {
        *c = alphabet[(n%alphabet.len() as u128) as usize];
        n /= alphabet.len() as u128;
    }
    let text = String::from_utf8_lossy(&text).trim().to_string();
    (!text.is_empty()).then_some(text)
}

// ---- packing, one function per type of message ---------------------------------------------
// Each returns the bits, or None if the words do not have its form.

/// K1ABC RR73; W9XYZ <KH1/KH7Z> -08
fn pack_dxpedition(w: &[&str], calls: &mut Callsigns) -> Option<Message> {
    let &[a, WORD_RR73_NEXT, b, hashed, end] = w else { return None };
    if !is_hashed(hashed) || !hashed.contains('>') || !is_call(a) || !is_call(b) { return None; }
    let n = (integer(end)?.saturating_add(DXP_REPORT_OFFSET as i64)/2).clamp(0, DXP_REPORT_MAX as i64);
    let bits = Writer::default().put(CALL_BITS, pack_call(a, calls)).put(CALL_BITS, pack_call(b, calls));
    calls.add(hashed);
    bits.put(HASH10 as usize, hash(in_brackets(hashed), HASH10)).put(DXP_REPORT_BITS, n).n3(N3_DXPEDITION)
}

/// W9XYZ K1ABC R 17B EMA
fn pack_field_day(w: &[&str], calls: &mut Callsigns) -> Option<Message> {
    let (a, b, roger, entry, section) = match *w {
        [a, b, WORD_R, entry, section] => (a, b, true, entry, section),
        [a, b, entry, section] if entry != WORD_R => (a, b, false, entry, section),
        _ => return None,
    };
    let section = SECTIONS.split(' ').position(|name| name == section)? + 1;
    let kind = entry.bytes().last().filter(|c| (b'A'..=FD_CLASS_LAST).contains(c))?;
    let tx = number(&entry[..entry.len() - 1], 1..=FD_TX_DIGITS).filter(|tx| (1..=FD_TX_MAX).contains(tx))?;
    if !is_call(a) || !is_call(b) { return None; }
    let many = tx > FD_TX_PER_TYPE;
    Writer::default().put(CALL_BITS, pack_call(a, calls)).put(CALL_BITS, pack_call(b, calls)).flag(roger)
        .put(FD_TX_BITS, tx - 1 - if many { FD_TX_PER_TYPE } else { 0 }).put(FD_CLASS_BITS, kind - b'A')
        .put(FD_SECTION_BITS, section as u32).n3(if many { N3_FIELD_DAY_2 } else { N3_FIELD_DAY })
}

/// 123456789ABCDEF012
fn pack_telemetry(text: &str) -> Option<Message> {
    if text.is_empty() || text.len() > TELEMETRY_DIGITS || !all(text, |c| is_digit(c) || (b'A'..=b'F').contains(&c)) { return None; }
    let digits = format!("{text:0>width$}", width = TELEMETRY_DIGITS);
    let mut bits = Writer::default();
    for (i, width) in TELEMETRY_BITS.into_iter().enumerate() {
        let group = u32::from_str_radix(&digits[i*TELEMETRY_GROUP..][..TELEMETRY_GROUP], HEX_BASE).ok()?;
        if group >= 1 << width { return None; }
        bits = bits.put(width, group);
    }
    bits.n3(N3_TELEMETRY)
}

/// K1ABC FN42 37, PJ4/K1ABC 37 or K1ABC/VE3 37
fn pack_wspr(w: &[&str], calls: &mut Callsigns) -> Option<Message> {
    let dbm = |word: &str| Some((WSPR_DBM_SCALE*number(word, 1..=WSPR_DBM_LEN)?.min(WSPR_DBM_MAX) as f64 + 0.5) as i32);
    match *w {
        [call, grid, power] => {
            let power = dbm(power)?;
            if !(MIN_CALL_LEN..=BASE_CALL_LEN).contains(&call.len()) || grid.len() != GRID4_LEN || !starts_with_grid(grid) { return None; }
            Writer::default().put(CALL_BITS, pack_call(call, calls)).put(GRID4_BITS, pack_grid4(grid)).put(WSPR_DBM_BITS, power).n3(N3_WSPR)
        }
        [compound, power] => {
            let power = dbm(power)?;
            let is_alnum = |text: &str| !text.is_empty() && all(text, |c| is_digit(c) || is_letter(c));
            let (before, after) = compound.split_once('/').filter(|(before, after)| is_alnum(before) && is_alnum(after))?;
            if !(WSPR_CALL_MIN..=WSPR_CALL_MAX).contains(&compound.len()) { return None; }
            let call = base_call(compound)?;
            if after.len() == WSPR_AFFIX_LEN && !after.ends_with(|c: char| c.is_ascii_digit()) { return None; }
            let affix = match (before.len(), after.len()) {
                (..=WSPR_AFFIX_LEN, _) => pack_places(before, &[CALL_CHARS_2]),
                (_, ..=WSPR_SUFFIX_2_LEN) => WSPR_PREFIXES + pack_places(after, &[CALL_CHARS_2]),
                (_, WSPR_AFFIX_LEN) => WSPR_PREFIXES + pack_places(after, &[CALL_CHARS_2, CALL_CHARS_2, CALL_CHARS_3]),
                _ => return None,
            };
            Writer::default().put(CALL_BITS, pack_call(call, calls)).put(WSPR_PREFIX_BITS, affix).put(WSPR_DBM_BITS, power).flag(true).n3(N3_WSPR)
        }
        _ => None,
    }
}

fn has_affix(word: &str, affix: &str) -> bool {
    word.len() >= MIN_CALL_LEN + affix.len() && word.ends_with(affix)
}

/// CQ K1ABC FN42, K1ABC W9XYZ R-09, K1ABC/P <PJ4/W9XYZ> RR73 and so on
fn pack_standard(w: &[&str], calls: &mut Callsigns) -> Option<Message> {
    let (a, b, separate_roger, last) = match *w {
        [a, b] => (a, b, false, ""),
        [a, b, last] => (a, b, false, last),
        [a, b, WORD_R, last] => (a, b, true, last),
        _ => return None,
    };
    let token = is_token(a) || a.starts_with(WORD_CQ_MOD);
    if !(token || is_hashed_call(a) || is_call(a)) || !(is_hashed_call(b) || is_call(b)) { return None; }
    if (is_hashed(a) && b.contains('/')) || (is_hashed(b) && a.contains('/')) { return None; }
    let (roger, end) = if w.len() == 2 {
        if b.contains('/') { return None; }
        (false, (MAX_GRID4 + REPORT_BLANK) as i64)
    } else if starts_with_grid(last) {                        // RR73 is sent as a locator, too
        (separate_roger, pack_grid4(last) as i64)
    } else if let Some(number) = Some(last.strip_prefix(WORD_R).unwrap_or(last)).filter(|n| n.starts_with(['+', '-'])) {
        let db = integer(number)?;
        let db = if (REPORT_WRAP_MIN as i64..=REPORT_WRAP_MAX as i64).contains(&db) { db + REPORT_WRAP as i64 } else { db };
        (last.starts_with(WORD_R), db.wrapping_add((MAX_GRID4 + REPORT_OFFSET) as i64))
    } else {
        let end = match last { WORD_RRR => REPORT_RRR, WORD_73 => REPORT_73, _ => return None };
        (false, (MAX_GRID4 + end) as i64)
    };
    let portable = has_affix(a, SUFFIX_P) || has_affix(b, SUFFIX_P);
    let mut bits = Writer::default();
    for (i, word) in [a, b].into_iter().enumerate() {
        let call = if (token && i == 0) || is_hashed(word) { word } else { base_call(word)? };
        bits = bits.put(CALL_BITS, pack_call(call, calls)).flag(has_affix(word, SUFFIX_P) || has_affix(word, SUFFIX_R));
    }
    bits.flag(roger).put(GRID4_BITS, end).i3(if portable { I3_STANDARD_P } else { I3_STANDARD })
}

/// TU; W9XYZ K1ABC R 579 MA or W9XYZ G8ABC 559 0013
fn pack_rtty(words: &[&str], calls: &mut Callsigns) -> Option<Message> {
    let (thanks, w) = match words {
        [WORD_TU, rest @ ..] => (true, rest),
        _ => (false, words),
    };
    let (a, b, roger, rst, exchange) = match *w {
        [a, b, WORD_R, rst, exchange] => (a, b, true, rst, exchange),
        [a, b, rst, exchange] if rst != WORD_R => (a, b, false, rst, exchange),
        _ => return None,
    };
    if !is_call(a) || !is_call(b) || !matches!(rst.as_bytes(), [b'5', b'2'..=b'9', b'9']) { return None; }
    let end = match state_number(exchange) {
        Some(state) => (RTTY_STATE_BASE + state) as i64,
        None => integer(exchange).filter(|serial| *serial > 0)?,
    };
    let report = ((number(rst, RTTY_REPORT_LEN..=RTTY_REPORT_LEN)? - RTTY_REPORT_BASE)/RTTY_REPORT_STEP).clamp(0, RTTY_REPORT_MAX);
    Writer::default().flag(thanks).put(CALL_BITS, pack_call(a, calls)).put(CALL_BITS, pack_call(b, calls)).flag(roger)
        .put(RTTY_REPORT_BITS, report).put(RTTY_EXCH_BITS, end).i3(I3_RTTY)
}

/// The number of a state, from 1 on. After the states come X01 to X99.
fn state_number(name: &str) -> Option<i32> {
    let states = STATES.split(' ').count() as i32;
    let other = || name.strip_prefix(RTTY_OTHER_PREFIX).and_then(|n| number(n, RTTY_OTHER_DIGITS..=RTTY_OTHER_DIGITS)).filter(|n| *n > 0).map(|n| states + n);
    STATES.split(' ').position(|state| state == name).map(|n| n as i32 + 1).or_else(other)
}
fn state_name(n: i32) -> Option<String> {
    let states = STATES.split(' ').count() as i32;
    match n - states {
        1..=RTTY_OTHER_MAX => Some(format!("{RTTY_OTHER_PREFIX}{:0RTTY_OTHER_DIGITS$}", n - states)),
        _ => STATES.split(' ').nth(usize::try_from(n - 1).ok()?).map(String::from),
    }
}

/// CQ PJ4/K1ABC, <W9XYZ> PJ4/K1ABC RRR or PJ4/K1ABC <W9XYZ> 73
fn pack_nonstandard(w: &[&str], calls: &mut Callsigns) -> Option<Message> {
    let (a, b, end) = match *w {
        [a, b] => (a, b, String::new()),
        [a, b, end] => (a, b, format!(" {end}")),
        _ => return None,
    };
    let cq = a == WORD_CQ;
    if cq && (w.len() > 2 || b.len() < NONSTD_CQ_MIN) || !cq && !is_hashed(a) && !is_hashed(b) { return None; }
    let end = NONSTD_ENDS.iter().position(|text| *text == end)?;
    let bare = |word| if is_hashed(word) && word.len() > 1 { &word[1..word.len() - 1] } else { word };
    if [a, b].into_iter().all(|word| base_call(bare(word)) == Some(bare(word))) { return None; }
    let flip = !cq && !is_hashed(a);
    let (full, other) = if flip { (bare(a), b) } else { (bare(b), a) };
    if full.is_empty() || full.len() > CALL_LEN || !full.chars().all(|c| c != ' ' && HASH_CHARS.contains(c)) { return None; }
    let n = full.chars().fold(0u64, |n, c| n*HASH_CHARS.len() as u64 + HASH_CHARS.find(c).unwrap_or(0) as u64);
    calls.add(if cq { b } else { other });
    Writer::default().put(HASH12 as usize, if cq { 0 } else { hash(in_brackets(other), HASH12) }).put(CALL58_BITS, n).flag(flip)
        .put(NONSTD_REPORT_BITS, end as u32).flag(cq).i3(I3_NONSTANDARD)
}

/// <PA3XYZ> <G4ABC/P> R 590003 IO91NP
fn pack_eu_vhf(w: &[&str], calls: &mut Callsigns) -> Option<Message> {
    let (a, b, roger, exchange, grid) = match *w {
        [a, b, WORD_R, exchange, grid] => (a, b, true, exchange, grid),
        [a, b, exchange, grid] if exchange != WORD_R => (a, b, false, exchange, grid),
        _ => return None,
    };
    let is_grid6 = grid.len() == GRID6_LEN && starts_with_grid(grid) && all(&grid[GRID4_LEN..], |c| (b'A'..=GRID_SUBSQUARE_LAST).contains(&c));
    if !is_hashed(a) || !is_hashed(b) || !is_grid6 { return None; }
    let exchange = integer(exchange).filter(|n| (VHF_EXCH_MIN as i64..=VHF_EXCH_MAX as i64).contains(n))? as i32;
    calls.add(b);
    calls.add(a);                                             // last: it is the one with the short hash
    Writer::default().put(HASH12 as usize, hash(in_brackets(a), HASH12)).put(HASH22 as usize, hash(in_brackets(b), HASH22)).flag(roger)
        .put(VHF_REPORT_BITS, exchange/VHF_EXCH_DIV - VHF_REPORT_BASE).put(VHF_SERIAL_BITS, (exchange%VHF_EXCH_DIV).min(VHF_SERIAL_MAX))
        .put(GRID6_BITS, pack_grid6(grid)).i3(I3_EU_VHF)
}

/// The text as it is sent: in capitals, with single spaces. Others than ASCII become a 0, which FT8 cannot
/// send either.
fn clean(message: &str) -> String {
    let words: Vec<&str> = message.split(' ').filter(|word| !word.is_empty()).collect();
    words.join(" ").to_uppercase().chars().map(|c| if c.is_ascii() { c } else { '\0' }).collect()
}

/// The 77 bits of a message. Text that has no other form becomes free text of 13 characters. Callsigns in it are added to
/// calls.
pub fn pack(message: &str, calls: &mut Callsigns) -> Message {
    let clean = clean(message);
    let text = cut(&clean, MSG_LEN).trim_end_matches(' ');
    let mut w: Vec<&str> = text.split(' ').filter(|word| !word.is_empty()).map(|word| cut(word, WORD_LEN)).collect();
    let special = w.first().is_some_and(|word| is_token(word));
    let cq = format!("{WORD_CQ_MOD}{}", w.get(1).unwrap_or(&""));
    if w.len() >= 3 && w[0] == WORD_CQ && is_call(w[2]) {
        w.remove(0);
        w[0] = cut(&cq, WORD_LEN);
    }
    let first = if special { None } else {
        pack_dxpedition(&w, calls).or_else(|| pack_field_day(&w, calls)).or_else(|| pack_telemetry(text))
    };
    first.or_else(|| pack_wspr(&w, calls)).or_else(|| pack_standard(&w, calls)).or_else(|| pack_rtty(&w, calls))
        .or_else(|| pack_nonstandard(&w, calls)).or_else(|| pack_eu_vhf(&w, calls)).or_else(|| pack_text(text)).unwrap_or(0)
}

/// The 77 bits of a message, if FT8 can send it exactly. If not, gives what a receiver would show.
pub fn pack_exactly(message: &str) -> Result<Message, Option<String>> {
    let mut calls = Callsigns::new();
    let text = clean(message);
    let bits = pack(&text, &mut calls);
    let sent = unpack(bits, &calls, "", "").map(|(sent, _)| sent);
    if (1..=MSG_LEN).contains(&text.len()) && sent.as_ref() == Some(&text) { Ok(bits) } else { Err(sent) }
}

// ---- unpacking -----------------------------------------------------------------------------

/// The text of 77 received bits, and the callsigns that it has in full, or None if they are no valid message. Hashed ones are
/// looked up in calls. my_call and his_call can be empty.
pub fn unpack(bits: Message, calls: &Callsigns, my_call: &str, his_call: &str) -> Option<(String, Vec<String>)> {
    let mut heard = Vec::new();
    let r = Reader::new(bits);
    let text = match (i3(bits), n3(bits)) {
        (I3_N3, N3_FREE_TEXT) => unpack_text(bits),
        (I3_N3, N3_DXPEDITION) => unpack_dxpedition(r, calls, his_call),
        (I3_N3, N3_FIELD_DAY) => unpack_field_day(r, calls, 1),
        (I3_N3, N3_FIELD_DAY_2) => unpack_field_day(r, calls, 1 + FD_TX_PER_TYPE),
        (I3_N3, N3_TELEMETRY) => Some(unpack_telemetry(r)),
        (I3_N3, N3_WSPR) => unpack_wspr(bits, r, calls, &mut heard),
        (I3_STANDARD, _) => unpack_standard(r, calls, my_call, SUFFIX_R, &mut heard),
        (I3_STANDARD_P, _) => unpack_standard(r, calls, my_call, SUFFIX_P, &mut heard),
        (I3_RTTY, _) => unpack_rtty(r, calls),
        (I3_NONSTANDARD, _) => Some(unpack_nonstandard(r, calls, my_call, his_call, &mut heard)),
        (I3_EU_VHF, _) => unpack_eu_vhf(r, calls, my_call),
        _ => None,
    }?;
    if text.starts_with(BAD_CQ) { return None; }
    Some((cut(&text, MSG_LEN).trim_end().into(), heard))
}

fn is_hash_of(call: &str, n: u32, bits: u32) -> bool {
    call.len() >= MIN_CALL_LEN && n == hash(call, bits)
}

/// Two callsigns, but not CQ, DE or QRZ.
fn unpack_two_calls(r: &mut Reader, calls: &Callsigns) -> Option<String> {
    let (a, b) = (unpack_call(r.get(CALL_BITS), calls), unpack_call(r.get(CALL_BITS), calls));
    let (a, b) = (a?, b?);
    (!is_token(&a) && !is_token(&b)).then(|| format!("{a} {b}"))
}

fn unpack_dxpedition(mut r: Reader, calls: &Callsigns, his_call: &str) -> Option<String> {
    let both = unpack_two_calls(&mut r, calls)?;
    let (a, b) = both.split_once(' ')?;
    let (n, db) = (r.get(HASH10 as usize), 2*r.number(DXP_REPORT_BITS) - DXP_REPORT_OFFSET);
    let hashed = if is_hash_of(his_call, n, HASH10) { format!("<{his_call}>") } else { calls.find(n, HASH10) };
    Some(format!("{a} {WORD_RR73_NEXT} {b} {hashed} {}", report(db)))
}

fn unpack_field_day(mut r: Reader, calls: &Callsigns, least_tx: i32) -> Option<String> {
    let both = unpack_two_calls(&mut r, calls)?;
    let roger = if r.flag() { WORD_R_SP } else { "" };
    let (tx, kind) = (r.number(FD_TX_BITS) + least_tx, letter(r.get(FD_CLASS_BITS)));
    let section = SECTIONS.split(' ').nth((r.get(FD_SECTION_BITS) as usize).checked_sub(1)?)?;
    Some(format!("{both} {roger}{tx}{kind} {section}"))
}

fn unpack_telemetry(mut r: Reader) -> String {
    let digits: String = TELEMETRY_BITS.into_iter().map(|width| format!("{:06X}", r.get(width))).collect();
    digits.trim_start_matches('0').into()
}

fn unpack_wspr(bits: Message, mut r: Reader, calls: &Callsigns, heard: &mut Vec<String>) -> Option<String> {
    let kind = |at: usize| bits >> (MSG_BITS - 1 - at) & 1 != 0;
    let power = |r: &mut Reader| (r.get(WSPR_DBM_BITS) as f64/WSPR_DBM_SCALE + 0.5) as u32;
    match (kind(WSPR_KIND_BIT), kind(WSPR_KIND_BIT + 1)) {
        (true, false) => {                                    // <PJ4/K1ABC> FK52UD
            let hashed = calls.find(r.get(HASH22 as usize), HASH22);
            Some(format!("{hashed} {}", unpack_grid6(r.get(GRID6_BITS), SUBSQUARES_OPT)?))
        }
        (false, false) => {                                   // K1ABC FN42 37
            let (call, grid) = (unpack_call(r.get(CALL_BITS), calls)?, unpack_grid4(r.get(GRID4_BITS))?);
            heard.push(call.clone());
            Some(format!("{call} {grid} {}", power(&mut r)))
        }
        _ => {                                                // PJ4/K1ABC 37 or K1ABC/VE3 37
            let (call, affix) = (unpack_call(r.get(CALL_BITS), calls)?, r.get(WSPR_PREFIX_BITS));
            let text = |mut n: u32, least: usize| {
                let mut text = String::new();
                while n > 0 || text.len() < least {
                    text.insert(0, CALL_CHARS_2.as_bytes()[(n%ALNUM_BASE) as usize] as char);
                    n /= ALNUM_BASE;
                }
                text
            };
            let full = match affix.checked_sub(WSPR_PREFIXES) {
                None => format!("{}/{call}", text(affix, 1)),
                Some(n) if n < ALNUM_BASE*ALNUM_BASE => format!("{call}/{}", text(n, 1)),
                Some(n) if n < ALNUM_BASE*ALNUM_BASE*DIGIT_BASE => format!("{call}/{}{}", text(n/DIGIT_BASE, WSPR_SUFFIX_2_LEN), n%DIGIT_BASE),
                _ => return None,
            };
            heard.push(full.clone());
            Some(format!("{full} {}", power(&mut r)))
        }
    }
}

fn unpack_standard(mut r: Reader, calls: &Callsigns, my_call: &str, affix: &str, heard: &mut Vec<String>) -> Option<String> {
    let mut words = Vec::new();
    for i in 0..2 {
        let (n, has_affix) = (r.get(CALL_BITS), r.flag());
        if i > 0 && n < TOKENS { return None; }               // CQ, DE or QRZ where the sender should be
        let is_mine = i == 0 && is_hash_of(my_call, n.wrapping_sub(TOKENS), HASH22);
        let mut call = if is_mine { format!("<{my_call}>") } else { unpack_call(n, calls)? };
        if let Some(what) = call.strip_prefix(WORD_CQ_MOD).filter(|_| i == 0) { call = format!("{WORD_CQ_SP}{what}"); }
        if !is_hashed(&call) && call != WORD_DE && call != WORD_CQ && !call.starts_with(WORD_CQ_SP) {
            if has_affix { call += affix; }
            heard.push(call.clone());
        }
        words.push(call);
    }
    let (roger, cq) = (r.flag(), words[0] == WORD_CQ || words[0].starts_with(WORD_CQ_SP));
    let end = r.number(GRID4_BITS);
    if end <= MAX_GRID4 {
        let grid = unpack_grid4(end as u32)?;
        if cq && roger { return None; }
        words.push(if roger { format!("{WORD_R_SP}{grid}") } else { grid });
        return Some(words.join(" "));
    }
    let end = end - MAX_GRID4;
    if cq && end >= REPORT_RRR { return None; }
    match end {
        REPORT_BLANK => {}
        REPORT_RRR => words.push(WORD_RRR.into()),
        REPORT_RR73 => words.push(WORD_RR73.into()),
        REPORT_73 => words.push(WORD_73.into()),
        _ => {
            let db = end - REPORT_OFFSET;
            let db = if db > REPORT_MAX { db - REPORT_WRAP } else { db };
            words.push(format!("{}{}", if roger { WORD_R } else { "" }, report(db)));
        }
    }
    Some(words.join(" "))
}

fn unpack_rtty(mut r: Reader, calls: &Callsigns) -> Option<String> {
    let thanks = if r.flag() { WORD_TU_SP } else { "" };
    let (a, sender) = (unpack_call(r.get(CALL_BITS), calls), r.get(CALL_BITS));
    let b = unpack_call(sender, calls).filter(|_| sender >= TOKENS);
    let (a, b, roger) = (a?, b?, if r.flag() { WORD_R_SP } else { "" });
    let (report, n) = (RTTY_REPORT_BASE + RTTY_REPORT_STEP*r.number(RTTY_REPORT_BITS), r.number(RTTY_EXCH_BITS));
    let exchange = match state_name(n - RTTY_STATE_BASE) {
        Some(state) => format!("{report} {state}"),
        None if (1..RTTY_STATE_BASE).contains(&n) => format!("{report} {n:04}"),
        None => String::new(),
    };
    Some(format!("{thanks}{a} {b} {roger}{exchange}").trim_end().into())
}

fn unpack_nonstandard(mut r: Reader, calls: &Callsigns, my_call: &str, his_call: &str, heard: &mut Vec<String>) -> String {
    let (n12, mut n) = (r.get(HASH12 as usize), r.get_long(CALL58_BITS) as u64);
    let mut letters = [b' '; CALL_LEN];
    for c in letters.iter_mut().rev() {
        *c = HASH_CHARS.as_bytes()[(n%HASH_CHARS.len() as u64) as usize];
        n /= HASH_CHARS.len() as u64;
    }
    let full = String::from_utf8_lossy(&letters).trim().to_string();
    let (flip, end, cq) = (r.flag(), NONSTD_ENDS[r.get(NONSTD_REPORT_BITS) as usize], r.flag());
    heard.push(full.clone());
    let mut other = calls.find(n12, HASH12);
    if !flip && is_hash_of(my_call, n12, HASH12) && (other == UNKNOWN_CALL || full == his_call) { other = format!("<{my_call}>"); }
    match (cq, flip) {
        (true, true) => format!("{WORD_CQ_SP}{other}"),
        (true, false) => format!("{WORD_CQ_SP}{full}"),
        (false, true) => format!("{full} {other}{end}"),
        (false, false) => format!("{other} {full}{end}"),
    }
}

fn unpack_eu_vhf(mut r: Reader, calls: &Callsigns, my_call: &str) -> Option<String> {
    let (n12, n22, roger) = (r.get(HASH12 as usize), r.get(HASH22 as usize), if r.flag() { WORD_R_SP } else { "" });
    let (report, serial, grid) = (VHF_REPORT_BASE + r.number(VHF_REPORT_BITS), r.get(VHF_SERIAL_BITS), r.get(GRID6_BITS));
    if grid >= MAX_GRID6 { return None; }
    let a = if is_hash_of(my_call, n12, HASH12) { format!("<{my_call}>") } else { calls.find(n12, HASH12) };
    Some(format!("{a} {} {roger}{report}{serial:04} {}", calls.find(n22, HASH22), unpack_grid6(grid, SUBSQUARES)?))
}

// ---- a-priori information ------------------------------------------------------------------

/// What is known about messages from the state of the contact.
pub fn known(my_call: &str, his_call: &str, qso_state: usize) -> Vec<Apriori> {
    let mut calls = Callsigns::new();
    // as they are sent: a callsign that does not fit the standard form is hashed
    let mine = if standard_area(my_call).is_some() { my_call.to_string() } else { format!("<{my_call}>") };
    let start = format!("{mine} {}", if his_call.is_empty() { AP_DUMMY_CALL } else { his_call });
    let is_standard = !my_call.is_empty() && i3(pack(&format!("{start} {WORD_RRR}"), &mut calls)) == I3_STANDARD;
    let mut list = Vec::new();
    for &kind in AP_TYPES[qso_state] {
        let (needs_him, end) = (kind >= AP_BOTH_CALLS, match kind { AP_73 => WORD_73, AP_RR73 => WORD_RR73, _ => WORD_RRR });
        if (kind != AP_CQ && !is_standard) || (needs_him && !is_call(his_call)) { continue; }
        let text = if kind == AP_CQ { ANY_CQ.to_string() } else { format!("{start} {end}") };
        let first = match kind { AP_CQ | AP_MYCALL => AP_CALL_BITS, AP_BOTH_CALLS => 2*AP_CALL_BITS, _ => MSG_BITS };
        let known = std::array::from_fn(|i| (i < MSG_BITS && (i < first || i >= I3_BIT)) as u8);
        let message = pack(&text, &mut calls);
        list.push(match kind {
            AP_RR73_REPORT => Apriori { kind: AP_RR73, message: message | 1 << (MSG_BITS - I3_BIT), known },  // the number after that of RRR
            _ => Apriori { kind, message, known },
        });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways_to_send_rr73() {
        let known = known("LY1H", "K1ABC", 3);
        let messages: Vec<_> = known.iter().filter(|a| a.kind == AP_RR73).map(|a| a.message).collect();
        assert_eq!(messages.len(), 2);
        assert_ne!(messages[0], messages[1]);
        for message in messages { assert_eq!(unpack(message, &Callsigns::new(), "", "").unwrap().0, "LY1H K1ABC RR73"); }
    }

    #[test]
    fn no_cq_where_the_sender_should_be() {
        for token in [1003 + 14*27*27*27 + 18*27*27 + 9*27 + 22, 0, 2] {      // CQ_NRIV, DE and CQ as the 28 bits of the sender
            let bits = pack("K1ABC W9XYZ EN37", &mut Callsigns::new());
            let sender = MSG_BITS - AP_CALL_BITS - CALL_BITS;
            let bits = bits & !(((1 << CALL_BITS) - 1) << sender) | token << sender;
            assert_eq!(unpack(bits, &Callsigns::new(), "", ""), None);
        }
    }

    /// Any 77 bits can arrive. They must not make the decoder fail.
    #[test]
    fn any_bits() {
        let (mut calls, mut state) = (Callsigns::new(), 1u128);
        for i in 0..300000 {
            state = state.wrapping_mul(0x2360ed051fc65da44385df649fccf645).wrapping_add(1);
            let bits = state >> (128 - MSG_BITS);
            let bits = if i%2 == 0 { bits & !TYPE_MASK } else { bits };              // more of the rare types
            if let Some((text, heard)) = unpack(bits, &calls, "LY1H", "K1ABC") {
                assert!(text.len() <= MSG_LEN, "{text}");
                if i%3 == 0 { for call in heard { calls.add(&call); } }
            }
        }
    }
}
