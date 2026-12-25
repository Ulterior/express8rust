// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Messages, and the encoder.

use express8rust::{Callsigns, DecodeOptions, Decoder, Depth, SAMPLE_RATE, SLOT_SAMPLES, encode, tones};

const MESSAGES: [&str; 46] = [
    "CQ K1ABC FN42", "K1ABC W9XYZ EN37", "W9XYZ K1ABC -11", "K1ABC W9XYZ R-09", "W9XYZ K1ABC RRR", "K1ABC W9XYZ 73",
    "K1ABC W9XYZ RR73", "K1ABC W9XYZ", "K1ABC W9XYZ -35", "K1ABC W9XYZ +49", "CQ DX K1ABC FN42", "CQ 145 K1ABC FN42",
    "CQ TEST K1ABC/R FN42", "W9XYZ K1ABC/R R FN42", "CQ G4ABC/P IO91", "PA9XYZ G4ABC/P RR73", "QRZ K1ABC FN42", "DE K1ABC FN42",
    "K1ABC RR73; W9XYZ <KH1/KH7Z> -08", "K1ABC W9XYZ 6A WI", "W9XYZ K1ABC R 2B EMA", "W9XYZ K1ABC 17B EMA", "W9XYZ K1ABC R 32F DX",
    "K1ABC W9XYZ 579 WI", "W9XYZ K1ABC R 589 MA", "KA1ABC G3AAA 529 0013", "TU; KA0DEF K1ABC R 569 MA",
    "TU; G3AAA K1ABC R 559 X27", "<PA9XYZ> <G4ABC/P> 590003 IO91NP", "<G4ABC/P> <PA9XYZ> R 570007 JO22DB", "CQ PJ4/K1ABC",
    "PJ4/K1ABC <W9XYZ>", "W9XYZ <PJ4/K1ABC> -11", "<W9XYZ> PJ4/K1ABC RRR", "PJ4/K1ABC <W9XYZ> 73", "<W9XYZ> YW18FIFA RR73",
    "<W9XYZ> KA1ABC/7", "K1ABC FN42 37", "PJ4/K1ABC 37", "K1ABC/VE3 37", "KA1ABC/VEX 37", "K1ABC/W12 30", "123456789ABCDEF012",
    "TNX BOB 73 GL", "A", "CQ FOO BAR"];

#[test]
fn every_form_of_message() {
    for message in MESSAGES { assert!(tones(message).is_ok(), "{message}"); }
}

#[test]
fn through_the_air() {
    for (message, frequency, delay) in [("CQ LY1H KO24", 600.0, 0.0), ("W9XYZ K1ABC R 2B EMA", 1300.0, 0.1),
        ("PJ4/K1ABC <W9XYZ> 73", 2000.0, 0.2), ("123456789ABCDEF012", 2700.0, 0.3)] {
        let mut slot = vec![0.0; SLOT_SAMPLES];
        let start = 6000 + (delay*SAMPLE_RATE as f32) as usize;
        let signal = encode(message, frequency, SAMPLE_RATE).unwrap();
        slot[start..start + signal.len()].copy_from_slice(&signal);
        let found = &Decoder::new().decode(&slot, &DecodeOptions { depth: Depth::Fast, ..Default::default() })[0];
        assert_eq!(found.text.replace("<...>", "<W9XYZ>"), message);
        assert!((found.frequency - frequency as f32).abs() < 0.5 && (found.time_offset - delay).abs() < 0.01);
    }
}

#[test]
fn cannot_be_sent() {
    for message in ["", "HELLO WORLD THIS IS LY1H", "K1ABC W9XYZ -05 73", "FFFFFFFFFFFFFFFFFF", "CQ \u{104}\u{10c}\u{118}", "CQ \0", "K1ABC W9XYZ 2Z EMA",
        "<", "<>", "< < >", "K1ABC W9XYZ +99999999999999999999", "K1ABC W9XYZ +9223372036854775807", "\u{1f600}/\u{1f600}"] {
        assert!(tones(message).is_err(), "{message}");
    }
}

#[test]
fn spaces_and_small_letters() {
    assert_eq!(tones("CQ G0ABC IO91"), tones(" cq  g0abc io91 "));
}

#[test]
fn callsign_table_survives_saving() {
    let (mut calls, mut copy) = (Callsigns::new(), Callsigns::new());
    for call in ["K1ABC", "<PJ4/W9XYZ>", "LY1H", "<...>", "K1ABC"] { calls.add(call); }
    assert_eq!(calls.len(), 3);
    assert_eq!(copy.load(&calls.to_string()), 9);
    assert_eq!(copy.to_string(), calls.to_string());
    assert_eq!(copy.load("nonsense\n22 5\n22 5 K1ABC\r\n10 99999 X1X\n"), 1);
    assert_eq!(copy.find(5, 22), "<K1ABC>");
}
