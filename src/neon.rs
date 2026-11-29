//! Visits built-in ending and bracket candidates from right to left.
use std::arch::aarch64::*;

#[target_feature(enable = "neon")]
pub(super) unsafe fn reverse_neon(line: &str, mut visit: impl FnMut(usize, char, char)) {
    // These lead bytes have distinct low five bits. FF is absent from valid UTF-8.
    const LEADS: [u8; 32] = {
        let marks = [b'!', b'?', b'.', b'(', b')', 0xe2, 0xef];
        let mut table = [0xff; 32];
        let mut i = 0;
        while i < marks.len() {
            let slot = (marks[i] & 31) as usize;
            assert!(table[slot] == 0xff);
            table[slot] = marks[i];
            i += 1;
        }
        table
    };
    assert!(line.len() >= 18);
    let leads = unsafe { vld1q_u8_x2(LEADS.as_ptr()) };
    let mut end = line.floor_char_boundary(line.len().saturating_sub(2));
    super::reverse_chars(&line[end..], '\n', |i, c, next| visit(end + i, c, next));

    while end > 0 {
        let start = end.saturating_sub(16);
        // Full blocks have two bytes of lookahead. The overlapping prefix
        // loads the first 18 bytes and masks out lanes already visited.
        let (a, b, c) = unsafe {
            let ptr = line.as_ptr().add(start);
            (vld1q_u8(ptr), vld1q_u8(ptr.add(1)), vld1q_u8(ptr.add(2)))
        };
        let lookup = vqtbl2q_u8(leads, vandq_u8(a, vdupq_n_u8(31)));
        let singles = vceqq_u8(a, lookup);
        let japanese = vandq_u8(
            vceqq_u8(a, vdupq_n_u8(0xe3)),
            vandq_u8(vceqq_u8(b, vdupq_n_u8(0x80)), vcgeq_u8(c, vdupq_n_u8(0x82))),
        );
        let nibbles = |matches| {
            // Each matching lane contributes four consecutive set bits.
            let pairs = vshrn_n_u16::<4>(vreinterpretq_u16_u8(matches));
            let packed = vget_lane_u64::<0>(vreinterpret_u64_u8(pairs));
            #[cfg(target_endian = "big")]
            let packed = packed.reverse_bits();
            packed
        };
        let mut mask = nibbles(vorrq_u8(singles, japanese));
        if end < 16 {
            mask &= (1 << (end * 4)) - 1;
        }
        if mask == 0 {
            end = start;
            continue;
        }
        if mask.count_ones() > 4 * 4 {
            let eq = |v, byte| vceqq_u8(v, vdupq_n_u8(byte));
            let ascii = vorrq_u8(eq(a, b'!'), vorrq_u8(eq(a, b'.'), eq(a, b'?')));
            let period = vandq_u8(japanese, eq(c, 0x82));
            let ef = eq(a, 0xef);
            let fullwidth = vandq_u8(ef, eq(b, 0xbc));
            let terminal = vorrq_u8(eq(c, 0x81), vorrq_u8(eq(c, 0x8e), eq(c, 0x9f)));
            let three = vorrq_u8(period, vandq_u8(fullwidth, terminal));
            let endings = vorrq_u8(ascii, three);
            let zero = vdupq_n_u8(0);
            // Drop only terminators followed by another known terminator within
            // this block. Byte zero retains the special leading-punctuation rule.
            let redundant = vorrq_u8(
                vandq_u8(ascii, vextq_u8::<1>(endings, zero)),
                vandq_u8(three, vextq_u8::<3>(endings, zero)),
            );
            mask &= !nibbles(redundant) | if start == 0 { 0xf } else { 0 };
            if mask.count_ones() > 4 * 4 {
                let brackets = vorrq_u8(
                    eq(vandq_u8(c, vdupq_n_u8(0xfe)), 0x88),
                    vorrq_u8(eq(c, 0xbb), eq(c, 0xbd)),
                );
                // Only these EF BC terminators and brackets affect segmentation.
                let symbols = vandq_u8(fullwidth, vorrq_u8(terminal, brackets));
                let other_ef = vbicq_u8(ef, symbols);
                mask &= !nibbles(other_ef);
            }
            if mask.count_ones() > 4 * 4 {
                // Decode a dense run directly, then resume looking for sparse candidates.
                let lo = line.ceil_char_boundary(end.saturating_sub(256));
                let hi = line.ceil_char_boundary(end);
                let next = line[hi..].chars().next().unwrap_or('\n');
                super::reverse_chars(&line[lo..hi], next, |i, c, n| visit(lo + i, c, n));
                end = lo;
                continue;
            }
        }
        while mask != 0 {
            let lane = 15 - mask.leading_zeros() / 4;
            let i = start + lane as usize;
            let mut chars = line[i..].chars();
            visit(i, chars.next().unwrap(), chars.next().unwrap_or('\n'));
            mask &= (1u64 << (lane * 4)) - 1;
        }
        end = start;
    }
}
