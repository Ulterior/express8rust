// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! What the program tells on standard error, and the log file of --output, which gets that and more.
//!
//! Every line of the file is: date and time (UTC), kind, text. All functions can be called from any thread; without an open file only
//! say() does something.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::constants::*;

/// What a line of the file is about.
#[derive(Clone, Copy)]
pub enum Kind {
    /// Version and settings.
    Start,
    /// What standard error tells: connections, errors.
    Note,
    /// A decoded slot. The time is its start, also for the next two.
    Slot,
    Message,
    /// A slot that was not decoded.
    Skip,
}

struct Log {
    file: File,
    has_failed: bool,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

pub fn utc_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |time| time.as_secs_f64())
}

/// Year, month and day, and hours, minutes and seconds, UTC, from the seconds since 1970.
pub fn clock(seconds: u64) -> ([u64; 3], [u64; 3]) {
    let is_leap = |year: u64| year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let (mut days, second, mut year, mut month) = (seconds/SECONDS_PER_DAY, seconds%SECONDS_PER_DAY, 1970, 1);
    while days >= 365 + is_leap(year) as u64 {
        days -= 365 + is_leap(year) as u64;
        year += 1;
    }
    for length in [31, 28 + is_leap(year) as u64, 31, 30, 31, 30, 31, 31, 30, 31, 30] {
        if days < length { break; }
        days -= length;
        month += 1;
    }
    ([year, month, days + 1], [second/3600, second/60%60, second%60])
}

/// Appends to the file.
pub fn open(path: &Path) -> io::Result<()> {
    let mut file = OpenOptions::new().append(true).create(true).open(path)?;
    file.write_all(b"\n")?;                                   // a power cut can have left half a line
    set(Some(Log { file, has_failed: false }));
    Ok(())
}

fn set(log: Option<Log>) {
    *LOG.lock().unwrap_or_else(|error| error.into_inner()) = log;
}

/// Writes lines to the file, with a time in seconds since 1970. After a note or a slot it makes sure that they survive a power cut.
pub fn write(time: u64, lines: &[(Kind, String)]) {
    let mut log = LOG.lock().unwrap_or_else(|error| error.into_inner());
    let Some(log) = log.as_mut() else { return };
    let ([year, month, day], [h, m, s]) = clock(time);
    let text: String = lines.iter().map(|(kind, line)| {
        let kind = match kind {
            Kind::Start => "start",
            Kind::Note => "note",
            Kind::Slot => "slot",
            Kind::Message => "msg",
            Kind::Skip => "skip",
        };
        format!("{year}-{month:02}-{day:02} {h:02}:{m:02}:{s:02}  {kind:LOG_KIND_WIDTH$}  {line}\n")
    }).collect();
    let is_written = log.file.write_all(text.as_bytes()).is_ok();
    if lines.iter().any(|(kind, _)| matches!(kind, Kind::Note | Kind::Slot)) { let _ = log.file.sync_data(); }  // fails on what is not a disk
    if !is_written && !std::mem::replace(&mut log.has_failed, true) {
        let _ = writeln!(io::stderr(), "cannot write the log file, is the disk full?");
    }
}

/// A line only for the file, with the time of now.
pub fn note(kind: Kind, text: String) {
    write(utc_now() as u64, &[(kind, text)]);
}

/// Tells the user something. The messages go to the other output.
pub fn say(text: &str) {
    let _ = writeln!(io::stderr(), "{text}");
    note(Kind::Note, text.into());
}

pub fn close() {
    set(None);
}
