// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The address of a receiver.

use crate::constants::*;

/// A KiwiSDR receiver on the internet.
#[derive(Clone, Debug, PartialEq)]
pub struct Receiver {
    pub host: String,
    pub port: u16,
    pub is_secure: bool,
    /// Its address had a port.
    pub has_port: bool,
}

impl Receiver {
    /// An address as in the browser. With http:// and no port it means port 80; a bare host the KiwiSDR's own port. What follows
    /// the port, as in links copied from a receiver's page, is ignored. None if it is no address.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let scheme = SCHEMES.iter().find_map(|(scheme, is_secure)| text.strip_prefix(scheme).map(|rest| (rest, *is_secure)));
        let (rest, is_secure) = scheme.unwrap_or((text, false));
        let is_end = |c: char| matches!(c, '/' | '?' | '#');
        let (place, _) = rest.split_at(rest.find(is_end).unwrap_or(rest.len()));
        let (host, port) = place.split_once(':').map_or((place, None), |(host, port)| (host, Some(port)));
        if host.is_empty() || host.contains(char::is_whitespace) { return None; }
        let usual = if is_secure { HTTPS_PORT } else if scheme.is_some() { HTTP_PORT } else { KIWI_PORT };
        let port = match port {
            None => usual,
            Some(digits) if digits.len() <= PORT_DIGITS && digits.bytes().all(|b| b.is_ascii_digit()) => digits.parse().ok().filter(|port| *port > 0)?,
            Some(_) => return None,
        };
        Some(Self { host: host.into(), port, is_secure, has_port: place.contains(':') })
    }

    pub fn label(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    pub fn is_same(&self, other: &Self) -> bool {
        (&self.host, self.port, self.is_secure) == (&other.host, other.port, other.is_secure)
    }
}
