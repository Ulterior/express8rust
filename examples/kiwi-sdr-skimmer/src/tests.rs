// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! What the program does without a receiver.

use super::*;

#[test]
fn addresses() {
    for (text, host, port, is_secure) in [
        ("sa4bna.hopto.org:8073", "sa4bna.hopto.org", 8073, false),
        ("sa4bna.hopto.org", "sa4bna.hopto.org", 8073, false),
        ("http://sa4bna.hopto.org", "sa4bna.hopto.org", 80, false),
        (" http://10.0.0.1:8074/?f=14074usb ", "10.0.0.1", 8074, false),
        ("https://dm0ess.de", "dm0ess.de", 443, true),
        ("wss://dm0ess.de:8073/x", "dm0ess.de", 8073, true),
    ] {
        let receiver = Receiver::parse(text).unwrap();
        assert_eq!((receiver.host.as_str(), receiver.port, receiver.is_secure), (host, port, is_secure));
    }
    for text in ["", "two words", "host:0", "host:70000", "host:80x", "host:", "http://", "ftp://host"] { assert_eq!(Receiver::parse(text), None, "{text}"); }
}

#[test]
fn the_list_has_only_addresses() {
    let text = fs::read_to_string("kiwi_receivers.txt").unwrap();
    let lines: Vec<&str> = text.lines().filter(|line| !line.starts_with(COMMENT)).collect();
    assert!(lines.len() > 800);
    let mut labels: Vec<String> = lines.iter().map(|line| Receiver::parse(line).unwrap().label()).collect();
    labels.sort();
    labels.dedup();
    assert_eq!(labels.len(), lines.len());
}

#[test]
fn delay() {
    let mut finder = DelayFinder::default();
    assert_eq!(finder.add("a", 0.0, &[0.9, 1.0], 0), None);                      // too few
    assert_eq!(finder.add("a", 0.0, &[1.1, 1.0, 3.0], 0), Some(1.0));            // the median: one station is wrong
    assert_eq!(finder.add("a", 1.0, &[0.02, -0.03, 0.0], 0), None);              // corrected
    assert_eq!(finder.add("b", 0.0, &[], 0), None);                              // another receiver, without messages
    assert_eq!(finder.add("b", 0.0, &[], 0), Some(2.5));                         // so it may be very late
    assert_eq!(finder.add("b", 2.5, &[], 0), None);
    assert_eq!(finder.add("b", 2.5, &[], 0), Some(0.0));                         // it was not
    assert_eq!(finder.add("c", 0.0, &[], 0), None);
    assert_eq!(finder.add("c", 0.0, &[], 1), None);                           // an expected message: the delay cannot be wrong
    assert_eq!(finder.add("c", 0.0, &[], 0), None);
}

#[test]
fn bands() {
    for (name, khz) in [("20m", 14074.0), ("17M", 18100.0), ("160m", 1840.0)] { assert_eq!(band_khz(name), Some(khz)); }
    for name in ["", "m", "20", "14074", "2m"] { assert_eq!(band_khz(name), None); }
}

#[test]
fn quiet_receivers() {
    let mut quiet = QuietFinder::default();
    let mut add = |receiver, messages: &[usize]| messages.iter().map(|n| quiet.add(receiver, *n)).collect::<Vec<bool>>();
    assert_eq!(add("a", &[0, 0, 0, 0, 1, 0, 0]), [false; 7]);
    assert_eq!(add("b", &[0, 0, 0, 0, 0, 0]), [false, false, false, false, true, false]);        // counted for each receiver alone
}

#[test]
fn dates() {
    assert_eq!(clock(0), ([1970, 1, 1], [0, 0, 0]));
    assert_eq!(clock(951_782_400), ([2000, 2, 29], [0, 0, 0]));
    assert_eq!(clock(1_798_761_599), ([2026, 12, 31], [23, 59, 59]));
    assert_eq!(clock(1_798_761_600), ([2027, 1, 1], [0, 0, 0]));
}
