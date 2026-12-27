// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Reads and writes 16-bit WAV files.

use std::path::Path;
use std::{error, fmt, fs, io};

use crate::constants::*;

/// The contents of a WAV file with one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wav {
    /// Samples per second.
    pub sample_rate: u32,
    /// The samples.
    pub samples: Vec<i16>,
}

/// Why a WAV file was not read.
#[derive(Debug)]
pub enum WavError {
    /// The file cannot be read.
    Io(io::Error),
    /// It is not a WAV file, or not one with a single channel of 16 bits.
    Format(&'static str),
}

impl fmt::Display for WavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Format(what) => f.write_str(what),
        }
    }
}

impl error::Error for WavError {}

impl From<io::Error> for WavError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl Wav {
    /// Reads a WAV file with one channel.
    pub fn read(path: impl AsRef<Path>) -> Result<Self, WavError> {
        Self::parse(&fs::read(path)?)
    }

    /// Reads the bytes of a WAV file with one channel.
    pub fn parse(file: &[u8]) -> Result<Self, WavError> {
        let mut rest = match file.split_first_chunk::<WAV_RIFF_LEN>() {
            Some((start, rest)) if start.starts_with(WAV_RIFF) && start.ends_with(WAV_WAVE) => rest,
            _ => return Err(WavError::Format("not a WAV file")),
        };
        let mut format = None;
        let mut samples = Vec::new();
        while let Some((&[a, b, c, d, s0, s1, s2, s3], body)) = rest.split_first_chunk::<WAV_CHUNK_LEN>() {
            let size = u32::from_le_bytes([s0, s1, s2, s3]) as usize;
            match (&[a, b, c, d], body) {
                (WAV_FMT, &[_, _, c0, c1, r0, r1, r2, r3, _, _, _, _, _, _, b0, b1, ..]) => {
                    format = Some((u16::from_le_bytes([c0, c1]), u32::from_le_bytes([r0, r1, r2, r3]), u16::from_le_bytes([b0, b1])));
                }
                (WAV_DATA, _) => {
                    let data = &body[..size.min(body.len())];
                    samples = data.chunks_exact(SAMPLE_BYTES as usize).map(|v| i16::from_le_bytes([v[0], v[1]])).collect();
                    break;
                }
                _ => {}
            }
            rest = body.get(size.saturating_add(size%2)..).unwrap_or(&[]);
        }
        match format {
            Some((WAV_MONO, sample_rate, SAMPLE_BITS)) => Ok(Self { sample_rate, samples }),
            Some(_) => Err(WavError::Format("need mono 16-bit PCM")),
            None => Err(WavError::Format("no fmt chunk")),
        }
    }

    /// Makes the bytes of a WAV file from samples from -1 to 1. Shorter channels are filled up with silence.
    ///
    /// # Panics
    ///
    /// If there are more samples than fit into a WAV file, which are 4 GB.
    pub fn create(sample_rate: u32, channels: &[impl AsRef<[f32]>]) -> Vec<u8> {
        let count = channels.iter().map(|channel| channel.as_ref().len()).max().unwrap_or(0);
        let mut file = start(sample_rate, channels.len(), count);
        for i in 0..count {
            for channel in channels {
                let sample = channel.as_ref().get(i).copied().unwrap_or(0.0);
                file.extend(((sample.clamp(-1.0, 1.0)*SAMPLE_MAX) as i16).to_le_bytes());
            }
        }
        file
    }

    /// Makes the bytes of the file.
    ///
    /// # Panics
    ///
    /// If there are more samples than fit into a WAV file, which are 4 GB.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut file = start(self.sample_rate, WAV_MONO as usize, self.samples.len());
        for sample in &self.samples { file.extend(sample.to_le_bytes()); }
        file
    }
}

/// A file with its header, and room for the samples.
fn start(sample_rate: u32, channels: usize, count: usize) -> Vec<u8> {
    let frame = channels*SAMPLE_BYTES as usize;
    let size = u32::try_from(count*frame).ok().filter(|size| *size <= u32::MAX - WAV_HEADER_LEN).expect("too long for a WAV file");
    let mut file = Vec::with_capacity(WAV_HEADER_LEN as usize + size as usize);
    file.extend(WAV_RIFF);
    file.extend((WAV_HEADER_LEN - WAV_CHUNK_LEN as u32 + size).to_le_bytes());
    file.extend(WAV_WAVE);
    file.extend(WAV_FMT);
    file.extend(WAV_FMT_LEN.to_le_bytes());
    file.extend(WAV_PCM.to_le_bytes());
    file.extend((channels as u16).to_le_bytes());
    file.extend(sample_rate.to_le_bytes());
    file.extend((sample_rate*frame as u32).to_le_bytes());
    file.extend((frame as u16).to_le_bytes());
    file.extend(SAMPLE_BITS.to_le_bytes());
    file.extend(WAV_DATA);
    file.extend(size.to_le_bytes());
    file
}
