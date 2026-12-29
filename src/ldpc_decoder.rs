// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! Finds the codeword for a set of soft bits: belief propagation first, then ordered-statistics decoding.

use std::sync::LazyLock;

use crate::constants::*;
use crate::ldpc_code::{COLUMNS, is_valid};
use crate::ranking;
use crate::simd::{all, f32x8, load, store};
use crate::tables::TABLES;

pub type SoftBits = [f32; BIT_PAD];
/// 1 for each bit that is certain, else 0.
pub type KnownBits = [u8; LDPC_N];

/// What the ordered-statistics decoding tries if belief propagation finds nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tries {
    Nothing,
    /// The soft bits as received.
    Received,
    /// This many sums of belief propagation.
    Sums(usize),
}

/// The information in a soft bit, in bits, by its size: 1 if it is certain, 0 if it may be anything.
static INFORMATION: LazyLock<[f32; INFORMATION_SIZE + 1]> = LazyLock::new(|| std::array::from_fn(|i| {
    let wrong = 1.0/(1.0 + (i as f64/INFORMATION_STEPS as f64).exp());
    (1.0 + wrong*wrong.log2() + (1.0 - wrong)*(1.0 - wrong).log2()) as f32
}));

fn information(soft: &SoftBits) -> f32 {
    let table = &*INFORMATION;
    soft[..LDPC_N].iter().map(|v| {
        let at = v.abs()*INFORMATION_STEPS as f32;
        if at >= INFORMATION_SIZE as f32 { return 1.0; }
        let k = at as usize;
        table[k] + (at - k as f32)*(table[k + 1] - table[k])
    }).sum()
}

/// Working memory. An object is for one thread.
pub struct LdpcDecoder {
    /// The codeword found, one byte per bit.
    pub word: [u8; LDPC_N],
    /// Number of bits corrected, and their weight.
    pub errors: i32,
    pub distance: f32,
    /// The soft bits of round BP_LEARNT of belief propagation, if it got that far.
    pub learnt: SoftBits,
    /// What the last soft bits promised if no codeword was found and there was a limit, else infinite.
    pub promise: f32,
    /// The same, but also if a codeword was found and is no message.
    pub hope: f32,
    /// The fewest checks that failed in a round of belief propagation.
    fewest: u32,
    /// The sums of the soft bits after the first rounds of belief propagation.
    kept: [SoftBits; OSD_MAX_TRIES],
    osd: Osd,
}

impl LdpcDecoder {
    pub fn new() -> Self {
        Self { word: [0; LDPC_N], errors: 0, distance: 0.0, learnt: [0.0; BIT_PAD], promise: f32::INFINITY, hope: 0.0, fewest: 0, kept: [[0.0; BIT_PAD]; OSD_MAX_TRIES], osd: Osd::new() }
    }

    /// Returns whether a codeword was found. Soft bits are positive for 1.
    pub fn decode(&mut self, soft: &SoftBits, known: &KnownBits, tries: Tries) -> bool {
        self.decode_if(soft, known, tries, f32::NEG_INFINITY, 0)
    }

    /// The same. The ordered-statistics decoding takes most of the time, and is left out if the soft bits promise less than least.
    /// All but the first of its attempts need still more. from: leave out this many attempts, which have failed on the same soft bits before.
    pub fn decode_if(&mut self, soft: &SoftBits, known: &KnownBits, tries: Tries, least: f32, from: usize) -> bool {
        self.promise = f32::INFINITY;
        self.hope = TRACK_LEAST_ROUNDS;
        let sums = if let Tries::Sums(count) = tries { count } else { 0 };
        (self.errors, self.distance) = (0, 0.0);
        if self.belief_propagation(soft, known, sums) {
            let wrong = |(bit, soft): (&u8, &f32)| if *bit != 0 { *soft < 0.0 } else { *soft > 0.0 };
            self.errors = self.word.iter().zip(soft).filter(|pair| wrong(*pair)).count() as i32;
        } else {
            let has_limit = tries != Tries::Nothing && least > f32::NEG_INFINITY;
            let promise = if has_limit { information(soft) - self.fewest as f32 } else { f32::INFINITY };
            if has_limit { self.hope = promise; }
            if promise < least {
                self.promise = promise;
                return false;
            }
            if tries == Tries::Received { self.errors = self.osd.run(soft, known, &mut self.word); }
            let sums = if promise < OSD_LEAST_MORE { sums.min(1) } else { sums };
            for t in from..sums {
                if self.errors <= 0 { self.errors = self.osd.run(&self.kept[t], known, &mut self.word); }
            }
            if self.errors <= 0 {
                self.promise = promise;
                return false;
            }
        }
        for (bit, soft) in self.word.iter().zip(soft) {
            if (*soft >= 0.0) as u8 != *bit { self.distance += soft.abs(); }
        }
        self.errors <= MAX_HARD_ERRORS && self.word.contains(&1)
    }

    // ---- belief propagation ----------------------------------------------------------------

    /// Returns whether a valid codeword was found. Keeps the sums of the first rounds.
    fn belief_propagation(&mut self, input: &SoftBits, known: &KnownBits, keep: usize) -> bool {
        // messages between bits and checks; lengths that are powers of 2 need no checks of the index
        let (mut to_bit, mut to_check) = ([0.0f32; MESSAGE_PLACES], [0.0f32; EDGES]);
        let (mut z, mut sum) = ([0.0f32; BIT_PLACES], [0.0f32; BIT_PAD]);
        let any_known = known.contains(&1);
        let (one, zero) = (all(1.0), all(0.0));
        let (mut stalled, mut before) = (0, 0);
        self.fewest = LDPC_M as u32;
        for round in 0.. {
            let [a, b, c] = &TABLES.bit_edge;
            for i in 0..LDPC_N {
                z[i] = input[i] + to_bit[a[i] as usize & (MESSAGE_PLACES - 1)] + to_bit[b[i] as usize & (MESSAGE_PLACES - 1)] + to_bit[c[i] as usize & (MESSAGE_PLACES - 1)];
            }
            if any_known { for i in 0..LDPC_N { if known[i] != 0 { z[i] = input[i]; } } }
            for i in 0..LDPC_N { sum[i] += z[i]; }
            if round > 0 && round <= keep { self.kept[round - 1] = sum; }
            if round == BP_LEARNT { self.learnt[..LDPC_N].copy_from_slice(&z[..LDPC_N]); }

            for (v, bit) in to_check.iter_mut().zip(&TABLES.check_bit) { *v = z[*bit as usize]; }
            let mut unsatisfied = 0;
            for m in (0..CHECK_PAD).step_by(LANES) {
                let parity = (0..CHECK_BITS).fold(zero, |parity, t| parity ^ load(&to_check, t*CHECK_PAD + m).simd_gt(zero));
                unsatisfied += parity.to_bitmask().count_ones();
            }
            self.fewest = self.fewest.min(unsatisfied);
            if unsatisfied == 0 {
                for (bit, z) in self.word.iter_mut().zip(&z) { *bit = (*z > 0.0) as u8; }
                if is_valid(&self.word) { return true; }
            }
            if round > 0 {
                stalled = if unsatisfied < before { 0 } else { stalled + 1 };
                if stalled >= BP_STALL && round >= BP_MIN_ITER && unsatisfied > BP_MIN_CHECKS as u32 { return false; }
            }
            before = unsatisfied;
            if round == BP_MAX_ITER { break; }

            for (e, v) in to_check.chunks_exact_mut(LANES).enumerate() {
                store(tanh((load(v, 0) - load(&to_bit, e*LANES))*all(-0.5)), v, 0);
            }
            for (v, has) in to_check.iter_mut().zip(&TABLES.check_has) { if !has { *v = 1.0; } }
            for m in (0..CHECK_PAD).step_by(LANES) {
                let x: [f32x8; CHECK_BITS] = std::array::from_fn(|t| load(&to_check, t*CHECK_PAD + m));
                let mut right = [one; CHECK_BITS];
                for t in (0..CHECK_BITS - 1).rev() { right[t] = right[t + 1]*x[t + 1]; }
                let mut left = one;
                for t in 0..CHECK_BITS {                      // the product over the other bits of the check
                    store(twice_atanh(-(left*right[t])), &mut to_bit, t*CHECK_PAD + m);
                    left *= x[t];
                }
            }
        }
        false
    }
}

/// tanh(x), a rational fit with an error below 1e-6
#[inline(always)]
fn tanh(x: f32x8) -> f32x8 {
    let x = x.fast_min(all(TANH_LIMIT)).fast_max(all(-TANH_LIMIT));
    let y = x*x;
    let polynomial = |terms: &[f32]| terms[1..].iter().fold(all(terms[0]), |sum, term| sum*y + all(*term));
    let p = polynomial(&[TANH_P13, TANH_P11, TANH_P9, TANH_P7, TANH_P5, TANH_P3, TANH_P1])*x;
    p/polynomial(&[TANH_Q6, TANH_Q4, TANH_Q2, TANH_Q0])
}

/// 2 atanh(x), made of straight lines as in WSJT-X
#[inline(always)]
fn twice_atanh(x: f32x8) -> f32x8 {
    let z = x.abs();
    let (mut offset, mut slope) = (all(0.0), all(ATANH_SLOPE_1));
    let pieces = [(ATANH_LIMIT_1, ATANH_OFFSET_2, ATANH_SLOPE_2), (ATANH_LIMIT_2, ATANH_OFFSET_3, ATANH_SLOPE_3),
        (ATANH_LIMIT_3, ATANH_OFFSET_4, ATANH_SLOPE_4)];
    for (limit, o, s) in pieces {
        let above = z.simd_gt(all(limit));
        offset = above.select(all(o), offset);
        slope = above.select(all(s), slope);
    }
    let y = z.simd_gt(all(ATANH_LIMIT_4)).select(all(ATANH_MAX), (z - offset)/slope);
    (y + y) | (x & all(-0.0))
}

// ---- ordered-statistics decoding, order 3 --------------------------------------------------
//
// Re-encodes from the 91 most reliable independent bits and tries every pattern of 1 or 2 flipped bits that leaves few
// errors in the next 40 bits, and every pattern of 3 whose first 14 parity errors number at most 1. Those triples are found
// by hashing the 14-bit parity patterns of all pairs. The pairs are added as the outer bit advances, so each triple turns up
// once. The result is the codeword with the smallest weighted distance.

const PAIRS: usize = LDPC_K*(LDPC_K - 1)/2;
const HASHES_OF_PAIRS: usize = 1 << OSD_HASH_BITS;
const HASH: u64 = HASHES_OF_PAIRS as u64 - 1;
const TEST: u64 = (1 << OSD_TEST_BITS) - 1;
const OSD_BITS: usize = CODE_WORDS*CODE_WORD_BITS;
/// Where the parity bits start in the second word.
const SHIFT: usize = LDPC_K - CODE_WORD_BITS;

/// A codeword, or the difference of two, as bits.
type Bits = [u64; CODE_WORDS];

#[inline(always)]
fn xor(a: Bits, b: Bits) -> Bits {
    [a[0] ^ b[0], a[1] ^ b[1], a[2] ^ b[2]]
}

fn is_set(bits: &Bits, i: usize) -> bool {
    bits[i >> CODE_WORD_SHIFT] >> (i & CODE_WORD_MASK) & 1 != 0
}

/// The first 64 parity bits, the first one lowest.
#[inline(always)]
fn parity(bits: &Bits) -> u64 {
    bits[1] >> SHIFT | bits[2] << (CODE_WORD_BITS - SHIFT)
}

struct Osd {
    order: Vec<usize>,                                        // the most reliable bit first
    w: [f32; OSD_BITS],                                      // reliabilities in this order
    g: [[u64; LDPC_K]; CODE_WORDS],                           // the generator matrix: word c of row r is g[c][r]
    weight: [[f32; BYTE_VALUES]; PARITY_BYTES],               // sums of w for each value of 8 parity bits
    head: Box<[u16; HASHES_OF_PAIRS]>,
    pairs: Box<[(u16, u8, u8); PAIRS + 1]>,                   // the next one with the same hash, and the two bits
}

/// The best codeword so far, as its difference from the hard decisions.
struct Best {
    bits: Bits,
    distance: f32,
}

impl Best {
    #[inline(always)]
    fn offer(&mut self, bits: Bits, distance: f32) {
        if distance < self.distance { *self = Self { bits, distance }; }
    }
}

impl Osd {
    fn new() -> Self {
        Self {
            order: Vec::new(),
            w: [0.0; OSD_BITS],
            g: [[0; LDPC_K]; CODE_WORDS],
            weight: [[0.0; BYTE_VALUES]; PARITY_BYTES],
            head: Box::new([0; HASHES_OF_PAIRS]),
            pairs: Box::new([(0, 0, 0); PAIRS + 1]),
        }
    }

    #[inline(always)]
    fn row(&self, r: usize) -> Bits {
        [self.g[0][r], self.g[1][r], self.g[2][r]]
    }

    /// start plus the sum of the weights of the set bits, in ascending order. Gives up once it reaches the limit: the terms
    /// are not negative, so it could only end higher.
    #[inline(always)]
    fn weight_of(&self, bits: Bits, start: f32, limit: f32) -> f32 {
        let mut sum = 0.0;
        for (word, w) in bits.into_iter().zip(self.w.as_chunks::<CODE_WORD_BITS>().0) {
            let mut rest = word;
            while rest != 0 {
                sum += w[rest.trailing_zeros() as usize & CODE_WORD_MASK];
                if start + sum >= limit { return limit; }
                rest &= rest - 1;
            }
        }
        start + sum
    }

    /// Fills g with the generator matrix, its columns in the given order, and reduces it to systematic form. The pivot of a
    /// row is searched up to 20 columns past the information bits. Returns whether every row has one.
    ///
    /// The matrix is kept by columns: 32 of the 91 bits of column c are part[k][c]. To add the pivot row to the others then
    /// means to add one mask to all columns that have its bit.
    fn reduce(&mut self) -> bool {
        const PART_BITS: usize = u32::BITS as usize;
        let mut part = [[0u32; BIT_PAD]; LDPC_K.div_ceil(PART_BITS)];
        for (c, bit) in self.order.iter().enumerate() {
            for (k, part) in part.iter_mut().enumerate() { part[c] = (COLUMNS[*bit] >> (PART_BITS*k)) as u32; }
        }
        let mut regular = true;
        for id in 0..LDPC_K {
            let (own, shift) = (id/PART_BITS, id%PART_BITS);
            let Some(column) = (id..LDPC_K + OSD_PIVOT_EXTRA).find(|c| part[own][*c] >> shift & 1 != 0) else {
                regular = false;
                continue;
            };
            if column != id {
                for part in &mut part { part.swap(id, column); }
                self.order.swap(id, column);
            }
            let mut mask = part.each_ref().map(|part| part[id]);
            mask[own] ^= 1 << shift;
            if mask == [0; 3] { continue; }                   // an information bit: nothing to add
            let first = if regular { id/LANES*LANES } else { 0 };  // the columns before have a single 1
            let mut has = [0u32; BIT_PAD];
            for (has, bits) in has[first..].iter_mut().zip(&part[own][first..]) { *has = 0u32.wrapping_sub(bits >> shift & 1); }
            for (part, mask) in part.iter_mut().zip(mask) {
                for (bits, has) in part[first..].iter_mut().zip(&has[first..]) { *bits ^= mask & has; }
            }
        }
        for (c, g) in self.g.iter_mut().enumerate() {         // and now by rows
            let bits = |k: usize, b: usize| part[k].get(CODE_WORD_BITS*c + b).map_or(0, |bits| *bits as u64);
            let mut low: [u64; CODE_WORD_BITS] = std::array::from_fn(|b| bits(0, b) | bits(1, b) << PART_BITS);
            let mut high: [u64; CODE_WORD_BITS] = std::array::from_fn(|b| bits(2, b));
            transpose(&mut low);
            transpose(&mut high);
            g[..CODE_WORD_BITS].copy_from_slice(&low);
            g[CODE_WORD_BITS..].copy_from_slice(&high[..SHIFT]);
        }
        regular
    }

    /// Writes the best codeword. Returns the number of errors, or minus that if the CRC is wrong, or -1.
    fn run(&mut self, soft: &SoftBits, known: &KnownBits, word: &mut [u8; LDPC_N]) -> i32 {
        let size: [f32; LDPC_N] = std::array::from_fn(|i| soft[i].abs());
        if !size.iter().all(|v| *v <= LLR_LIMIT) { return -1; }
        ranking::sort(&size, &mut self.order);
        self.order.reverse();
        let regular = self.reduce();
        let mut hard = [0; CODE_WORDS];
        for (i, bit) in self.order.iter().enumerate() {
            self.w[i] = size[*bit];
            hard[i >> CODE_WORD_SHIFT] |= ((soft[*bit] >= 0.0) as u64) << (i & CODE_WORD_MASK);
        }
        // the bits that may be flipped, and their parity bits
        let free: Vec<usize> = (0..LDPC_K).filter(|r| known[self.order[*r]] == 0).collect();
        let tests: Vec<u64> = free.iter().map(|r| parity(&self.row(*r)) & TEST).collect();

        // order 0: the difference between the word as encoded again and the hard decisions
        let start = (0..LDPC_K).filter(|r| is_set(&hard, *r)).fold(hard, |bits, r| xor(bits, self.row(r)));
        let mut best = Best { bits: start, distance: self.weight_of(start, 0.0, f32::INFINITY) };
        for i in (0..free.len()).rev() { self.try_pairs(start, &free[..=i], &tests, regular, &mut best); }
        self.try_triples(start, &free, &tests, regular, &mut best);

        let errors: u32 = best.bits.iter().map(|b| b.count_ones()).sum();
        let result = xor(best.bits, hard);
        for (i, bit) in self.order.iter().enumerate() { word[*bit] = is_set(&result, i) as u8; }
        if is_valid(word) { errors as i32 } else { -(errors as i32) }
    }

    /// Flips the last of the free bits, alone and with each one before it. If regular, the information bits differ in the
    /// flipped ones only, so their weight is known.
    fn try_pairs(&self, start: Bits, free: &[usize], tests: &[u64], regular: bool, best: &mut Best) {
        const PARITY_OF_1: u64 = u64::MAX << SHIFT;
        let Some((&a, before)) = free.split_last() else { return };
        let weight = |bits: Bits, flipped: f32, limit: f32| {
            if regular { self.weight_of([0, bits[1] & PARITY_OF_1, bits[2]], flipped, limit) } else { self.weight_of(bits, 0.0, limit) }
        };
        let one = xor(start, self.row(a));
        let pattern = parity(&one) & TEST;
        if pattern.count_ones() < OSD_MAX_ERRORS {
            best.offer(one, weight(one, self.w[a], best.distance));
        }
        for (&b, test) in before.iter().zip(tests).rev() {
            if (pattern ^ test).count_ones() + 2 > OSD_MAX_ERRORS { continue; }
            let two = xor(one, self.row(b));
            let sum = self.w[a] + if is_set(&two, b) { self.w[b] } else { 0.0 };
            best.offer(two, weight(two, sum, best.distance));
        }
    }

    fn try_triples(&mut self, start: Bits, free: &[usize], tests: &[u64], regular: bool, best: &mut Best) {
        // To reject a triple with 11 look-ups. The exact sum is only formed for those that come within its rounding of the
        // best.
        for (t, weight) in self.weight.iter_mut().enumerate() {
            for b in 0..BYTE_BITS {
                let i = LDPC_K + BYTE_BITS*t + b;
                let v = self.w.get(i).copied().filter(|_| i < LDPC_N).unwrap_or(0.0);
                for k in 0..1 << b { weight[(1 << b) + k] = weight[k] + v; }
            }
        }
        self.head.fill(0);
        let mut pairs = 0;                                    // counted from 1, because 0 stands for none
        let mut hits = [0; OSD_HASH_BITS + 1];
        for ia in 2..free.len() {
            for ic in (0..ia - 1).rev() {                     // add the pairs whose larger bit is the previous one
                let head = &mut self.head[((tests[ia - 1] ^ tests[ic]) & HASH) as usize];
                pairs += 1;
                self.pairs[pairs] = (*head, free[ia - 1] as u8, free[ic] as u8);
                *head = pairs as u16;
            }
            let a = free[ia];
            let one = xor(start, self.row(a));
            let pattern = parity(&one) & HASH;
            let mut found = 0;
            for i in 0..=OSD_HASH_BITS {                      // without branches: most places are empty
                hits[found] = self.head[(pattern ^ (1 << i >> 1)) as usize];
                found += (hits[found] != 0) as usize;
            }
            for first in &hits[..found] {
                let mut q = *first;
                while q != 0 {
                    let (next, b, c) = self.pairs[q as usize];
                    q = next;
                    let (b, c) = (b as usize, c as usize);
                    let three = xor(xor(one, self.row(b)), self.row(c));
                    if regular && self.parity_weight(&three) + (self.w[a] + self.w[b] + self.w[c]) > best.distance*OSD_ROUNDING { continue; }
                    best.offer(three, self.weight_of(three, 0.0, best.distance));
                }
            }
        }
    }

    #[inline(always)]
    fn parity_weight(&self, bits: &Bits) -> f32 {
        let b = parity(bits).to_le_bytes();
        let [c0, c1, c2, ..] = (bits[2] >> SHIFT).to_le_bytes();
        let w = |t: usize, value: u8| self.weight[t][value as usize];
        (w(0, b[0]) + w(1, b[1])) + (w(2, b[2]) + w(3, b[3])) + ((w(4, b[4]) + w(5, b[5])) + (w(6, b[6]) + w(7, b[7])))
            + (w(8, c0) + w(9, c1) + w(10, c2))
    }
}

/// Swaps bit j of a[i] with bit i of a[j].
fn transpose(a: &mut [u64; CODE_WORD_BITS]) {
    let (mut j, mut mask) = (CODE_WORD_BITS >> 1, LOW_HALF);
    while j != 0 {
        let mut k = 0;
        while k < CODE_WORD_BITS {
            let t = (a[k] >> j ^ a[k + j]) & mask;
            a[k] ^= t << j;
            a[k + j] ^= t;
            k = (k + j + 1) & !j;
        }
        j >>= 1;
        mask ^= mask << j;
    }
}
