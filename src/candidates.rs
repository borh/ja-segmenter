//! Visits possible built-in endings and nesting marks in reverse byte order.
use std::arch::x86_64::*;

#[target_feature(enable = "avx2")]
pub(super) unsafe fn reverse_avx2(
    line: &str,
    vbmi: bool,
    mut visit: impl FnMut(usize, char, char),
) {
    let bytes = line.as_bytes();
    let mut end = line.len();
    // A masked suffix leaves a multiple of 32 bytes for the AVX2 loop and
    // supplies the two readable bytes needed by its shifted loads.
    let tail = if end < 64 { end } else { 32 + end % 32 };
    if vbmi && unsafe { try_visit_vbmi_block(line, end - tail, end, &mut visit) } {
        end -= tail;
    } else {
        // Peel complete characters when the masked suffix was unavailable or too dense.
        let mut next = '\n';
        for (i, c) in line.char_indices().rev() {
            visit(i, c, next);
            next = c;
            end = i;
            if bytes.len() - i >= 2 {
                break;
            }
        }
    }
    let mut try_dense_vbmi = vbmi;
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
        // After E3 80 the third byte is in 80..BF. Signed comparison
        // excludes U+3000 and 、 while retaining 。 and the brackets.
        let japanese = _mm256_and_si256(
            _mm256_cmpgt_epi8(c, _mm256_set1_epi8(0x81u8 as i8)),
            _mm256_and_si256(eq(a, 0xe3), eq(b, 0x80)),
        );
        // Index by the low nibble, then compare the full byte. FF never
        // occurs in UTF-8. '?' shares slot F with EF and is tested separately.
        let marks = _mm256_broadcastsi128_si256(_mm_setr_epi8(
            -1,
            b'!' as i8,
            0xe2u8 as i8,
            -1,
            -1,
            -1,
            -1,
            -1,
            b'(' as i8,
            b')' as i8,
            -1,
            -1,
            -1,
            -1,
            b'.' as i8,
            0xefu8 as i8,
        ));
        let indices = _mm256_and_si256(a, _mm256_set1_epi8(15));
        let single = _mm256_cmpeq_epi8(a, _mm256_shuffle_epi8(marks, indices));
        let candidates = or(or(single, japanese), eq(a, b'?'));
        let mut mask = _mm256_movemask_epi8(candidates) as u32;
        // For dense blocks, prune punctuation runs with VBMI if available.
        if mask.count_ones() > 8 {
            let lo = end.saturating_sub(64);
            if try_dense_vbmi {
                if unsafe { try_visit_vbmi_block(line, lo, end, &mut visit) } {
                    end = lo;
                    continue;
                }
                // Brackets still require individual visits. Amortize scalar
                // decoding across larger blocks for the rest of this line.
                try_dense_vbmi = false;
            }
            let lo = line.ceil_char_boundary(end.saturating_sub(if vbmi { 512 } else { 256 }));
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

// Returns false before visiting any position if too many candidates survive.
#[target_feature(enable = "avx512vbmi,avx512bw")]
unsafe fn try_visit_vbmi_block(
    line: &str,
    start: usize,
    end: usize,
    visit: &mut impl FnMut(usize, char, char),
) -> bool {
    // VPERMB indexes by the low six bits. The full-byte comparison rejects
    // other bytes with the same index, including zeros from inactive lanes.
    const LUT: [u8; 64] = {
        let mut table = [255; 64];
        let marks = [b'!', b'?', b'.', b'(', b')', 0xe2, 0xef];
        let mut i = 0;
        while i < marks.len() {
            let slot = (marks[i] & 63) as usize;
            assert!(table[slot] == 255);
            table[slot] = marks[i];
            i += 1;
        }
        table
    };
    let lut = unsafe { _mm512_loadu_si512(LUT.as_ptr().cast()) };
    let block = &line.as_bytes()[start..end];
    assert!((1..=64).contains(&block.len()));
    // Only enabled lanes read memory, including when the line ends at a page boundary.
    let valid = u64::MAX >> (64 - block.len());
    let bytes = unsafe { _mm512_maskz_loadu_epi8(valid, block.as_ptr().cast()) };
    let single = _mm512_cmpeq_epi8_mask(bytes, _mm512_permutexvar_epi8(bytes, lut));
    let e3 = _mm512_cmpeq_epi8_mask(bytes, _mm512_set1_epi8(0xe3u8 as i8));
    // Check E3 80 against the available lookahead. Keep a lead byte at the
    // block edge when the following block contains the decisive byte.
    let not80 = _mm512_mask_cmpneq_epi8_mask(valid, bytes, _mm512_set1_epi8(0x80u8 as i8));
    let low = _mm512_mask_cmplt_epi8_mask(valid, bytes, _mm512_set1_epi8(0x82u8 as i8));
    let mut mask = single | (e3 & !((not80 >> 1) | (low >> 2)));
    if mask.count_ones() > 16 {
        let eq = |b: u8| _mm512_cmpeq_epi8_mask(bytes, _mm512_set1_epi8(b as i8));
        let ascii = eq(b'!') | eq(b'?') | eq(b'.');
        let fullwidth = eq(0xef);
        let bc = eq(0xbc);
        let terminals = eq(0x81) | eq(0x9f) | eq(0x8e);
        // EF BC also encodes fullwidth digits and letters. Only the three
        // terminators and the two pairs of brackets can affect a boundary.
        let symbols = terminals | eq(0x88) | eq(0x89) | eq(0xbb) | eq(0xbd);
        mask &= !(fullwidth & (((valid & !bc) >> 1) | ((valid & !symbols) >> 2)));
        let three =
            (e3 & (eq(0x80) >> 1) & (eq(0x82) >> 2)) | (fullwidth & (bc >> 1) & (terminals >> 2));
        let endings = ascii | three;
        let suppressed = (ascii & (endings >> 1)) | (three & (endings >> 3));
        // A terminator immediately followed by another is suppressed, except
        // at the start of the input. Retaining byte zero of each line covers that case.
        mask &= !suppressed | u64::from(start == 0);
        if mask.count_ones() > 16 {
            return false;
        }
    }
    while mask != 0 {
        let bit = 63 - mask.leading_zeros();
        let i = start + bit as usize;
        let mut chars = line[i..].chars();
        visit(i, chars.next().unwrap(), chars.next().unwrap_or('\n'));
        mask ^= 1 << bit;
    }
    true
}
