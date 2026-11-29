//! Visits possible built-in endings and nesting marks in reverse byte order.
use std::arch::x86_64::*;

#[target_feature(enable = "avx2")]
pub(super) unsafe fn reverse_avx2(line: &str, mut visit: impl FnMut(usize, char, char)) {
    let bytes = line.as_bytes();
    let mut end = line.len();
    // The two shifted loads need two readable bytes beyond every vector block.
    let mut next = '\n';
    for (i, c) in line.char_indices().rev() {
        visit(i, c, next);
        next = c;
        end = i;
        if bytes.len() - i >= 2 {
            break;
        }
    }
    while end >= 32 {
        let start = end - 32;
        // start..end+2 is inside the allocation. Loads have no alignment requirement.
        let (a, b, c) = unsafe {
            let p = bytes.as_ptr().add(start);
            (
                _mm256_loadu_si256(p.cast()),
                _mm256_loadu_si256(p.add(1).cast()),
                _mm256_loadu_si256(p.add(2).cast()),
            )
        };
        let eq = |x, byte: u8| _mm256_cmpeq_epi8(x, _mm256_set1_epi8(byte as i8));
        let or = _mm256_or_si256;
        // E3 80 covers the Japanese brackets and 。. Discard space and 、.
        let japanese = _mm256_andnot_si256(
            or(eq(c, 0x80), eq(c, 0x81)),
            _mm256_and_si256(eq(a, 0xe3), eq(b, 0x80)),
        );
        let ascii = or(
            or(eq(a, b'!'), eq(a, b'?')),
            or(eq(a, b'.'), or(eq(a, b'('), eq(a, b')'))),
        );
        let candidates = or(or(ascii, japanese), or(eq(a, 0xef), eq(a, 0xe2)));
        let mut mask = _mm256_movemask_epi8(candidates) as u32;
        // Scan eight blocks at a time in dense punctuation, then retry SIMD for earlier prose.
        if mask.count_ones() > 8 {
            let lo = line.ceil_char_boundary(end.saturating_sub(256));
            let hi = line.ceil_char_boundary(end);
            let next = line[hi..].chars().next().unwrap_or('\n');
            super::reverse_chars(&line[lo..hi], next, |i, c, n| visit(lo + i, c, n));
            end = lo;
            continue;
        }
        while mask != 0 {
            let bit = 31 - mask.leading_zeros();
            let i = start + bit as usize;
            // Every matched lane is ASCII or a UTF-8 leading byte.
            let mut chars = line[i..].chars();
            visit(i, chars.next().unwrap(), chars.next().unwrap_or('\n'));
            mask ^= 1 << bit;
        }
        end = start;
    }
    // A byte block may begin inside a scalar. Its lead byte belongs to this prefix.
    let (prefix, rest) = line.split_at(line.ceil_char_boundary(end));
    super::reverse_chars(prefix, rest.chars().next().unwrap_or('\n'), visit);
}
