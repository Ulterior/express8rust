// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! What is computed once and then only read, by every decoder and thread.

use std::sync::LazyLock;

use crate::constants::*;
use crate::ldpc_tables::CHECKS;
use crate::simd::f32x4;

pub static TABLES: LazyLock<Tables> = LazyLock::new(Tables::new);

pub struct Tables {
    // ---- the LDPC code: see ldpc_code ------------------------------------------------------
    /// The bit at place t of check m: check_bit[t*CHECK_PAD + m]. Where there is none, it is bit LDPC_N, which is always 0.
    pub check_bit: [u8; EDGES],
    /// Is there such a bit?
    pub check_has: [bool; EDGES],
    /// The three checks of each bit, as places in tables like check_bit.
    pub bit_edge: [[u16; BIT_PAD]; BIT_CHECKS],

    // ---- demodulation ----------------------------------------------------------------------
    /// The Costas tones at 200 samples per second, shifted by each frequency offset that is tried.
    pub costas_r: Vec<Vec<f32>>,
    pub costas_i: Vec<Vec<f32>>,
    /// e^(-2 pi i a k/32), a = 0 ... 3 for each k = 0 ... 7
    pub tone_twiddle: [(f32x4, f32x4); TONES],
    pub taper: Vec<f32>,

    // ---- spectra ---------------------------------------------------------------------------
    /// e^(-2 pi i k/3840)
    pub spec_twiddle_r: Vec<f32>,
    pub spec_twiddle_i: Vec<f32>,
    /// e^(-2 pi i k/192000)
    pub band_twiddle_r: Vec<f32>,
    pub band_twiddle_i: Vec<f32>,
    /// Window of the spectra for the noise baseline.
    pub base_window: Vec<f32>,
}

/// e^(-2 pi i k/n)
fn turn(k: usize, n: usize) -> (f32, f32) {
    let phase = TWO_PI*k as f64/n as f64;
    (phase.cos() as f32, -phase.sin() as f32)
}

pub fn nuttall_window(length: usize) -> Vec<f64> {
    let term = |i, k: usize| NUTTALL[k]*(k as f64*TWO_PI*i as f64/length as f64).cos();
    (0..length).map(|i| (0..NUTTALL.len()).map(|k| term(i, k)).sum()).collect()
}

impl Tables {
    fn new() -> Self {
        let (mut check_bit, mut check_has) = ([LDPC_N as u8; EDGES], [false; EDGES]);
        let mut bit_edge = [[EDGES as u16; BIT_PAD]; BIT_CHECKS];             // the place that is always 0
        let mut count = [0; LDPC_N];
        for (m, bits) in CHECKS.iter().enumerate() {
            for (t, bit) in bits.iter().map(|bit| bit - 1).enumerate() {
                let edge = t*CHECK_PAD + m;
                check_bit[edge] = bit as u8;
                check_has[edge] = true;
                bit_edge[count[bit]][bit] = edge as u16;
                count[bit] += 1;
            }
        }
        let costas = |part: fn(f64) -> f64| -> Vec<Vec<f32>> {
            let phase = |f: usize, i: usize| {
                let (tone, j) = (COSTAS[i/DOWN_SYMBOL] as f64, (i%DOWN_SYMBOL) as f64);
                let shift = (f as f64 - (FREQ_OFFSETS/2) as f64)*FREQ_STEP as f64;
                TWO_PI*(tone*j/DOWN_SYMBOL as f64 + shift*j*DOWN as f64/SAMPLE_RATE as f64)
            };
            (0..FREQ_OFFSETS).map(|f| (0..COSTAS_LEN*DOWN_SYMBOL).map(|i| part(phase(f, i)) as f32).collect()).collect()
        };
        let window = nuttall_window(SPEC_FFT);
        let sum: f64 = window.iter().sum();
        let (spec_twiddle_r, spec_twiddle_i) = (0..SPEC_BINS + LANES).map(|k| turn(k, SPEC_FFT)).unzip();
        let (band_twiddle_r, band_twiddle_i) = (0..BAND_MAX_BIN).map(|k| turn(k, BAND_FFT)).unzip();
        Self {
            check_bit,
            check_has,
            bit_edge,
            costas_r: costas(f64::cos),
            costas_i: costas(f64::sin),
            tone_twiddle: std::array::from_fn(|k| {
                let w: [(f32, f32); 4] = std::array::from_fn(|a| turn(a*k, DOWN_SYMBOL));
                (f32x4::from_array(w.map(|w| w.0)), f32x4::from_array(w.map(|w| w.1)))
            }),
            taper: (0..=TAPER_BINS).map(|i| (0.5*(1.0 + (PI*i as f64/TAPER_BINS as f64).cos())) as f32).collect(),
            spec_twiddle_r,
            spec_twiddle_i,
            band_twiddle_r,
            band_twiddle_i,
            base_window: window.iter().map(|w| (w/sum*SYMBOL_SAMPLES as f64*2.0/WINDOW_SCALE as f64) as f32).collect(),
        }
    }
}
