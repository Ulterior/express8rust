// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Messages that are expected from the slots before are found, and only if they are there.

use express8rust::{DecodeOptions, Decoder, Memory, Message, SAMPLE_RATE, SLOT_SAMPLES, encode};

const LEVEL: f64 = 0.05;                                      // of the noise
const STRONG: f64 = -5.0;                                     // dB
const WEAK: f64 = -25.5;                                      // far too weak for the decoder

/// Makes slots of noise with signals.
struct Air {
    state: u64,
}

impl Air {
    fn random(&mut self) -> f64 {
        self.state = self.state*48271%2147483647;
        self.state as f64/2147483647.0
    }
    fn slot(&mut self, signals: &[(&str, f64, f64)]) -> Vec<f32> {
        let mut slot: Vec<f32> = (0..SLOT_SAMPLES).map(|_| (LEVEL*(-2.0*self.random().ln()).sqrt()*(std::f64::consts::TAU*self.random()).cos()) as f32).collect();
        for (text, frequency, snr) in signals {
            let amplitude = LEVEL*(2.0*10f64.powf(snr/10.0)*2500.0/6000.0).sqrt();
            let signal = encode(text, *frequency, SAMPLE_RATE).unwrap();
            for (sum, v) in slot[6000..].iter_mut().zip(signal) { *sum += amplitude as f32*v; }
        }
        slot
    }
}

fn texts(messages: &[Message]) -> String {
    messages.iter().map(|m| format!("{}{}", m.text, if m.expected { " +" } else { "" })).collect::<Vec<_>>().join(", ")
}

/// Decodes slots that follow each other, with one signal in each of them or none. Returns the texts of each, those that were expected with a +.
fn run(slots: &[&[(&str, f64, f64)]]) -> Vec<String> {
    let (mut air, mut decoder, mut memory) = (Air { state: 11 }, Decoder::new(), Memory::new());
    let decode = |(i, signals): (usize, &&[(&str, f64, f64)])| texts(&decoder.decode_next(&air.slot(signals), &DecodeOptions::default(), &mut memory, 100 + i as i64));
    slots.iter().enumerate().map(decode).collect()
}

#[test]
fn a_station_that_has_faded_is_found_until_it_is_gone() {
    let found = run(&[&[("CQ LY1H KO24", 1000.0, STRONG)], &[], &[("CQ LY1H KO24", 1001.0, WEAK)], &[], &[]]);
    assert_eq!(found, ["CQ LY1H KO24", "", "CQ LY1H KO24 +", "", ""]);
}

/// Also with another report, and on the frequency of the partner.
#[test]
fn the_next_steps_of_a_contact() {
    let found = run(&[&[("CQ LY1H KO24", 1000.0, STRONG)], &[("LY1H K1ABC FN42", 1500.0, STRONG)], &[("K1ABC LY1H -13", 1000.0, WEAK)],
        &[("LY1H K1ABC R-07", 1500.0, WEAK)], &[("K1ABC LY1H RR73", 1500.0, WEAK)], &[("LY1H K1ABC R-09", 1500.0, WEAK)]]);
    assert_eq!(found, ["CQ LY1H KO24", "LY1H K1ABC FN42", "K1ABC LY1H -13 +", "LY1H K1ABC R-07 +", "K1ABC LY1H RR73 +", "LY1H K1ABC R-09 +"]);
}

#[test]
fn another_text_of_the_same_station_is_not_taken_for_the_expected_one() {
    assert_eq!(run(&[&[("CQ LY1H KO24", 1000.0, STRONG)], &[], &[("K9XYZ LY1H -03", 1000.0, WEAK)]]), ["CQ LY1H KO24", "", ""]);
}

#[test]
fn it_can_be_cleared() {
    let (mut air, mut decoder, mut memory, options) = (Air { state: 5 }, Decoder::new(), Memory::new(), DecodeOptions::default());
    let (strong, weak) = (air.slot(&[("CQ LY1H KO24", 1000.0, STRONG)]), air.slot(&[("CQ LY1H KO24", 1000.0, WEAK)]));
    assert_eq!(texts(&decoder.decode_next(&strong, &options, &mut memory, 7)), "CQ LY1H KO24");
    assert!(decoder.decode(&weak, &options).is_empty());      // it does not know the memory
    memory.clear();
    assert!(decoder.decode_next(&weak, &options, &mut memory, 9).is_empty());
}

#[test]
fn threads_do_not_change_the_result() {
    let (mut air, options) = (Air { state: 3 }, DecodeOptions::default());
    let slots = [air.slot(&[("CQ LY1H KO24", 1000.0, STRONG), ("CQ K1ABC FN42", 1500.0, STRONG), ("CQ G4ABC IO91", 2000.0, STRONG)]), air.slot(&[]),
        air.slot(&[("CQ LY1H KO24", 1000.0, WEAK), ("CQ K1ABC FN42", 1500.0, WEAK)])];
    let decode = |threads: usize| -> Vec<Vec<Message>> {
        let (mut decoder, mut memory) = (Decoder::with_threads(threads), Memory::new());
        slots.iter().enumerate().map(|(i, slot)| decoder.decode_next(slot, &options, &mut memory, i as i64)).collect()
    };
    assert_eq!(decode(1), decode(4));
}

#[test]
fn any_slot_number_and_no_signal() {
    let strong = Air { state: 7 }.slot(&[("CQ LY1H KO24", 1000.0, STRONG)]);
    for samples in [vec![], vec![0.0; SLOT_SAMPLES]] {
        let (mut decoder, mut memory, options) = (Decoder::new(), Memory::new(), DecodeOptions::default());
        decoder.decode_next(&strong, &options, &mut memory, -2);
        assert!(decoder.decode_next(&samples, &options, &mut memory, 0).is_empty());
    }
}
