//! Segments borrow the input and omit surrounding Unicode whitespace.

#[cfg(target_arch = "x86_64")]
mod candidates;
#[cfg(target_arch = "aarch64")]
mod neon;

#[cfg(all(
    target_os = "macos",
    target_arch = "aarch64",
    target_endian = "little",
    target_feature = "neon"
))]
mod utf8;
#[cfg(not(all(
    target_os = "macos",
    target_arch = "aarch64",
    target_endian = "little",
    target_feature = "neon"
)))]
use simdutf8::basic as utf8;

use aho_corasick::{AhoCorasick, MatchKind};
use memchr::memchr_iter;

/// Handling of sentence punctuation inside Japanese corner quotes on one physical line.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum QuotePolicy {
    /// Keep matched corner quotations intact.
    Keep,
    /// Apply sentence punctuation rules inside corner quotations too.
    #[default]
    Split,
}

// Store disjoint spans, merging nested pairs when the outer pair closes.
fn quoted_spans(line: &str, spans: &mut Vec<(usize, usize)>, stack: &mut Vec<(usize, char)>) {
    stack.clear();
    spans.clear();
    let mut record = |i, c| match c {
        '「' => stack.push((i, '」')),
        '『' => stack.push((i, '』')),
        '」' | '』' if stack.last().is_some_and(|&(_, close)| close == c) => {
            let (start, _) = stack.pop().unwrap();
            while spans.last().is_some_and(|&(left, _)| left > start) {
                spans.pop();
            }
            spans.push((start, i));
        }
        _ => {}
    };
    if line.len() < 64 {
        for (i, c) in line.char_indices() {
            record(i, c);
        }
    } else {
        // All four corner quotes encode as E3 80 8C..8F.
        let bytes = line.as_bytes();
        for middle in memchr_iter(0x80, bytes) {
            if bytes[middle - 1] == 0xe3 && matches!(bytes.get(middle + 1), Some(0x8c..=0x8f)) {
                let start = middle - 1;
                record(start, line[start..].chars().next().unwrap());
            }
        }
    }
}

/// Additional sentence terminators and characters that continue a sentence after ！ or ？.
pub struct SentenceRules<'a> {
    pub additional_endings: &'a str,
    pub continuations: &'a str,
}

impl Default for SentenceRules<'_> {
    fn default() -> Self {
        Self {
            additional_endings: "",
            continuations: "笑泣汗涙怒嬉爆驚喜悲謎恥焦苦照憂…〜とっぁぃぅぇぉッァィゥェォ",
        }
    }
}

impl SentenceRules<'_> {
    #[inline]
    fn ending(&self, c: char) -> bool {
        matches!(c, '.' | '!' | '?' | '．' | '。' | '！' | '？' | '…')
            || (!self.additional_endings.is_empty() && self.additional_endings.contains(c))
    }
}

fn alnum(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '０'..='９'|'ａ'..='ｚ'|'Ａ'..='Ｚ')
}

fn abbreviation_before(prefix: &[u8], next: char) -> bool {
    match next {
        ',' | '、' | '，' => prefix.last().is_some_and(u8::is_ascii_alphabetic),
        'の' | 'に' | 'は' | 'を' | 'が' | 'で' | 'と' | 'も' | 'へ' => {
            matches!(prefix, [.., first, b'.', last] if first.is_ascii_alphabetic() && last.is_ascii_alphabetic())
        }
        _ => false,
    }
}

/// Calls emit for each sentence using the same punctuation rules inside and outside corner quotes.
pub fn sentences<'a>(text: &'a str, emit: impl FnMut(&'a str)) {
    SentenceRules::default().split(text, emit);
}

impl SentenceRules<'_> {
    pub fn split<'a>(&self, text: &'a str, emit: impl FnMut(&'a str)) {
        self.split_with_quotes(text, QuotePolicy::default(), emit)
    }

    /// Applies the selected quotation policy and joins a following reporting onset across one newline.
    /// Emitted slices retain the original bytes, including whitespace inside a joined sentence.
    pub fn split_with_attribution<'a>(
        &self,
        text: &'a str,
        policy: QuotePolicy,
        mut emit: impl FnMut(&'a str),
    ) {
        let mut pending: Option<std::ops::Range<usize>> = None;
        self.split_with_quotes(text, policy, |segment| {
            let start = segment.as_ptr() as usize - text.as_ptr() as usize;
            let end = start + segment.len();
            if let Some(span) = &mut pending
                && reporting_onset(&text[start..])
                && memchr_iter(b'\n', &text.as_bytes()[span.end..start])
                    .take(2)
                    .count()
                    == 1
                && ends_in_short_quote(&text[..span.end])
            {
                span.end = end;
                return;
            }
            if let Some(span) = pending.replace(start..end) {
                emit(&text[span]);
            }
        });
        if let Some(span) = pending {
            emit(&text[span]);
        }
    }

    pub fn split_with_quotes<'a>(
        &self,
        text: &'a str,
        policy: QuotePolicy,
        mut emit: impl FnMut(&'a str),
    ) {
        let mut spans = Vec::new();
        let mut stack = Vec::new();
        let mut base = 0;
        let mut distances = Vec::new();
        #[cfg(target_arch = "x86_64")]
        let vector_scan = self.additional_endings.is_empty() && is_x86_feature_detected!("avx2");
        #[cfg(target_arch = "x86_64")]
        let vbmi = is_x86_feature_detected!("avx512vbmi") && is_x86_feature_detected!("avx512bw");
        #[cfg(target_arch = "x86_64")]
        let min_vector_bytes = if vbmi { 24 } else { 64 };
        #[cfg(target_arch = "aarch64")]
        let vector_scan =
            self.additional_endings.is_empty() && std::arch::is_aarch64_feature_detected!("neon");
        #[cfg(target_arch = "aarch64")]
        let min_vector_bytes = 32;
        for end in memchr_iter(b'\n', text.as_bytes()).chain([text.len()]) {
            let line = &text[base..end];
            let mut need_quote_pairs = policy == QuotePolicy::Keep;
            let mut right = line.len();
            let mut depth = 0usize;
            // A closer to the right can suppress a cut even when its opener is missing.
            let visit = |i: usize, c: char, next: char| {
                if spans.last().is_some_and(|&(start, _)| i <= start) {
                    spans.pop();
                }
                match c {
                    '」' | '』' if need_quote_pairs => {
                        quoted_spans(line, &mut spans, &mut stack);
                        need_quote_pairs = false;
                    }
                    ')' | '）' | '】' | '］' | '〕' | '〉' | '》' => depth += 1,
                    '(' | '（' | '【' | '［' | '〔' | '〈' | '《' => {
                        depth = depth.saturating_sub(1)
                    }
                    c if i + c.len_utf8() < line.len() && self.ending(c) => {
                        let at = base + i;
                        let suppressed = self.ending(next)
                            || matches!(
                                next,
                                ')' | '）'
                                    | '」'
                                    | '』'
                                    | '】'
                                    | '］'
                                    | '〕'
                                    | '〉'
                                    | '》'
                                    | '"'
                                    | '”'
                                    | '’'
                            )
                            || match c {
                                '。' => depth > 0,
                                '…' => true,
                                _ => {
                                    let prev = text[..at].chars().next_back().unwrap_or(' ');
                                    (matches!(c, '.' | '．')
                                        && (prev.is_ascii_digit()
                                            || matches!(
                                                prev,
                                                '０'
                                                    ..='９'
                                                        | '〇'
                                                        | '一'
                                                        | '二'
                                                        | '三'
                                                        | '四'
                                                        | '五'
                                                        | '六'
                                                        | '七'
                                                        | '八'
                                                        | '九'
                                                        | '十'
                                            )))
                                        || (c == '.'
                                            && abbreviation_before(&line.as_bytes()[..i], next))
                                        || (matches!(c, '！' | '？')
                                            && self.continuations.contains(next))
                                        || (alnum(prev) && alnum(next))
                                }
                            };
                        if (at == 0 || !suppressed)
                            && !spans.last().is_some_and(|&(_, end)| i < end)
                        {
                            let cut = i + c.len_utf8();
                            push_distance(&mut distances, right - cut);
                            right = cut;
                        }
                    }
                    _ => {}
                }
            };
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            let vectorized = vector_scan && line.len() >= min_vector_bytes;
            #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
            let vectorized = false;
            if vectorized {
                #[cfg(target_arch = "x86_64")]
                // Dispatch requires AVX2 and checks both optional AVX-512 features.
                unsafe {
                    candidates::reverse_avx2(line, vbmi, visit)
                }
                #[cfg(target_arch = "aarch64")]
                // Dispatch requires NEON support.
                unsafe {
                    neon::reverse_neon(line, visit)
                }
            } else {
                reverse_chars(line, '\n', visit);
            }
            emit_trimmed(&line[..right], &mut emit);
            let mut distance = 0;
            for byte in distances.drain(..).rev() {
                distance = (distance << 7) | usize::from(byte & 0x7f);
                if byte < 0x80 {
                    let end = right + distance;
                    emit_trimmed(&line[right..end], &mut emit);
                    right = end;
                    distance = 0;
                }
            }
            base = end + 1;
        }
    }
}

// Reverse iteration reads the most significant group first and ends at the unmarked byte.
#[inline]
fn push_distance(bytes: &mut Vec<u8>, mut distance: usize) {
    bytes.push((distance & 0x7f) as u8);
    distance >>= 7;
    while distance != 0 {
        bytes.push(distance as u8 | 0x80);
        distance >>= 7;
    }
}

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
const fn candidate_lead_table<const N: usize>() -> [u8; N] {
    let leads = [b'!', b'?', b'.', b'(', b')', 0xe2, 0xef];
    let mut table = [0xff; N];
    let mut i = 0;
    while i < leads.len() {
        let byte = leads[i];
        let slot = byte as usize & (N - 1);
        assert!(table[slot] == 0xff);
        table[slot] = byte;
        i += 1;
    }
    table
}

#[inline]
fn reverse_chars(line: &str, mut next: char, mut visit: impl FnMut(usize, char, char)) {
    for (i, c) in line.char_indices().rev() {
        visit(i, c, next);
        next = c;
    }
}

/// Partitions an input for independent sentence scans under any quotation policy,
/// including attribution. Concatenating the emitted segments in chunk order
/// reproduces a single scan. A long line or reporting sequence can exceed the
/// requested chunk size. Each returned slice borrows the original input.
pub fn sentence_chunks(
    text: &str,
    target_bytes: std::num::NonZeroUsize,
) -> impl Iterator<Item = &str> {
    sentence_chunks_with_attribution(text, target_bytes, true)
}

/// With attribution disabled, any physical newline can separate two chunks.
/// Enable attribution if the chunks will be scanned with `split_with_attribution`.
pub fn sentence_chunks_with_attribution(
    mut text: &str,
    target_bytes: std::num::NonZeroUsize,
    join_attribution: bool,
) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let target = target_bytes.get().min(text.len());
        let end = memchr_iter(b'\n', &text.as_bytes()[target..])
            .map(|offset| target + offset)
            .find(|&i| !join_attribution || !starts_reporting_line(&text[i + 1..]))
            .unwrap_or(text.len());
        // Keep the newline on the right. Only byte zero of the original input
        // receives the special leading-punctuation rule.
        let (chunk, rest) = text.split_at(end);
        text = rest;
        Some(chunk)
    })
}

fn starts_reporting_line(line: &str) -> bool {
    reporting_onset(line.trim_start_matches(|c: char| c != '\n' && c.is_whitespace()))
}

/// Chunks concatenate to the original input and can be segmented independently
/// with the same attribution setting. A long line or joined attribution can
/// exceed `target_bytes`. On error, earlier chunks may already have reached `consume`.
pub fn read_sentence_chunks(
    mut input: impl std::io::BufRead,
    target_bytes: std::num::NonZeroUsize,
    join_attribution: bool,
    mut consume: impl FnMut(&str) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::{self, Read};

    fn utf8(bytes: &[u8]) -> io::Result<&str> {
        utf8::from_utf8(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "stream did not contain valid UTF-8",
            )
        })
    }
    let mut batch = Vec::new();
    let mut next_line = String::new();
    'batches: loop {
        if batch.len() < target_bytes.get() || batch == b"\n" {
            let wanted = target_bytes.get().saturating_sub(batch.len()).max(1);
            if input.by_ref().take(wanted as u64).read_to_end(&mut batch)? < wanted {
                break;
            }
        }
        if !batch.ends_with(b"\n") {
            input.read_until(b'\n', &mut batch)?;
        }
        if join_attribution && let Some(prefix) = batch.strip_suffix(b"\n") {
            let start = memchr::memrchr(b'\n', prefix).map_or(0, |i| i + 1);
            let mut may_join = ends_in_short_quote(utf8(&prefix[start..])?.trim_end());
            while may_join {
                if input.read_line(&mut next_line)? == 0 {
                    break 'batches;
                }
                if !starts_reporting_line(&next_line) {
                    break;
                }
                may_join = next_line.ends_with('\n') && ends_in_short_quote(next_line.trim_end());
                batch.extend_from_slice(next_line.as_bytes());
                next_line.clear();
            }
        }
        let Some(prefix) = batch.strip_suffix(b"\n") else {
            break;
        };
        if !prefix.is_empty() {
            consume(utf8(prefix)?)?;
        }
        batch.clear();
        batch.push(b'\n');
        batch.extend_from_slice(next_line.as_bytes());
        next_line.clear();
    }
    if !batch.is_empty() {
        consume(utf8(&batch)?)?;
    }
    Ok(())
}

fn ends_in_short_quote(text: &str) -> bool {
    let mut chars = text.chars().rev();
    let opener = match chars.next() {
        Some('」') => '「',
        Some('』') => '『',
        _ => return false,
    };
    for (length, ch) in chars.take(141).enumerate() {
        if ch == opener {
            return length > 0;
        }
        if matches!(ch, '「' | '」' | '『' | '』' | '\n') {
            return false;
        }
    }
    false
}

fn reporting_onset(text: &str) -> bool {
    const EXCEPTIONS: [&str; 7] = [
        "ところが",
        "とても",
        "とつぜん",
        "とにかく",
        "とりあえず",
        "とくに",
        "ときどき",
    ];
    (text.starts_with('と') || text.starts_with("って"))
        && !EXCEPTIONS.iter().any(|prefix| text.starts_with(prefix))
}

fn emit_trimmed<'a>(s: &'a str, emit: &mut impl FnMut(&'a str)) {
    let s = s.trim();
    if !s.is_empty() {
        emit(s);
    }
}

/// Splits at whitespace-only lines, preserving line endings inside paragraphs.
pub fn paragraphs<'a>(text: &'a str, emit: impl FnMut(&'a str)) {
    ParagraphMode::BlankLine.split(text, emit);
}

/// Physical layout convention used to identify paragraphs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ParagraphMode {
    /// A whitespace-only line separates paragraphs.
    #[default]
    BlankLine,
    /// Each nonblank physical line forms one paragraph.
    Line,
    /// A blank line separates paragraphs, and a line starting with U+3000 starts another.
    Indented,
}

impl ParagraphMode {
    /// Emits trimmed source slices, preserving line breaks inside each paragraph.
    pub fn split<'a>(self, text: &'a str, mut emit: impl FnMut(&'a str)) {
        if self == Self::Line {
            for line in text.lines() {
                emit_trimmed(line, &mut emit);
            }
            return;
        }
        let mut start = 0;
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            if line.trim_start().is_empty() {
                emit_trimmed(&text[start..offset], &mut emit);
                start = offset + line.len();
            } else if self == Self::Indented && line.starts_with('\u{3000}') {
                emit_trimmed(&text[start..offset], &mut emit);
                start = offset;
            }
            offset += line.len();
        }
        emit_trimmed(&text[start..], &mut emit);
    }
}

/// Reusable literal boundaries. Match the earliest delimiter, selecting the longest match at that position.
pub struct Delimiters(AhoCorasick);

impl Delimiters {
    pub fn new(patterns: &[impl AsRef<str>]) -> Result<Self, Box<dyn std::error::Error>> {
        if patterns.is_empty() || patterns.iter().any(|s| s.as_ref().is_empty()) {
            return Err("supply at least one delimiter, each nonempty".into());
        }
        let matcher = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(patterns.iter().map(|s| s.as_ref().as_bytes()))?;
        Ok(Self(matcher))
    }

    /// Retains each delimiter at the end of the preceding text.
    pub fn split<'a>(&self, text: &'a str, mut emit: impl FnMut(&'a str)) {
        let mut start = 0;
        for m in self.0.find_iter(text) {
            emit_trimmed(&text[start..m.end()], &mut emit);
            start = m.end();
        }
        emit_trimmed(&text[start..], &mut emit);
    }
}
