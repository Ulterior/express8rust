// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Sorts numbers by index.

use crate::constants::{FLOAT_SIGN_BIT, INDEX_BITS};

/// Fills order with the positions of at most 2048 values, from the smallest to the largest. Equal values stay in their
/// original order, and NaNs come last.
///
/// The bits of a float, with the sign bit turned over and those of a negative number inverted, sort like the numbers
/// themselves. The position is appended below them.
pub fn sort(values: &[f32], order: &mut Vec<usize>) {
    let key = |v: f32| if v.is_nan() { u32::MAX } else if v.to_bits() & FLOAT_SIGN_BIT != 0 { !v.to_bits() } else { v.to_bits() | FLOAT_SIGN_BIT };
    let mut keys: Vec<u64> = values.iter().enumerate().map(|(i, v)| (key(*v) as u64) << INDEX_BITS | i as u64).collect();
    keys.sort_unstable();
    order.clear();
    order.extend(keys.iter().map(|key| (key & ((1 << INDEX_BITS) - 1)) as usize));
}
