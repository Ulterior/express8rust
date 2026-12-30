// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! How late the audio of a receiver arrives.

use std::collections::VecDeque;

use crate::constants::*;

/// Finds out how late the audio of a receiver arrives. The stations send at the right time, most of them, so it is the median
/// of their time offsets.
#[derive(Default)]
pub struct DelayFinder {
    receiver: String,
    late: VecDeque<f64>,
    empty: i32,
}

impl DelayFinder {
    /// Takes the time offsets of the messages of a slot, in s. delay: what was already corrected in this slot. Returns the new
    /// delay, or None to keep it. expected: number of the messages that were expected. Their offsets are not among the others, because they are
    /// looked for where the station was before, so they tell nothing new.
    pub fn add(&mut self, receiver: &str, delay: f64, offsets: &[f64], expected: usize) -> Option<f64> {
        if self.receiver != receiver { *self = Self { receiver: receiver.into(), ..Self::default() }; }
        self.late.extend(offsets.iter().map(|offset| delay + offset));
        self.late.drain(..self.late.len().saturating_sub(DELAY_KEEP));
        self.empty = if offsets.is_empty() && expected == 0 { self.empty + 1 } else { 0 };
        if self.late.len() < DELAY_MESSAGES {
            if self.empty < DELAY_EMPTY { return None; }
            self.empty = 0;
            return Some(if delay > 0.0 { 0.0 } else { DELAY_GUESS });
        }
        let mut sorted: Vec<f64> = self.late.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);
        let median = 0.5*(sorted[sorted.len()/2] + sorted[(sorted.len() - 1)/2]);
        ((median - delay).abs() >= DELAY_STEP).then_some(median)
    }
}
