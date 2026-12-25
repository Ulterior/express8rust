// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! From the text of a message to its audio.

use std::{error, fmt};

use crate::constants::*;
use crate::gfsk::pulse;
use crate::ldpc_code;
use crate::message;

/// The message cannot be sent exactly as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageError {
    /// The message.
    pub message: String,
    /// What a receiver would show, if anything.
    pub sent: Option<String>,
}

impl fmt::Display for MessageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sent = self.sent.as_deref().unwrap_or("");
        writeln!(f, "cannot encode message")?;
        writeln!(f, "input message ({} chars): {}", self.message.chars().count(), self.message)?;
        write!(f, "what FT8 can encode ({} chars): {sent}", sent.len())
    }
}

impl error::Error for MessageError {}

/// The 79 tones, 0 to 7, of a message. Fails if FT8 cannot send it exactly.
///
/// ```
/// assert_eq!(express8rust::tones("CQ G0ABC IO91").unwrap()[..7], [3, 1, 4, 0, 6, 5, 2]);
/// assert_eq!(express8rust::tones("HELLO WORLD THIS IS LY1H").unwrap_err().sent.unwrap(), "HELLO WORLD T");
/// ```
pub fn tones(message: &str) -> Result<[u8; SYMBOLS], MessageError> {
    let bits = message::pack_exactly(message).map_err(|sent| MessageError { message: message.into(), sent })?;
    Ok(ldpc_code::tones(bits))
}

/// The audio of a message: 12.64 s of samples from -1 to 1. Start them 0.5 s after the slot boundary. The frequency is that
/// of the lowest tone in Hz. Fails if FT8 cannot send the message exactly.
///
/// # Panics
///
/// If the sample rate is below 100 per second, twice the bandwidth of a signal.
pub fn encode(message: &str, frequency: f64, sample_rate: u32) -> Result<Vec<f32>, MessageError> {
    assert!(sample_rate as f32 >= 2.0*TONES as f32*BAUD, "the sample rate is too low: {sample_rate}");
    let tones = tones(message)?;
    let n = (sample_rate as f32/BAUD) as usize;               // samples per symbol
    let pulses: Vec<f64> = (0..PULSE_SYMBOLS*n)
        .map(|i| TWO_PI/n as f64*pulse((i + 1) as f64/n as f64 - PULSE_SYMBOLS as f64/2.0)).collect();
    let (carrier, mut phase) = (TWO_PI*frequency/sample_rate as f64, 0.0f64);
    let mut audio = Vec::with_capacity(SYMBOLS*n);
    for s in 0..SYMBOLS {
        let [left, tone, right] = [tones[s.saturating_sub(1)], tones[s], tones[(s + 1).min(SYMBOLS - 1)]].map(f64::from);
        for u in 0..n {
            audio.push(phase.sin() as f32);
            phase = (phase + carrier + right*pulses[u] + tone*pulses[n + u] + left*pulses[2*n + u])%TWO_PI;
        }
    }
    let ramp = (n as f64/RAMP_FRACTION as f64).round() as usize;
    let last = audio.len() - ramp;
    for i in 0..ramp {
        let c = (TWO_PI*i as f64/(2*ramp) as f64).cos();
        audio[i] *= ((1.0 - c)/2.0) as f32;
        audio[last + i] *= ((1.0 + c)/2.0) as f32;
    }
    Ok(audio)
}
