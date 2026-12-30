// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! WAV files, pictures and the two programs: output, files and exit codes.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::{env, fs, process};

use express8rust::{DecodeOptions, Decoder, Message, SAMPLE_RATE, SLOT_SAMPLES, Spectrogram, SpectrogramOptions, Wav, WavError, encode};

/// A folder that is deleted at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = env::temp_dir().join(format!("express8rust-{name}-{}", process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn at(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().into()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(program: &str, args: &[&str], input: &str) -> Output {
    let path = if program == "decode" { env!("CARGO_BIN_EXE_express8rust-decode") } else { env!("CARGO_BIN_EXE_express8rust-encode") };
    let pipes = || Stdio::piped();
    let mut child = Command::new(path).args(args).stdin(pipes()).stdout(pipes()).stderr(pipes()).spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes()); // it may have ended already
    child.wait_with_output().unwrap()
}
fn code(program: &str, args: &[&str]) -> i32 {
    run(program, args, "").status.code().unwrap()
}
fn text(output: Output) -> String {
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn wav_files() {
    let file = Wav::create(12000, &[[0.0, 0.5, -0.5, 1.0, -1.0, 3.0, -3.0]]);
    let wav = Wav::parse(&file).unwrap();
    assert_eq!(wav, Wav { sample_rate: 12000, samples: vec![0, 16383, -16383, 32767, -32767, 32767, -32767] });
    assert!(matches!(Wav::parse(&Wav::create(12000, &[[1.0], [1.0]])), Err(WavError::Format(_))));
    assert!(matches!(Wav::parse(&[0; 50]), Err(WavError::Format(_))));
    assert_eq!(wav.to_bytes(), file);
    for length in 0..file.len() { assert_eq!(Wav::parse(&file[..length]).is_ok(), length >= 36, "{length}"); }
}

#[test]
fn picture() {
    let mut slot = vec![0.0; SLOT_SAMPLES];
    let signal = encode("CQ LY1H KO24", 1000.0, SAMPLE_RATE).unwrap();
    slot[6000..6000 + signal.len()].copy_from_slice(&signal);
    let mut decoder = Decoder::new();
    let messages = decoder.decode(&slot, &DecodeOptions::default());
    let picture = Spectrogram::draw(&slot, &messages, decoder.sync(), &SpectrogramOptions::default()).unwrap();
    assert_eq!((picture.width(), picture.pixels().len()), (1280, picture.width()*picture.height()));
    let strongest = picture.levels().iter().max_by(|a, b| a.mean.total_cmp(&b.mean)).unwrap();
    assert!((strongest.frequency - 1000.0).abs() < 25.0);
    assert!(Spectrogram::draw(&[0i16; 100], &[], None, &SpectrogramOptions::default()).is_none());
    for (low_frequency, high_frequency, drawn) in [(990.0, 1010.0, true), (0.0, 1e9, true), (500.0, 100.0, false), (f64::NAN, -1e300, false)] {
        let options = SpectrogramOptions { low_frequency, high_frequency, row_pixels: 1, even_out: true, ..Default::default() };
        assert_eq!(Spectrogram::draw(&slot, &messages, decoder.sync(), &options).is_some(), drawn, "{low_frequency} {high_frequency}");
    }
}

#[test]
fn encode_then_decode() {
    let folder = Folder::new("one");
    let (wav, calls) = (folder.at("one.wav"), folder.at("calls.txt"));
    assert_eq!(code("encode", &["ft8", "-r", "12000", "-b", "1000", &wav, "CQ", "LY1H", "KO24"]), 0);
    let output = run("decode", &[&wav, "--threads", "2", "2", &calls, "--png"], "");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, run("decode", &["--threads=1", &wav, "2"], "").stdout);
    let output = text(output);
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines[0], "filename, index, message, sync, SNR, dr, freq, nap, qual");
    assert!(lines[1].starts_with(&format!("{wav}, 0, CQ LY1H KO24, ")) && lines[1].ends_with(", -0.5, 1000.0, 0, 1.00"), "{}", lines[1]);
    assert_eq!(lines.len(), 2);
    assert!(fs::read_to_string(&calls).unwrap().lines().any(|line| line.starts_with("22 ") && line.ends_with(" LY1H")));
    let mut picture = png::Decoder::new(std::io::Cursor::new(fs::read(folder.at("one.png")).unwrap())).read_info().unwrap();
    let mut pixels = vec![0; picture.output_buffer_size().unwrap()];
    assert_eq!(picture.next_frame(&mut pixels).unwrap().width, 1280);
}

#[test]
fn json_and_countries() {
    let folder = Folder::new("json");
    const RECORDING: &str = "tests/recordings/240822_182015.wav";
    let lines = |options: &[&str]| -> Vec<String> { text(run("decode", &[&[RECORDING, "2", "--extra-deep"], options].concat(), "")).lines().map(String::from).collect() };
    let (plain, countries, json, full) = (lines(&[]), lines(&["--cty.dat"]), lines(&["--json"]), lines(&["--json", "--cty.dat"]));
    let last: Vec<&str> = plain[plain.len() - 1].split(", ").collect();
    assert_eq!([last[1], last[2], last[4], last[5], last[6], last[7]], ["8", "<...> OM8GT KN08", "-8*", "1.0", "481.2", "0"]);
    let (rows, names): (Vec<&str>, Vec<&str>) = countries.iter().map(|line| line.rsplit_once(", ").unwrap()).unzip();
    assert_eq!(rows, plain);
    assert_eq!(names, ["country", "European Russia", "England", "European Russia", "Denmark", "European Russia", "European Russia", "Austria",
        "European Russia", "Slovak Republic"]);
    assert_eq!((json.len(), full.len()), (9, 9));
    for (row, json) in plain[1..].iter().zip(&json) {
        let row: Vec<&str> = row.split(", ").collect();
        let snr = row[4].trim_end_matches('*');
        assert_eq!(*json, format!("{{\"file\": \"{}\", \"index\": {}, \"message\": \"{}\", \"snr\": {snr}, \"dt\": {}, \"freq\": {}, \"sync\": {}, \"quality\": {}, \"extra_deep\": {}, \"expected\": false}}",
            row[0], row[1], row[2], row[5], row[6], row[3], row[8], snr != row[4]));
    }
    assert!(full[1].ends_with("\"extra_deep\": false, \"expected\": false, \"caller\": {\"callsign\": \"G0FHM\", \"country\": \"England\", \"prefix\": \"G\", \"continent\": \"EU\", \
\"cq_zone\": 14, \"itu_zone\": 27, \"latitude\": 52.77, \"longitude\": -1.47, \"utc_offset\": 0, \"wae_only\": false}}"), "{}", full[1]);
    assert_eq!(code("decode", &[RECORDING, &format!("--cty.dat={}", folder.at("missing.dat"))]), 1);
    let silent = folder.at("silent.wav");
    fs::write(&silent, Wav { sample_rate: 12000, samples: vec![0; SLOT_SAMPLES] }.to_bytes()).unwrap();
    assert_eq!(text(run("decode", &[&silent, "2", "--json"], "")), "");
    let odd = Message { text: "a\"b\\c\u{1}".into(), snr: -3, time_offset: -0.01, frequency: 0.5, sync: 0.0, quality: 0.125, apriori_type: 0, extra_deep: true, expected: false };
    assert_eq!(odd.to_json(None, None, None), r#"{"message": "a\"b\\c\u0001", "snr": -3, "dt": -0.0, "freq": 0.5, "sync": 0.0, "quality": 0.12, "extra_deep": true, "expected": false}"#);
}

#[test]
fn many_messages() {
    let folder = Folder::new("many");
    let wav = folder.at("many.wav");
    const INPUT: &str = "CQ G0ABC IO91\r\n\nK1ABC W9XYZ -05\n";
    assert!(run("encode", &["multift8", "-cr12000", "--baseband=1000", "--spacing", "100", &wav, "-"], INPUT).status.success());
    let output = text(run("decode", &[&wav, "2"], ""));
    let row = |line: &str| line.split(", ").enumerate().filter(|(i, _)| [2, 6].contains(i)).map(|(_, v)| v).collect::<Vec<_>>().join(" ");
    let mut found: Vec<String> = output.lines().skip(1).map(row).collect();
    found.sort();
    assert_eq!(found, ["CQ G0ABC IO91 1000.0", "K1ABC W9XYZ -05 1100.0"]);
    let file = run("encode", &["multift8", "-", "-"], INPUT).stdout;
    assert_eq!((&file[22..24], &file[24..28]), (&2u16.to_le_bytes()[..], &48000u32.to_le_bytes()[..]));
}

#[test]
fn exit_codes() {
    let folder = Folder::new("codes");
    let (wav, x) = (folder.at("text.wav"), folder.at("x.wav"));
    fs::write(&wav, "no WAV file, but some text").unwrap();
    fs::write(folder.at("empty.txt"), "\n\n").unwrap();
    fs::write(folder.at("long.txt"), format!("CQ G0ABC IO91\n{}", "X".repeat(38))).unwrap();
    const CQ: &str = "CQ G0ABC IO91";
    let (no_folder, missing) = (folder.at("missing/x.wav"), folder.at("missing.txt"));
    let decode: [(&[&str], i32); 10] = [(&[&wav, "1", "--extra-deep"], 2), (&[], 2), (&["--nonsense", "x.wav"], 2), (&["--refine-fix=1", "x.wav"], 2), (&[&wav, "4"], 2), (&[&wav], 1),
        (&[&missing], 1), (&[&wav, "--threads", "0"], 2), (&[&wav, "--threads=x"], 2), (&[&wav, "--threads"], 2)];
    for (args, expected) in decode { assert_eq!(code("decode", args), expected, "{args:?}"); }
    let (long, empty) = (folder.at("long.txt"), folder.at("empty.txt"));
    let encode: [(&[&str], i32); 15] = [(&[], 2), (&["nonsense"], 2), (&["--help"], 0), (&["ft8", "--help"], 0), (&["ft8", &x], 1),
        (&["ft8", "-r", "8000", &x, CQ], 1), (&["ft8", "-b", "high", &x, CQ], 1), (&["ft8", &wav, CQ], 1), (&["ft8", "--spacing", "5", &x, CQ], 1),
        (&["ft8", &x, CQ, "-b"], 1), (&["ft8", &x, "THIS TEXT IS TOO LONG"], 51), (&["multift8", &x, &long], 51),
        (&["ft8", &no_folder, CQ], 60), (&["multift8", &x, &missing], 70), (&["multift8", &x, &empty], 255)];
    for (args, expected) in encode { assert_eq!(code("encode", args), expected, "{args:?}"); }
    assert!(!fs::exists(&x).unwrap());
}
