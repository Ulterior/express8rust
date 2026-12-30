// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Messages as JSON objects on one line, as the decoder program prints them with --json.

use std::fmt::Write;

use crate::{Countries, Message};

impl Message {
    /// The message as a JSON object. file: name of the recording. index: number of the message. countries: to add who sends the
    /// message. Each of them can be left out.
    pub fn to_json(&self, file: Option<&str>, index: Option<usize>, countries: Option<&Countries>) -> String {
        let mut json = String::from("{");
        if let Some(file) = file { json += &format!("\"file\": {}, ", quoted(file)); }
        if let Some(index) = index { json += &format!("\"index\": {index}, "); }
        json += &format!("\"message\": {}, \"snr\": {}, \"dt\": {:.1}, \"freq\": {:.1}, ", quoted(&self.text), self.snr, self.time_offset, self.frequency);
        json += &format!("\"sync\": {:.1}, \"quality\": {:.2}, \"extra_deep\": {}, \"expected\": {}", self.sync, self.quality, self.extra_deep, self.expected);
        if let Some((countries, sender)) = countries.zip(Countries::sender_of(&self.text)) {
            json += &format!(", \"caller\": {{\"callsign\": {}", quoted(sender));
            if let Some(c) = countries.find(sender) {
                json += &format!(", \"country\": {}, \"prefix\": {}, \"continent\": {}, ", quoted(&c.name), quoted(&c.prefix), quoted(&c.continent));
                json += &format!("\"cq_zone\": {}, \"itu_zone\": {}, \"latitude\": {:.2}, \"longitude\": {:.2}, ", c.cq_zone, c.itu_zone, c.latitude, c.longitude);
                json += &format!("\"utc_offset\": {}, \"wae_only\": {}", c.utc_offset, c.wae_only);
            }
            json.push('}');
        }
        json + "}"
    }
}

fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => quoted.extend(['\\', c]),
            '\0'..='\x1f' => { let _ = write!(quoted, "\\u{:04x}", c as u32); }
            _ => quoted.push(c),
        }
    }
    quoted + "\""
}
