// Part of express8rust. License: GPL-3.0-only, see LICENSE; credits and additional terms: see NOTICE.
//! The error-correcting code: 77 message bits, a CRC of 14 bits and 83 parity bits.

use std::sync::LazyLock;

use crate::constants::*;
use crate::ldpc_tables::GENERATOR;

/// The 77 bits of a message, the first one highest.
pub type Message = u128;

/// The generator matrix by columns: bit i of COLUMNS[j] is set if codeword bit j adds up information bit i.
pub static COLUMNS: LazyLock<[u128; LDPC_N]> = LazyLock::new(|| {
    std::array::from_fn(|j| {
        if j < LDPC_K { return 1 << j; }
        let mut column = 0;
        for (i, digit) in GENERATOR[j - LDPC_K].chars().enumerate() {
            let digit = digit.to_digit(HEX_BASE).unwrap_or(0) as u128;
            for b in 0..HEX_BITS { column |= (digit >> (HEX_BITS - 1 - b) & 1) << (HEX_BITS*i + b); }
        }
        column & ((1 << LDPC_K) - 1)
    })
});

/// The CRC is linear: the check of a word is the XOR of these for its set bits. A valid word has the check 0.
static CRC_OF: LazyLock<[u32; LDPC_K]> = LazyLock::new(|| {
    std::array::from_fn(|i| if i < MSG_BITS { crc14(1 << (MSG_BITS - 1 - i)) } else { 1 << (LDPC_K - 1 - i) })
});

/// CRC-14 of the message followed by 5 zeros.
fn crc14(message: Message) -> u32 {
    let input = message << (CRC_INPUT_BITS - MSG_BITS);
    let mut crc = 0;
    for i in (0..CRC_INPUT_BITS).rev() {
        let top = crc >> (CRC_BITS - 1) & 1;
        crc = crc << 1 & ((1 << CRC_BITS) - 1);
        if top != (input >> i & 1) as u32 { crc ^= CRC_POLYNOMIAL; }
    }
    crc
}

/// Is the CRC of a codeword right?
pub fn is_valid(word: &[u8; LDPC_N]) -> bool {
    CRC_OF.iter().zip(word).filter(|(_, bit)| **bit != 0).fold(0, |sum, (crc, _)| sum ^ crc) == 0
}

/// The message in a codeword.
pub fn message_of(word: &[u8; LDPC_N]) -> Message {
    word[..MSG_BITS].iter().fold(0, |message, bit| message << 1 | *bit as Message)
}

/// The 79 tones of a message.
pub fn tones(message: Message) -> [u8; SYMBOLS] {
    let information = (message << CRC_BITS | crc14(message) as u128).reverse_bits() >> (u128::BITS as usize - LDPC_K);
    let mut tones = [0; SYMBOLS];
    for a in 0..COSTAS_ARRAYS { for i in 0..COSTAS_LEN { tones[a*COSTAS_STEP + i] = COSTAS[i] as u8; } }
    for k in 0..DATA_SYMBOLS {
        let columns = &COLUMNS[SYMBOL_BITS*k..SYMBOL_BITS*(k + 1)];
        let value = columns.iter().fold(0, |value, column| 2*value + (information & column).count_ones() as usize%2);
        tones[k + COSTAS_LEN*(if k < DATA_SYMBOLS/2 { 1 } else { 2 })] = GRAY_MAP[value] as u8;
    }
    tones
}
