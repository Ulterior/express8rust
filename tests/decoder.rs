// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The decoder.

use std::collections::HashMap;
use std::fs;

use express8rust::{DecodeOptions, Decoder, Depth, Message, QsoState, SAMPLE_RATE, SLOT_SAMPLES, Wav, encode};

fn recording(name: &str) -> Vec<i16> {
    Wav::read(format!("tests/recordings/{name}.wav")).unwrap().samples
}
fn at(depth: Depth) -> DecodeOptions {
    DecodeOptions { depth, ..Default::default() }
}
fn slot(message: &str, frequency: f64, start: usize) -> Vec<f32> {
    let mut slot = vec![0.0; SLOT_SAMPLES];
    let signal = encode(message, frequency, SAMPLE_RATE).unwrap();
    slot[start..start + signal.len()].copy_from_slice(&signal);
    slot
}

/// The 54 recordings against the output of express8c.
fn compare(file: &str, options: DecodeOptions) {
    let expected = fs::read_to_string(format!("tests/expected/{file}.txt")).unwrap();
    let mut rows: HashMap<&str, Vec<Vec<&str>>> = HashMap::new();
    for line in expected.lines() {
        let row: Vec<&str> = line.split(", ").collect();
        rows.entry(row[0]).or_default().push(row);
    }
    let files: Vec<_> = fs::read_dir("tests/recordings").unwrap().map(|file| file.unwrap().path()).collect();
    assert_eq!(files.len(), 54);
    for path in files {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let found = Decoder::new().decode(&recording(name), &options);
        let none = Vec::new();
        let rows = rows.get(name).unwrap_or(&none);
        assert_eq!(found.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), rows.iter().map(|row| row[2]).collect::<Vec<_>>(), "{name}");
        for (m, row) in found.iter().zip(rows) {
            let printed = [format!("{:.1}", m.sync), m.snr.to_string(), format!("{:.1}", m.time_offset), format!("{:.1}", m.frequency),
                m.apriori_type.to_string(), format!("{:.2}", m.quality)];
            assert_eq!(m.extra_deep, row[4].ends_with('*'), "{name}: {}", m.text);
            for (printed, expected) in printed.iter().zip(&row[3..]) {
                let (a, b): (f64, f64) = (printed.parse().unwrap(), expected.trim_end_matches('*').parse().unwrap());
                assert!((a - b).abs() < 0.11, "{name}: {} {printed} {expected}", m.text);
            }
        }
    }
}

#[test]
fn same_as_the_c_version_at_depth_1() {
    compare("depth1", at(Depth::Fast));
}
#[test]
fn same_as_the_c_version_at_depth_2() {
    compare("depth2", at(Depth::Normal));
}
#[test]
fn same_as_the_c_version_at_depth_3() {
    compare("depth3", at(Depth::Deep));
}
#[test]
fn same_as_the_c_version_with_extra_deep() {
    compare("depth2extra", DecodeOptions { extra_deep: true, ..at(Depth::Normal) });
    compare("depth3extra", DecodeOptions { extra_deep: true, ..at(Depth::Deep) });
}
#[test]
fn same_as_the_c_version_with_refine_fix() {
    compare("depth2fix", DecodeOptions { refine_fix: true, ..at(Depth::Normal) });
    compare("depth3fix", DecodeOptions { refine_fix: true, ..at(Depth::Deep) });
}

#[test]
fn threads_do_not_change_the_result() {
    let samples = recording("241002_075830");
    for extra_deep in [false, true] {
        let options = DecodeOptions { extra_deep, ..at(Depth::Deep) };
        let one = Decoder::with_threads(1).decode(&samples, &options);
        for threads in [0, 2, 3, 8] { assert_eq!(Decoder::with_threads(threads).decode(&samples, &options), one); }
    }
}

#[test]
fn several_decoders_at_once() {
    let samples = recording("240822_182015");
    let expected = Decoder::new().decode(&samples, &at(Depth::Normal));
    std::thread::scope(|scope| {
        for _ in 0..8 { scope.spawn(|| assert_eq!(Decoder::with_threads(2).decode(&samples, &at(Depth::Normal)), expected)); }
    });
}

#[test]
fn samples_from_minus_one_to_one() {
    let samples = recording("240822_182015");
    let scaled: Vec<f32> = samples.iter().map(|v| *v as f32/32767.0).collect();
    let texts = |messages: Vec<Message>| messages.into_iter().map(|m| (m.text, m.snr)).collect::<Vec<_>>();
    assert_eq!(texts(Decoder::new().decode(&samples, &at(Depth::Normal))), texts(Decoder::new().decode(&scaled, &at(Depth::Normal))));
}

#[test]
fn remembers_callsigns_from_slot_to_slot() {
    let mut decoder = Decoder::new();
    for (sent, shown) in [("W9XYZ <PJ4/K1ABC> -11", "W9XYZ <...> -11"), ("CQ PJ4/K1ABC", "CQ PJ4/K1ABC"),
        ("W9XYZ <PJ4/K1ABC> -11", "W9XYZ <PJ4/K1ABC> -11")] {
        assert_eq!(decoder.decode(&slot(sent, 1000.0, 6000), &at(Depth::Normal))[0].text, shown);
    }
}

/// Normally distributed numbers, always the same.
fn noise(seed: u64) -> impl Iterator<Item = f64> {
    let mut state = seed;
    let mut uniform = move || {
        state = state.wrapping_add(0x9e3779b97f4a7c15);
        let z = (state ^ state >> 30).wrapping_mul(0xbf58476d1ce4e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d049bb133111eb);
        ((z ^ z >> 31) >> 11) as f64/(1u64 << 53) as f64
    };
    std::iter::repeat_with(move || (-2.0*(1.0 - uniform()).ln()).sqrt()*(std::f64::consts::TAU*uniform()).cos())
}

#[test]
fn apriori_information_finds_weaker_signals() {
    const LEVEL: f64 = 0.05;
    const SNR: f64 = -22.5;
    let amplitude = LEVEL*(2.0*10f64.powf(SNR/10.0)*2500.0/6000.0).sqrt();
    let known = DecodeOptions { apriori: true, my_call: "LY1H".into(), his_call: "K1ABC".into(), qso_state: QsoState::RogerReport, ..Default::default() };
    let (mut without, mut with) = ([0; 2], [0; 2]);
    let mut noise = noise(7);
    for i in 0..24 {
        let signal = slot("LY1H K1ABC RR73", 1490.0 + i as f64, 6000);
        let samples: Vec<f32> = signal.iter().zip(&mut noise).map(|(v, n)| (amplitude**v as f64 + LEVEL*n) as f32).collect();
        for (n, extra_deep) in [false, true].into_iter().enumerate() {
            without[n] += Decoder::new().decode(&samples, &DecodeOptions { extra_deep, ..Default::default() }).len();
            let found = Decoder::new().decode(&samples, &DecodeOptions { extra_deep, ..known.clone() });
            with[n] += found.iter().filter(|m| m.text == "LY1H K1ABC RR73").count();
        }
    }
    // The first stage fails without it. If the last one then skipped these signals, only half of them would be found.
    assert!(with[0] > without[0] + 2 && with[0] >= 15, "{with:?} with, {without:?} without");
    assert!(with[1] > without[1] + 2 && with[1] >= 18, "{with:?} with, {without:?} without");
}

#[test]
fn no_signal() {
    let clicks = (0..180000).map(|i| if i%7919 == 0 { i16::MAX } else { 0 }).collect();
    for samples in [vec![0i16; 180000], vec![], vec![9; 500], vec![i16::MAX; 200000], clicks] {
        for depth in [Depth::Fast, Depth::Normal, Depth::Deep] {
            for extra_deep in [false, true] {
                let options = DecodeOptions { depth, extra_deep, refine_fix: true, ..Default::default() };
                assert_eq!(Decoder::new().decode(&samples, &options), []);
            }
        }
    }
    for value in [f32::NAN, f32::INFINITY, f32::MAX] {
        for extra_deep in [false, true] { Decoder::new().decode(&vec![value; 180000], &DecodeOptions { extra_deep, ..at(Depth::Deep) }); }
    }
}

#[test]
fn band_limits() {
    let samples = recording("240822_182015");
    let band = |low_frequency, high_frequency| DecodeOptions { low_frequency, high_frequency, ..Default::default() };
    let part = Decoder::new().decode(&samples, &band(800, 1100));
    assert!(part.iter().any(|m| m.text == "UA3LID RW3DW KO84"));
    assert!(part.iter().all(|m| (797.0..=1103.0).contains(&m.frequency)));
    for (low, high) in [(0, 100000), (100, 100), (4910, 4910), (-500, -400), (9000, 9050), (2000, 1000), (i32::MIN, i32::MAX), (i32::MAX, i32::MIN)] {
        Decoder::new().decode(&samples, &band(low, high));
    }
}
