// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Command-line encoder: one message, or many from a file, as a WAV file. An existing file is never overwritten.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use super::{Stop, from_latin1};
use crate::constants::*;
use crate::{Wav, encode};

const USAGE: &str = "\
usage: express8rust-encode ft8       [options] <out.wav> <message>
       express8rust-encode multift8  [options] <out.wav> <messages.txt>

  ft8        one message, given on the command line
  multift8   many messages, one per line in a file (- for stdin),
             spread across the band

  --help on either sub-command for the full option list
  (an existing output file is never overwritten -- remove it first)

examples:
  express8rust-encode ft8 -r 12000 -b 1500 out.wav \"CQ G0ABC IO91\"
  express8rust-encode multift8 -r 12000 -c out.wav msgs.txt";

/// Runs the program. The arguments are without its name.
pub fn run(args: impl Iterator<Item = String>, input: &mut dyn Read, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), Stop> {
    let args: Vec<String> = args.collect();
    let command = match args.first().map(String::as_str) {
        Some(OPT_HELP_SHORT | OPT_HELP_LONG) => return show(out, USAGE),
        Some(CMD_FT8) => Command::Ft8,
        Some(CMD_MULTIFT8) => Command::Multift8,
        Some(other) => return Err(Stop::new(EXIT_USAGE, format!("unknown sub-command '{other}'\n\n{USAGE}"))),
        None => return Err(Stop::new(EXIT_USAGE, USAGE)),
    };
    let Some(settings) = Settings::new(command, &args[1..])? else { return show(out, &command.help()) };
    let messages = match command {
        Command::Ft8 => vec![settings.words.join(" ")],
        Command::Multift8 => read_messages(&settings.words[0], input)?,
    };
    let mut signals = Vec::new();
    for (i, message) in messages.iter().enumerate() {
        let frequency = settings.baseband + i as f64*settings.spacing as f64;
        if settings.verbose { let _ = writeln!(err, "encoding message #{} at {frequency:.1} Hz: {message}", i + 1); }
        signals.push(encode(message, frequency, settings.rate).map_err(|error| Stop::new(EXIT_NOT_POSSIBLE, error))?);
    }
    if settings.single_channel { signals = vec![mix(&signals)]; }
    let file = Wav::create(settings.rate*settings.speedup, &signals);
    write(&settings.output, &file, out)?;
    if settings.verbose && settings.output != STD_STREAM { let _ = writeln!(err, "file {} written successfully", settings.output); }
    Ok(())
}

fn show(out: &mut dyn Write, text: &str) -> Result<(), Stop> {
    writeln!(out, "{text}").map_err(|error| Stop::new(EXIT_OUTPUT, error))
}

fn read_messages(file: &str, input: &mut dyn Read) -> Result<Vec<String>, Stop> {
    let mut bytes = Vec::new();
    let read = if file == STD_STREAM { input.read_to_end(&mut bytes).map(|_| bytes) } else { fs::read(file) };
    let text = from_latin1(&read.map_err(|error| Stop::new(EXIT_INPUT, format!("cannot read {file}: {error}")))?);
    let messages: Vec<String> = text.lines().filter(|line| !line.is_empty()).map(String::from).collect();
    if let Some(message) = messages.iter().find(|message| message.chars().count() > MSG_LEN) {
        return Err(Stop::new(EXIT_NOT_POSSIBLE, format!("a line is too long, a message has at most {MSG_LEN} characters: {message}")));
    }
    match messages.len() {
        0 => Err(Stop::new(EXIT_MESSAGE_COUNT, format!("{file} has no messages"))),
        1..=MULTIFT8_MAX_MESSAGES => Ok(messages),
        _ => Err(Stop::new(EXIT_MESSAGE_COUNT, format!("{file} has more than {MULTIFT8_MAX_MESSAGES} messages"))),
    }
}

/// Adds up signals of the same length, so that the sum stays within -1 ... 1.
fn mix(signals: &[Vec<f32>]) -> Vec<f32> {
    let mut sum = vec![0.0; signals[0].len()];
    for signal in signals { for (sum, v) in sum.iter_mut().zip(signal) { *sum += v/signals.len() as f32; } }
    sum
}

fn write(file: &str, data: &[u8], out: &mut dyn Write) -> Result<(), Stop> {
    let written = if file == STD_STREAM { out.write_all(data).and_then(|()| out.flush()) }
        else { fs::File::create_new(file).and_then(|mut file| file.write_all(data)) };
    written.map_err(|error| Stop::new(EXIT_OUTPUT, format!("cannot write {file}: {error}")))
}

// ---- the command line ----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Ft8,
    Multift8,
}

/// An option. The argument is N, F or none. For each sub-command there is a default, or none if it does not have the option.
struct Opt {
    name: &'static str,
    letter: Option<char>,
    argument: Option<&'static str>,
    text: &'static str,
    ft8: Option<f64>,
    multift8: Option<f64>,
}

/// The default of options without an argument.
const OFF: Option<f64> = Some(0.0);

const OPTIONS: [Opt; 7] = [
    Opt { name: OPT_HELP, letter: None, argument: None, text: "show help and exit immediately", ft8: OFF, multift8: OFF },
    Opt { name: OPT_VERBOSE, letter: Some('v'), argument: None, text: "enable verbose output", ft8: OFF, multift8: OFF },
    Opt { name: OPT_SAMPLE_RATE, letter: Some('r'), argument: Some(VALUE_NUMBER), text: "the sample rate of the output file",
        ft8: Some(RATE_HIGH as f64), multift8: Some(RATE_HIGH as f64) },
    Opt { name: OPT_BASEBAND, letter: Some('b'), argument: Some(VALUE_REAL), text: "the baseband freq of the signal in hertz",
        ft8: Some(BASEBAND_FT8), multift8: Some(BASEBAND_MULTIFT8) },
    Opt { name: OPT_SPEEDUP, letter: None, argument: Some(VALUE_NUMBER), text: "speedup signal by factor", ft8: Some(SPEEDUP_DEFAULT), multift8: None },
    Opt { name: OPT_SINGLE_CHANNEL, letter: Some('c'), argument: None, text: "create a single channel output file", ft8: None, multift8: OFF },
    Opt { name: OPT_SPACING, letter: None, argument: Some(VALUE_NUMBER), text: "spacing between transmitted signals in Hz", ft8: None,
        multift8: Some(SPACING_DEFAULT as f64) },
];

impl Command {
    fn default_of(self, option: &Opt) -> Option<f64> {
        if self == Self::Ft8 { option.ft8 } else { option.multift8 }
    }

    fn help(self) -> String {
        let (command, name, what) = match self {
            Self::Ft8 => (CMD_FT8, ARG_MESSAGE, "the message to transmit"),
            Self::Multift8 => (CMD_MULTIFT8, ARG_SOURCE, "the path to the source file, - for stdin"),
        };
        let mut text = format!("usage: express8rust-encode {command} [OPTION]... <{ARG_OUTPUT}> <{name}>\n\nwith parameters\n \
            <{ARG_OUTPUT}> the path to the output file, - for stdout\n <{name}> {what}\nwhere OPTION is zero or more of");
        for option in &OPTIONS {
            let Some(default) = self.default_of(option) else { continue };
            let letter = option.letter.map_or(String::new(), |letter| format!("-{letter}, "));
            let argument = option.argument.map_or(String::new(), |argument| format!(" {argument}"));
            let default = if option.argument.is_some() { default.to_string() } else { VALUE_OFF.into() };
            text += &format!("\n {letter}{OPT_LONG}{}{argument} {} [default: {default}]", option.name, option.text);
        }
        text
    }

    /// Takes the options out: --name value, --name=value, -n value, -nvalue, and -cv for several without a value. Returns the
    /// values given and the other words.
    fn parse(self, args: &[String]) -> Result<(HashMap<&'static str, String>, Vec<String>), Stop> {
        let (mut values, mut words) = (HashMap::new(), Vec::new());
        let find = |wanted: &dyn Fn(&Opt) -> bool, given: &str| {
            let option = OPTIONS.iter().find(|option| self.default_of(option).is_some() && wanted(option));
            option.ok_or_else(|| bad(format!("unknown option {given}")))
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if arg == OPT_LONG {
                words.extend(args.cloned());
                break;
            }
            let mut next = |name: &str| args.next().cloned().ok_or_else(|| bad(format!("{name} needs a value")));
            if let Some(text) = arg.strip_prefix(OPT_LONG) {
                let (name, value) = text.split_once('=').map_or((text, None), |(name, value)| (name, Some(value.to_string())));
                let option = find(&|option| option.name == name, arg)?;
                let value = match (option.argument, value) {
                    (None, Some(_)) => return Err(bad(format!("{OPT_LONG}{name} takes no value"))),
                    (None, None) => String::new(),
                    (Some(_), Some(value)) => value,
                    (Some(_), None) => next(arg)?,
                };
                values.insert(option.name, value);
            } else if let Some(mut letters) = arg.strip_prefix('-').filter(|letters| !letters.is_empty()).map(str::chars) {
                while let Some(letter) = letters.next() {
                    let option = find(&|option| option.letter == Some(letter), &format!("-{letter}"))?;
                    if option.argument.is_none() {
                        values.insert(option.name, String::new());
                        continue;
                    }
                    let value = if letters.as_str().is_empty() { next(&format!("-{letter}"))? } else { letters.as_str().into() };
                    values.insert(option.name, value);
                    break;
                }
            } else {
                words.push(arg.clone());
            }
        }
        Ok((values, words))
    }
}

fn bad(message: String) -> Stop {
    Stop::new(EXIT_BAD_INPUT, message)
}

struct Settings {
    verbose: bool,
    rate: u32,
    baseband: f64,
    speedup: u32,
    single_channel: bool,
    spacing: u32,
    output: String,
    words: Vec<String>,
}

impl Settings {
    /// Returns None if the help was asked for.
    fn new(command: Command, args: &[String]) -> Result<Option<Self>, Stop> {
        let (values, mut words) = command.parse(args)?;
        if values.contains_key(OPT_HELP) { return Ok(None); }
        let default = |name: &str| OPTIONS.iter().find(|option| option.name == name).and_then(|option| command.default_of(option)).unwrap_or(SPEEDUP_DEFAULT);
        let whole = |name: &str| match values.get(name) {
            None => Ok(default(name) as u32),
            Some(text) => text.parse().map_err(|_| bad(format!("{OPT_LONG}{name} needs a whole number, not {text}"))),
        };
        let baseband = match values.get(OPT_BASEBAND) {
            None => default(OPT_BASEBAND),
            Some(text) => text.parse().ok().filter(|value: &f64| value.is_finite()).ok_or_else(|| bad(format!("{OPT_LONG}{OPT_BASEBAND} needs a number, not {text}")))?,
        };
        let (rate, speedup, spacing) = (whole(OPT_SAMPLE_RATE)?, whole(OPT_SPEEDUP)?, whole(OPT_SPACING)?);
        if rate != RATE_LOW && rate != RATE_HIGH { return Err(bad(format!("sample rate must be {RATE_LOW} or {RATE_HIGH}, not {rate}"))); }
        if baseband < BASEBAND_MIN { return Err(bad(format!("baseband freq must be at least {BASEBAND_MIN} Hz, not {baseband} Hz"))); }
        if !(1..=SPEEDUP_MAX).contains(&speedup) { return Err(bad(format!("{OPT_LONG}{OPT_SPEEDUP} must be from 1 to {SPEEDUP_MAX}"))); }
        if words.len() < WORDS_NEEDED || (command == Command::Multift8 && words.len() > WORDS_NEEDED) {
            return Err(bad(format!("{} arguments\n{}", if words.len() > WORDS_NEEDED { "too many" } else { "not enough" }, command.help())));
        }
        let output = words.remove(0);
        if output != STD_STREAM && Path::new(&output).exists() { return Err(bad(format!("file {output} already exists, not overwriting"))); }
        let (verbose, single_channel) = (values.contains_key(OPT_VERBOSE), values.contains_key(OPT_SINGLE_CHANNEL));
        Ok(Some(Self { verbose, rate, baseband, speedup, single_channel, spacing, output, words }))
    }
}
