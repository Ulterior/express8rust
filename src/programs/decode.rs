// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Command-line decoder: a WAV file of 15 s in, one line per message out.

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;
use std::{env, fs, io};

use super::{Stop, from_latin1, to_latin1};
use crate::constants::*;
use crate::{Countries, DecodeOptions, Decoder, Depth, Message, Spectrogram, SpectrogramOptions, SyncCurve, Wav, WavError};

const USAGE: &str = "usage: express8rust-decode <wav> [depth] [hashtable_file] [--png[=FILE]] [--extra-deep] [--json] [--cty.dat[=FILE]] [--threads N]";

fn bad_usage(message: &str) -> Stop {
    Stop::new(EXIT_USAGE, format!("{message}\n{USAGE}"))
}

/// Runs the program. The arguments are without its name.
pub fn run(args: impl Iterator<Item = String>, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), Stop> {
    let begin = Instant::now();
    let (mut picture, mut threads_text, mut country_file, mut words) = (None, None, None, Vec::new());
    let (mut extra_deep, mut refine_fix, mut json) = (false, false, false);
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.split_once('=').unwrap_or((&arg, "")) {
            (OPT_EXTRA_DEEP, "") => extra_deep = true,
            (OPT_REFINE_FIX, "") => refine_fix = true,
            (OPT_JSON, "") => json = true,
            (OPT_CTY, _) if !arg.contains('=') => country_file = Some(standard_country_file()),
            (OPT_CTY, file) => country_file = Some(file.into()),
            (OPT_PNG, file) => picture = Some(file.to_string()),
            (OPT_THREADS, _) if !arg.contains('=') => threads_text = Some(args.next().unwrap_or_default()),
            (OPT_THREADS, count) => threads_text = Some(count.to_string()),
            _ if arg.starts_with(STD_STREAM) && arg != STD_STREAM => return Err(bad_usage(&format!("unknown option {arg}"))),
            _ => words.push(arg),
        }
    }
    let picture = env::var(ENV_SPECTROGRAM).ok().or(picture);
    let Some(file) = words.first() else { return Err(Stop::new(EXIT_USAGE, USAGE)) };
    let depth = match words.get(1).map(String::as_str) {
        None if extra_deep => Depth::Normal,
        Some("1") if extra_deep => return Err(bad_usage(&format!("{OPT_EXTRA_DEEP} needs depth 2 or 3"))),
        None | Some("1") => Depth::Fast,
        Some("2") => Depth::Normal,
        Some("3") => Depth::Deep,
        Some(other) => return Err(bad_usage(&format!("depth must be 1, 2 or 3, not {other}"))),
    };
    let to_count = |text: &str| text.parse().ok().filter(|count: &usize| *count >= 1);
    let threads = match threads_text {
        Some(text) => Some(to_count(&text).ok_or_else(|| bad_usage(&format!("{OPT_THREADS} needs a whole number from 1 on")))?),
        None => env::var(ENV_THREADS).ok().and_then(|text| to_count(&text)),
    };

    let countries = match country_file {
        Some(file) => Some(Countries::read(&file).map_err(|_| Stop::new(EXIT_BAD_INPUT, format!("cannot read {}", file.display())))?),
        None => None,
    };
    let wav = Wav::read(file).map_err(|error| match error {
        WavError::Io(_) => Stop::new(EXIT_BAD_INPUT, format!("cannot open {file}")),
        WavError::Format(what) => Stop::new(EXIT_BAD_INPUT, what),
    })?;
    if wav.sample_rate as usize != SAMPLE_RATE {
        return Err(Stop::new(EXIT_BAD_INPUT, format!("expected {SAMPLE_RATE} Hz, got {}", wav.sample_rate)));
    }
    let samples = &wav.samples[..wav.samples.len().min(SLOT_SAMPLES)];
    let mut decoder = threads.map_or_else(Decoder::new, Decoder::with_threads);
    let call_file = words.get(2);
    if let Some(table) = call_file.and_then(|name| fs::read(name).ok()) { decoder.callsigns.load(&from_latin1(&table)); }
    let mut messages = decoder.decode(samples, &DecodeOptions { depth, extra_deep, refine_fix, ..Default::default() });
    messages.truncate(MAX_RESULTS);

    let mut text = String::new();
    if !json { text += &format!("{CSV_HEADER}{}\n", if countries.is_some() { CSV_COUNTRY } else { "" }); }
    for (i, m) in messages.iter().enumerate() {
        if json {
            text += &(m.to_json(Some(file), Some(i), countries.as_ref()) + "\n");
            continue;
        }
        let mark = if m.extra_deep { EXTRA_DEEP_MARK } else { "" };
        text += &format!("{file}, {i}, {}, {:.1}, {}{mark}, {:.1}, {:.1}, {}, {:.2}", m.text, m.sync, m.snr, m.time_offset, m.frequency,
            m.apriori_type, m.quality);
        if let Some(countries) = &countries {
            let country = Countries::sender_of(&m.text).and_then(|sender| countries.find(sender));
            text += &format!(", {}", country.map_or(String::new(), |country| country.name));
        }
        text.push('\n');
    }
    // nobody may be left to read it, or the messages: then there is nothing to do about it
    let mut tell = |line: String| { let _ = writeln!(err, "{line}"); };
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    if let Some(name) = call_file && fs::write(name, to_latin1(&decoder.callsigns.to_string())).is_err() {
        tell(format!("cannot write {name}, callsigns not saved"));
    }
    if let Some(name) = picture {
        let is_wav = file.len() > EXT_WAV.len() && file.get(file.len() - EXT_WAV.len()..).is_some_and(|end| end.eq_ignore_ascii_case(EXT_WAV));
        let stem = if is_wav { &file[..file.len() - EXT_WAV.len()] } else { file };
        let name = if name.is_empty() { format!("{stem}{EXT_PNG}") } else { name };
        match write_picture(&name, samples, &messages, decoder.sync()) {
            Ok(true) => tell(format!("spectrogram: wrote {name} ({} decode{} marked)", messages.len(), if messages.len() == 1 { "" } else { "s" })),
            Ok(false) => {}
            Err(_) => tell(format!("spectrogram: cannot write {name}")),
        }
    }
    tell(format!("elapsed {:.3} s", begin.elapsed().as_secs_f64()));
    Ok(())
}

/// The country list is next to the program, or in a folder above.
fn standard_country_file() -> PathBuf {
    let program = env::current_exe().unwrap_or_default();
    let mut places = program.ancestors().skip(1).map(|folder| folder.join(CTY_FILE));
    let beside = places.next().unwrap_or_default();
    if beside.is_file() { beside } else { places.find(|file| file.is_file()).unwrap_or(beside) }
}

/// Returns whether there was anything to draw.
fn write_picture(name: &str, samples: &[i16], messages: &[Message], sync: Option<&SyncCurve>) -> io::Result<bool> {
    let Some(picture) = Spectrogram::draw(samples, messages, sync, &picture_options()) else { return Ok(false) };
    if let Some(table) = env::var(ENV_SPEC_DEBUG).ok().filter(|name| !name.is_empty()) {
        let line = |(x, l): (usize, &crate::Level)| format!("{x} {:.2} {:.3e} {:.3e} {:.3e}\n", l.frequency, l.noise, l.mean, l.maximum);
        fs::write(table, picture.levels().iter().enumerate().map(line).collect::<String>())?;
    }
    fs::write(name, picture.to_png())?;
    Ok(true)
}

/// Settings of the spectrogram from the environment.
fn picture_options() -> SpectrogramOptions {
    let number = |name: &str, standard: f64| env::var(name).map_or(standard, |text| text.trim().parse().unwrap_or(0.0));
    let is_on = |name: &str, standard: bool| number(name, standard as u8 as f64) as i32 != 0;
    let (standard, marks) = (SpectrogramOptions::default(), is_on(ENV_SPEC_MARKS, true));
    SpectrogramOptions {
        low_frequency: number(ENV_SPEC_FMIN, standard.low_frequency),
        high_frequency: number(ENV_SPEC_FMAX, standard.high_frequency),
        darkest: number(ENV_SPEC_MIN, standard.darkest),
        brightest: number(ENV_SPEC_MAX, standard.brightest),
        row_pixels: number(ENV_SPEC_ROWPX, standard.row_pixels as f64) as i32,
        even_out: is_on(ENV_SPEC_FLATTIME, standard.even_out),
        boxes: marks && is_on(ENV_SPEC_BOX, standard.boxes),
        labels: marks && is_on(ENV_SPEC_LABELS, standard.labels),
        ruler: is_on(ENV_SPEC_RULER, standard.ruler),
        sync_curve: is_on(ENV_SPEC_SYNC, standard.sync_curve),
        sync_maximum: number(ENV_SPEC_SYNCMAX, standard.sync_maximum),
        sync_height: number(ENV_SPEC_SYNCH, standard.sync_height as f64) as i32,
    }
}
