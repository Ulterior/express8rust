// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Decodes FT8 live from a KiwiSDR receiver on the internet and prints the messages. The receiver is served on the main thread,
//! see source.rs; a second thread decodes the slots, and a third one waits for Enter.

// arithmetic is written in the way of the formulas: tight products between spaced sums
#![allow(clippy::precedence)]

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver as Channel, Sender};
use std::time::Instant;
use std::{env, fs, thread};

use express8rust::{Countries, DecodeOptions, Decoder, Depth, Message, SAMPLE_RATE, Wav};

mod connection;
mod constants;
mod delay;
mod receiver;
mod source;
#[cfg(test)]
mod tests;

use constants::*;
use delay::DelayFinder;
use receiver::Receiver;
use source::{Settings, Slot, Source, say};

/// Ctrl+C, or nobody reads the messages any more.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
/// Enter.
static NEXT: AtomicBool = AtomicBool::new(false);

fn usage() -> String {
    format!("\
usage: kiwi-sdr-skimmer <frequency in kHz> [address] [options]

Decodes FT8 live from a KiwiSDR receiver on the internet. Enter changes to another
receiver of the list, Ctrl+C stops.
Without an address it takes receivers from {LIST_FILE}, in random order.
It also goes on to those when the given receiver fails.

example: kiwi-sdr-skimmer {FREQ_EXAMPLE}

  {OPT_DEPTH} N        1, 2 or 3 ({DEPTH_DEEP})
  {OPT_EXTRA_DEEP}     search longer for weak signals; what only this finds has a {EXTRA_DEEP_MARK} after the SNR
  {OPT_JSON}           print each message as a JSON object
  {OPT_CTY}[=FILE] add the country of the caller; with {OPT_JSON} also its zones and position
  {OPT_LIST} FILE      another list of receivers, one address per line
  {OPT_USER} NAME      name in the receiver's list of users ({USER_DEFAULT})
  {OPT_PASSWORD} PW    password for the given address
  {OPT_CENTRE} HZ, {OPT_WIDTH} HZ  centre and width of the passband ({CENTRE_DEFAULT}, {WIDTH_DEFAULT})
  {OPT_SAVE} FOLDER    also save every slot as a WAV file")
}

// ---- the command line ----------------------------------------------------------------------

/// How to decode and print.
struct Output {
    freq: f64,
    decode: DecodeOptions,
    json: bool,
    countries: Option<Countries>,
    folder: Option<PathBuf>,
}

/// Why the program cannot start.
enum Stop {
    Usage(String),
    Unreadable(PathBuf),
}

/// A file next to the program, or in a folder above.
fn beside(name: &str) -> PathBuf {
    let program = env::current_exe().unwrap_or_default();
    let mut places = program.ancestors().skip(1).map(|folder| folder.join(name));
    let first = places.next().unwrap_or_default();
    if first.is_file() { first } else { places.find(|file| file.is_file()).unwrap_or(first) }
}

fn read_list(file: &Path) -> io::Result<Vec<Receiver>> {
    let text = String::from_utf8_lossy(&fs::read(file)?).into_owned();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with(COMMENT)).collect();
    let found: Vec<Receiver> = lines.iter().filter_map(|line| Receiver::parse(line)).collect();
    let skipped = lines.len() - found.len();
    if skipped > 0 { say(&format!("{}: {skipped} line{} skipped, not an address", file.display(), if skipped == 1 { "" } else { "s" })); }
    Ok(found)
}

fn read_arguments(args: &[String]) -> Result<(Settings, Vec<Receiver>, Output), Stop> {
    let wrong = |why: String| Err(Stop::Usage(why));
    let (mut freq, mut address, mut depth, mut centre, mut width) = (0.0, None, DEPTH_DEEP, CENTRE_DEFAULT, WIDTH_DEFAULT);
    let (mut extra_deep, mut json, mut user, mut password) = (false, false, USER_DEFAULT.to_string(), String::new());
    let (mut list_file, mut country_file, mut folder) = (None, None, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let is_number = arg.bytes().any(|b| b.is_ascii_digit()) && arg.chars().all(|c| FREQ_CHARACTERS.contains(c)) && arg.parse::<f64>().is_ok();
        let is_option = arg.starts_with('-');
        match arg.as_str() {
            OPT_EXTRA_DEEP => extra_deep = true,
            OPT_JSON => json = true,
            OPT_CTY => country_file = Some(beside(CTY_FILE)),
            _ if arg.starts_with(OPT_CTY_FILE) => country_file = Some(arg[OPT_CTY_FILE.len()..].into()),
            _ if is_option => {
                let value = rest.next().filter(|value| !value.is_empty());
                let (text, whole) = (value.cloned(), value.and_then(|value| value.parse::<i32>().ok()));
                match (arg.as_str(), text, whole) {
                    (OPT_DEPTH, _, Some(n)) => depth = n,
                    (OPT_CENTRE, _, Some(n)) => centre = n,
                    (OPT_WIDTH, _, Some(n)) => width = n,
                    (OPT_LIST, Some(text), _) => list_file = Some(PathBuf::from(text)),
                    (OPT_USER, Some(text), _) => user = text,
                    (OPT_PASSWORD, Some(text), _) => password = text,
                    (OPT_SAVE, Some(text), _) => folder = Some(PathBuf::from(text)),
                    _ => return wrong(format!("cannot use \"{arg}\"")),
                }
            }
            _ if freq == 0.0 && !is_number => return wrong(format!("the frequency has to come first, not \"{arg}\"")),
            _ if freq == 0.0 => freq = arg.parse().unwrap_or(0.0),
            _ if address.is_none() && !is_number && !arg.is_empty() => address = Some(arg),
            _ => return wrong(format!("cannot use \"{arg}\"")),
        }
    }
    if freq == 0.0 { return wrong("the frequency is missing".into()); }
    let depth = match depth {
        DEPTH_FAST if extra_deep => return wrong(format!("{OPT_EXTRA_DEEP} needs depth 2 or 3")),
        DEPTH_FAST => Depth::Fast,
        DEPTH_NORMAL => Depth::Normal,
        DEPTH_DEEP => Depth::Deep,
        _ => return wrong("the depth is 1, 2 or 3".into()),
    };
    if !(FREQ_MIN..=FREQ_MAX).contains(&freq) { return wrong(format!("the frequency is in kHz, {FREQ_MIN} to {FREQ_MAX}, for example {FREQ_EXAMPLE}")); }
    if !(WIDTH_MIN..=PASSBAND_MAX).contains(&width) || !(width/2..=PASSBAND_MAX - width/2).contains(&centre) {
        return wrong(format!("the passband must be at least {WIDTH_MIN} Hz wide and within 0 to {PASSBAND_MAX} Hz"));
    }
    let given = match address {
        Some(text) => Some(Receiver::parse(text).ok_or_else(|| Stop::Usage(format!("\"{text}\" is not an address")))?),
        None => None,
    };
    let (is_own, list_file) = (list_file.is_some(), list_file.unwrap_or_else(|| beside(LIST_FILE)));
    let list = if is_own || list_file.is_file() { read_list(&list_file).map_err(|_| Stop::Unreadable(list_file))? } else { Vec::new() };
    if given.is_none() && list.is_empty() { return wrong(format!("no address, and no list of receivers ({LIST_FILE})")); }
    let countries = match country_file {
        Some(file) => Some(Countries::read(&file).map_err(|_| Stop::Unreadable(file))?),
        None => None,
    };
    let settings = Settings { address: given, freq_khz: freq, centre_hz: centre, width_hz: width, user, password };
    let decode = DecodeOptions { depth, extra_deep, ..Default::default() };
    Ok((settings, list, Output { freq, decode, json, countries, folder }))
}

// ---- receive -------------------------------------------------------------------------------

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let is_help = args.iter().any(|arg| [OPT_HELP_LONG, OPT_HELP_SHORT].contains(&arg.as_str()));
    if args.is_empty() || is_help {
        let _ = writeln!(io::stdout(), "{}", usage());
        return if is_help { ExitCode::SUCCESS } else { EXIT_USAGE.into() };
    }
    let (settings, list, output) = match read_arguments(&args) {
        Ok(all) => all,
        Err(Stop::Usage(why)) => {
            say(&format!("{why}\n\n{}", usage()));
            return EXIT_USAGE.into();
        }
        Err(Stop::Unreadable(file)) => {
            say(&format!("cannot read {}", file.display()));
            return EXIT_BAD_INPUT.into();
        }
    };
    // a second Ctrl+C ends it at once
    let handler = ctrlc::set_handler(|| if INTERRUPTED.swap(true, SeqCst) { process::exit(EXIT_INTERRUPTED); });
    say(if handler.is_ok() { "Enter: another receiver, Ctrl+C: stop" } else { "Enter: another receiver" });

    let ((slots, waiting), (found, delays)) = (mpsc::sync_channel(SLOTS_WAITING), mpsc::channel());
    let mut source = Source::new(settings, list, Box::new(move |slot| if slots.try_send(slot).is_err() {
        say(&format!("decoding takes too long, a slot is left out; try a lower {OPT_DEPTH}"));
    }));
    let decoding = thread::spawn(move || decode_all(&output, waiting, found));
    thread::spawn(|| for _ in io::stdin().lock().split(b'\n').map_while(Result::ok) { NEXT.store(true, SeqCst); });

    source.start();
    let mut is_working = true;
    while is_working && !INTERRUPTED.load(SeqCst) {
        is_working = source.step();
        for (receiver, delay) in delays.try_iter() { source.set_delay(&receiver, delay); }
        if NEXT.swap(false, SeqCst) { source.next(); }
    }
    source.stop();                                            // with it goes its end of the channel, and the decoder stops, too
    let _ = decoding.join();
    if is_working { ExitCode::SUCCESS } else { EXIT_BAD_INPUT.into() }
}

// ---- decode and print ----------------------------------------------------------------------

/// What the decoder finds out about the delay of a receiver goes into found.
fn decode_all(output: &Output, slots: Channel<Slot>, found: Sender<(String, f64)>) {
    let (mut decoder, mut finder) = (Decoder::new(), DelayFinder::default());
    for slot in slots {
        if let Some(folder) = &output.folder { save(folder, &slot); }
        let begin = Instant::now();
        let messages = decoder.decode(&slot.samples, &output.decode);
        let seconds = begin.elapsed().as_secs_f64();
        let part = if slot.coverage < COVER_FULL { format!("  ({:.0}% of the slot received)", 100.0*slot.coverage) } else { String::new() };
        let (_, [h, m, s]) = clock(slot.start);
        say(&format!("---- {h:02}:{m:02}:{s:02} UTC  {}  {:.0} dBm{part}", slot.receiver, slot.level));
        let text: String = messages.iter().map(|m| (if output.json { json(output, &slot, m) } else { row(output, &slot, m) }) + "\n").collect();
        let mut out = io::stdout();
        if out.write_all(text.as_bytes()).and_then(|()| out.flush()).is_err() { INTERRUPTED.store(true, SeqCst); }
        say(&format!("{} message{}, decoded in {seconds:.2} s", messages.len(), if messages.len() == 1 { "" } else { "s" }));
        let offsets: Vec<f64> = messages.iter().map(|m| m.time_offset as f64).collect();
        let Some(delay) = finder.add(&slot.receiver, slot.delay, &offsets) else { continue };
        if !messages.is_empty() && (delay - slot.delay).abs() > SLIP_S {
            say(&format!("the audio arrives {:.1} s {}, corrected from now on", delay.abs(), if delay > 0.0 { "late" } else { "early" }));
        }
        let _ = found.send((slot.receiver, delay));
    }
}

/// As in WSJT-X: time, SNR, time offset, frequency and message; then the country.
fn row(output: &Output, slot: &Slot, message: &Message) -> String {
    let country = output.countries.as_ref().and_then(|countries| countries.find(Countries::sender_of(&message.text)?));
    let text = country.map_or(message.text.clone(), |country| format!("{:MESSAGE_WIDTH$}  {}", message.text, country.name));
    let ((_, [h, m, s]), mark) = (clock(slot.start), if message.extra_deep { EXTRA_DEEP_MARK } else { " " });
    format!("{h:02}{m:02}{s:02} {:4}{mark}{:5.1} {:5.0} ~  {text}", message.snr, message.time_offset, message.frequency)
}

fn json(output: &Output, slot: &Slot, message: &Message) -> String {
    let ([year, month, day], [h, m, s]) = clock(slot.start);
    let object = message.to_json(None, None, output.countries.as_ref());
    format!("{{\"time\": \"{year}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z\", \"receiver\": \"{}\", \"level_dbm\": {:.0}, \"received\": {:.2}, ",
        slot.receiver, slot.level, slot.coverage)
        + &format!("\"dial_khz\": {:.3}, \"rf_khz\": {:.3}, {}", output.freq, output.freq + message.frequency as f64/HZ_PER_KHZ, &object[1..])
}

fn save(folder: &Path, slot: &Slot) {
    let ([year, month, day], [h, m, s]) = clock(slot.start);
    let file = folder.join(format!("{:02}{month:02}{day:02}_{h:02}{m:02}{s:02}.wav", year%100));
    let wav = Wav { sample_rate: SAMPLE_RATE, samples: slot.samples.clone() };
    if fs::write(&file, wav.to_bytes()).is_err() { say(&format!("cannot write {}", file.display())); }
}

/// Year, month and day, and hours, minutes and seconds, UTC, from the seconds since 1970.
fn clock(seconds: u64) -> ([u64; 3], [u64; 3]) {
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
