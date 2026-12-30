// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! FT8 decoder and encoder: decodes 15-second recordings, makes signals and draws spectrograms.
//!
//! ```no_run
//! use express8rust::{DecodeOptions, Decoder, Wav, encode};
//!
//! let mut decoder = Decoder::new();              // keep it from slot to slot: it remembers callsigns
//!
//! let slot = Wav::read("slot.wav")?;             // 12000 samples per second, mono, 16-bit
//! for m in decoder.decode(&slot.samples, &DecodeOptions::default()) {
//!     println!("{} {:.1} {:.0} {}", m.snr, m.time_offset, m.frequency, m.text);
//! }
//!
//! let audio = encode("CQ G0ABC IO91", 1500.0, 48000)?;
//! std::fs::write("cq.wav", Wav::create(48000, &[audio]))?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

// arithmetic is written in the way of the formulas: tight products between spaced sums
#![allow(clippy::needless_range_loop, clippy::precedence, clippy::too_many_arguments)]

mod band;
mod baseline;
mod callsigns;
#[allow(missing_docs)]
mod constants;
mod countries;
mod decoder;
mod demodulator;
mod encoder;
mod expected;
mod fft;
mod font;
mod gfsk;
mod json;
mod ldpc_code;
mod ldpc_decoder;
mod ldpc_tables;
mod memory;
mod message;
#[doc(hidden)]
pub mod programs;
mod ranking;
mod search;
mod simd;
mod spectrogram;
mod subtractor;
mod tables;
mod tracker;
mod wav;
mod workers;

pub use callsigns::Callsigns;
pub use countries::{Countries, Country};
pub use decoder::{DecodeOptions, Decoder, Depth, Message, QsoState, Sample, SyncCurve};
pub use encoder::{MessageError, encode, tones};
pub use memory::Memory;
pub use spectrogram::{Level, Spectrogram, SpectrogramOptions};
pub use wav::{Wav, WavError};

/// Samples per second of the recordings.
pub const SAMPLE_RATE: u32 = constants::SAMPLE_RATE as u32;
/// Samples of a slot of 15 s.
pub const SLOT_SAMPLES: usize = constants::SLOT_SAMPLES;
