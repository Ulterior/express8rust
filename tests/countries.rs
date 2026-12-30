// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The country of the station that sends a message.

use express8rust::{Countries, Country};

#[test]
fn senders() {
    for (message, sender) in [("CQ LY1H KO24", "LY1H"), ("CQ DX LY1H KO24", "LY1H"), ("CQ 123 LY1H KO24", "LY1H"), ("LY1H DL1ABC -12", "DL1ABC"),
        ("<...> I8OHQ +03", "I8OHQ"), ("OH2BH <PJ4/K1ABC> 73", "PJ4/K1ABC"), ("K1ABC RR73; W9XYZ <KH1/KH7Z> -08", "KH1/KH7Z"),
        ("TU; W9XYZ G1ABC R 579 MA", "G1ABC"), ("DE LY1H KO24", "LY1H")] {
        assert_eq!(Countries::sender_of(message), Some(sender), "{message}");
    }
    for message in ["CQ <...> KO24", "LY1H <...> RR73", "TNX BOB 73 GL", "", "TU;", "<>", "\u{142} \u{143}"] {
        assert_eq!(Countries::sender_of(message), None, "{message}");
    }
}

#[test]
fn countries() {
    let countries = Countries::read("cty.dat").unwrap();
    for (callsign, country) in [("LY1H/P", "Lithuania"), ("KH6/LY1H", "Hawaii"), ("LY1H/QRP", "Lithuania"), ("W1MA/1MA", "United States"), ("UA9ABC", "Asiatic Russia"),
        ("IT9ABC", "Sicily"), ("KG4AA", "Guantanamo Bay"), ("KG4ABC", "United States"), ("4U1UN", "United Nations HQ")] {
        assert_eq!(countries.find(callsign).unwrap().name, country, "{callsign}");
    }
    for callsign in ["LY1H/MM", "Q1ABC", "", "/", "LY\u{160}"] { assert_eq!(countries.find(callsign), None, "{callsign}"); }
}

#[test]
fn prefixes_that_differ_from_their_country() {
    let small = Countries::new("Somewhere:  15:  29:  EU:   10.50:   20.25:    3.5:  *S1:\n    S1,=S1ABC(7)[8]<-1.5/-30.0>{NA}~-2.0~,S2[50];\n").unwrap();
    let usual = Country { name: "Somewhere".into(), prefix: "S1".into(), continent: "EU".into(), cq_zone: 15, itu_zone: 29, latitude: 10.5, longitude: -20.25,
        utc_offset: -3.5, wae_only: true };
    assert_eq!(small.find("S1AB").unwrap(), usual);
    assert_eq!(small.find("S2AB").unwrap(), Country { itu_zone: 50, ..usual.clone() });
    assert_eq!(small.find("S1ABC").unwrap(),
        Country { continent: "NA".into(), cq_zone: 7, itu_zone: 8, latitude: -1.5, longitude: 30.0, utc_offset: 2.0, ..usual });
    assert!(Countries::new("some other text").is_none());
}
