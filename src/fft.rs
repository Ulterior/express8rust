// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The FFTs of the decoder: complex, in single precision, in place, by RustFFT.

use std::sync::{Arc, LazyLock, Mutex};

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftDirection, FftPlanner};

use crate::constants::*;
use crate::simd::{all, load, split, split_reversed, store};
use crate::tables::TABLES;

pub const ZERO: Complex32 = Complex32::new(0.0, 0.0);

/// The planner keeps its plans, so that all decoders share them.
static PLANNER: LazyLock<Mutex<FftPlanner<f32>>> = LazyLock::new(|| Mutex::new(FftPlanner::new()));

/// An FFT with its working memory. Each thread needs its own.
pub struct Transform {
    plan: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
}

impl Transform {
    fn new(length: usize, direction: FftDirection) -> Self {
        let plan = PLANNER.lock().unwrap_or_else(|error| error.into_inner()).plan_fft(length, direction);
        let scratch = vec![ZERO; plan.get_inplace_scratch_len()];
        Self { plan, scratch }
    }
    pub fn forward(length: usize) -> Self {
        Self::new(length, FftDirection::Forward)
    }
    pub fn backward(length: usize) -> Self {
        Self::new(length, FftDirection::Inverse)
    }
    pub fn run(&mut self, z: &mut [Complex32]) {
        self.plan.process_with_scratch(z, &mut self.scratch);
    }
}

// A real sequence of length 2M packed as z(n) = x(2n) + i x(2n+1) has the spectrum
//   X(k) = 1/2 [ Z(k) + Z*(M-k) ] - i/2 e^(-2 pi i k/2M) [ Z(k) - Z*(M-k) ],
// so a complex FFT of half the length and this step replace a real FFT.

/// |X(k)|^2 for k = 1, 2, ... of the 3840 real samples packed in z, times scale. z is overwritten and needs room for
/// one number more.
pub fn power_spectrum(fft: &mut Transform, z: &mut [Complex32], power: &mut [f32], scale: f32) {
    fft.run(&mut z[..SPEC_BINS]);
    z[SPEC_BINS] = z[0];
    let (wr, wi) = (&TABLES.spec_twiddle_r, &TABLES.spec_twiddle_i);
    let (count, factor) = (power.len(), 0.25*scale);
    let mut k = 1;
    while k + LANES - 1 <= count {
        let ((ar, ai), (br, bi)) = (split(z, k), split_reversed(z, SPEC_BINS - k));
        let (c, s, dr, di) = (load(wr, k), load(wi, k), ai + bi, br - ar);
        let (re, im) = (ar + br + (c*dr - s*di), ai - bi + (c*di + s*dr));
        store((re*re + im*im)*all(factor), power, k - 1);
        k += LANES;
    }
    for k in k..=count {
        let (a, b, c, s) = (z[k], z[SPEC_BINS - k], wr[k], wi[k]);
        let (dr, di) = (a.im + b.im, b.re - a.re);
        let (re, im) = (a.re + b.re + (c*dr - s*di), a.im - b.im + (c*di + s*dr));
        power[k - 1] = (re*re + im*im)*factor;
    }
}

/// The bins low ... high - 1, both multiples of 256, of the 192000-point real FFT, from the complex one of half the length.
pub fn real_band(z: &[Complex32], re: &mut [f32], im: &mut [f32], low: usize, high: usize) {
    let (wr, wi) = (&TABLES.band_twiddle_r, &TABLES.band_twiddle_i);
    for k in (low..high).step_by(LANES) {
        let ((ar, ai), (br, bi)) = (split(z, k), split_reversed(z, BAND_FFT/2 - k));
        let (c, s, dr, di) = (load(wr, k), load(wi, k), ai + bi, br - ar);
        store((ar + br + (c*dr - s*di))*all(0.5), re, k);
        store((ai - bi + (c*di + s*dr))*all(0.5), im, k);
    }
}
