// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! What the vector type has no single method for. Sums are kept in 8 lanes and folded in a fixed order, and nothing is
//! fused, so that every processor computes the same.

pub use wide::{f32x4, f32x8};

use rustfft::num_complex::Complex32;

/// The 8 numbers from v[at] on.
#[inline(always)]
pub fn load(v: &[f32], at: usize) -> f32x8 {
    f32x8::from_array(*v[at..].first_chunk().unwrap())
}

#[inline(always)]
pub fn store(value: f32x8, v: &mut [f32], at: usize) {
    *v[at..].first_chunk_mut().unwrap() = value.to_array();
}

#[inline(always)]
pub fn all(value: f32) -> f32x8 {
    f32x8::splat(value)
}

#[inline(always)]
pub fn sum(v: f32x8) -> f32 {
    let [a, b, c, d, e, f, g, h] = v.to_array();
    ((a + e) + (c + g)) + ((b + f) + (d + h))
}

#[inline(always)]
pub fn larger(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// The largest of the 8 numbers.
#[inline(always)]
pub fn largest(v: f32x8) -> f32 {
    let [a, b, c, d, e, f, g, h] = v.to_array();
    larger(larger(larger(a, e), larger(c, g)), larger(larger(b, f), larger(d, h)))
}

/// Real and imaginary parts of the 8 numbers from z[at] on.
#[inline(always)]
pub fn split(z: &[Complex32], at: usize) -> (f32x8, f32x8) {
    let z: &[Complex32; 8] = z[at..].first_chunk().unwrap();
    (f32x8::from_array(std::array::from_fn(|i| z[i].re)), f32x8::from_array(std::array::from_fn(|i| z[i].im)))
}

/// The same for z[at], z[at - 1], ... z[at - 7].
#[inline(always)]
pub fn split_reversed(z: &[Complex32], at: usize) -> (f32x8, f32x8) {
    let z: &[Complex32; 8] = z[at - 7..].first_chunk().unwrap();
    (f32x8::from_array(std::array::from_fn(|i| z[7 - i].re)), f32x8::from_array(std::array::from_fn(|i| z[7 - i].im)))
}

/// x to the nearest whole number, halves away from zero.
pub fn round(x: f32) -> i32 {
    x.round() as i32
}
