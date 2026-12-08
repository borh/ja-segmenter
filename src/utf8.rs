//! UTF-8 validation in four-byte groups for large Apple silicon batches.
use simdutf8::basic::{self, Utf8Error};
use std::arch::aarch64::*;

const ACCEPT: u8 = 0;
const AFTER_E0: u8 = 4;
const AFTER_ED: u8 = 5;
const AFTER_F0: u8 = 6;
const AFTER_F4: u8 = 7;
const INVALID: u8 = 8;

// RFC 3629 §4. States 1..=3 count ordinary continuation bytes still required.
const fn step(state: u8, byte: u8) -> u8 {
    match (state, byte) {
        (ACCEPT, 0x00..=0x7f) => ACCEPT,
        (ACCEPT, 0xc2..=0xdf) => 1,
        (ACCEPT, 0xe1..=0xec | 0xee..=0xef) => 2,
        (ACCEPT, 0xf1..=0xf3) => 3,
        (1..=3, 0x80..=0xbf) => state - 1,
        (ACCEPT, 0xe0) => AFTER_E0,
        (AFTER_E0, 0xa0..=0xbf) => 1,
        (ACCEPT, 0xed) => AFTER_ED,
        (AFTER_ED, 0x80..=0x9f) => 1,
        (ACCEPT, 0xf0) => AFTER_F0,
        (AFTER_F0, 0x90..=0xbf) => 2,
        (ACCEPT, 0xf4) => AFTER_F4,
        (AFTER_F4, 0x80..=0x8f) => 2,
        _ => INVALID,
    }
}

// Bytes between consecutive lower bounds have identical transitions in every state.
const CLASS_STARTS: [u8; 14] = [
    0, 0x80, 0x90, 0xa0, 0xc0, 0xc2, 0xe0, 0xe1, 0xed, 0xee, 0xf0, 0xf1, 0xf4, 0xf5,
];

const fn packed_class(byte: u8) -> u8 {
    let mut index = 0;
    while index + 1 < CLASS_STARTS.len() && CLASS_STARTS[index + 1] <= byte {
        index += 1;
    }
    // SHRN packs two neighboring classes by taking the middle eight bits.
    index as u8 * 0x11
}

// Four bytes exhaust any pending code point. All valid paths through a group
// therefore have the same exit state. The low byte marks rejected entry states.
static GROUPS: [u16; 65536] = {
    const fn fill(table: &mut [u16; 65536], entry: u8, state: u8, key: usize, shift: u32) {
        if shift == 16 {
            let exit_bit = 1 << (8 + state);
            assert!(table[key] >> 8 == 0 || table[key] & 0xff00 == exit_bit);
            table[key] = (table[key] | exit_bit) & !(1 << entry);
            return;
        }
        let mut class = 0;
        while class < CLASS_STARTS.len() {
            let next = step(state, CLASS_STARTS[class]);
            if next != INVALID {
                fill(table, entry, next, key | (class << shift), shift + 4);
            }
            class += 1;
        }
    }
    let mut table = [0xff; 65536];
    let mut entry = 0;
    while entry < INVALID {
        fill(&mut table, entry, entry, 0, 0);
        entry += 1;
    }
    table
};

const LOW: [u8; 16] = {
    let mut table = [0; 16];
    let mut i = 0;
    while i < 12 {
        table[i] = packed_class((i * 16) as u8);
        i += 1;
    }
    table
};
const HIGH: [u8; 64] = {
    let mut table = [0; 64];
    let mut i = 0;
    while i < 64 {
        table[i] = packed_class(0xc0 + i as u8);
        i += 1;
    }
    table
};

fn valid_groups(bytes: &[u8]) -> bool {
    let (blocks, tail) = bytes.as_chunks::<16>();
    let mut entry_bit = 1u16 << ACCEPT;
    let mut errors = 0u16;
    // This module requires NEON. Every vector load and store spans a full array.
    unsafe {
        let low = vld1q_u8(LOW.as_ptr());
        let high = vld1q_u8_x4(HIGH.as_ptr());
        for block in blocks {
            let b = vld1q_u8(block.as_ptr());
            let classes = vorrq_u8(
                vqtbl1q_u8(low, vshrq_n_u8::<4>(b)),
                vqtbl4q_u8(high, vsubq_u8(b, vdupq_n_u8(0xc0))),
            );
            let packed = vshrn_n_u16::<4>(vreinterpretq_u16_u8(classes));
            let mut keys = [0; 4];
            vst1_u16(keys.as_mut_ptr(), vreinterpret_u16_u8(packed));
            for key in keys {
                let group = GROUPS[usize::from(key)];
                errors |= entry_bit & group;
                entry_bit = group >> 8;
            }
        }
    }
    let mut state = entry_bit.trailing_zeros() as u8;
    for &byte in tail {
        state = step(state, byte);
    }
    errors == 0 && state == ACCEPT
}

pub(super) fn from_utf8(bytes: &[u8]) -> Result<&str, Utf8Error> {
    if bytes.len() < 256 * 1024 {
        return basic::from_utf8(bytes);
    }
    // Long runs of ASCII favor simdutf8. Sample both ends and the middle
    // because streamed batches often start at the same column of a record.
    let ascii_run = |sample: &[u8]| {
        sample
            .as_chunks::<64>()
            .0
            .iter()
            .any(|block| block.is_ascii())
    };
    let middle = bytes.len() / 2;
    if ascii_run(&bytes[..1024])
        || ascii_run(&bytes[middle..middle + 1024])
        || ascii_run(&bytes[bytes.len() - 1024..])
    {
        return basic::from_utf8(bytes);
    }
    if !valid_groups(bytes) {
        return Err(Utf8Error);
    }
    // Every group accepted its incoming state and the tail ended in ACCEPT.
    Ok(unsafe { std::str::from_utf8_unchecked(bytes) })
}

#[cfg(test)]
mod tests;
