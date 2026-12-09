//! Reads length-prefixed UTF-8 documents and times only segmentation into byte spans.
use ja_segmenter::{ParagraphMode, QuotePolicy, SentenceRules};
use std::io::{self, Read, Write};
use std::time::Instant;

fn main() -> io::Result<()> {
    let mode = std::env::args().nth(1).expect("supply a segmentation mode");
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input)?;
    let mut frame = input.as_slice();
    let mut out = io::BufWriter::new(io::stdout().lock());
    let rules = SentenceRules::default();
    while !frame.is_empty() {
        let mut length = [0; 8];
        frame.read_exact(&mut length)?;
        let n = usize::try_from(u64::from_le_bytes(length)).unwrap();
        let bytes = frame.get(..n).ok_or(io::ErrorKind::UnexpectedEof)?;
        let text = std::str::from_utf8(bytes).map_err(io::Error::other)?;
        frame = &frame[n..];
        let start = Instant::now();
        let mut spans = Vec::new();
        let emit = |s: &str| {
            let offset = s.as_ptr() as usize - text.as_ptr() as usize;
            spans.push((offset, offset + s.len()));
        };
        match mode.as_str() {
            "blank-line" => ParagraphMode::BlankLine.split(text, emit),
            "line" => ParagraphMode::Line.split(text, emit),
            "indented" => ParagraphMode::Indented.split(text, emit),
            "keep-quotes" => rules.split_with_quotes(text, QuotePolicy::Keep, emit),
            "split-quotes" => rules.split_with_quotes(text, QuotePolicy::Split, emit),
            "keep-quotes+join" => rules.split_with_attribution(text, QuotePolicy::Keep, emit),
            "split-quotes+join" => rules.split_with_attribution(text, QuotePolicy::Split, emit),
            _ => panic!("unknown segmentation mode"),
        }
        let ns = start.elapsed().as_nanos();
        write!(out, "{ns}")?;
        for (a, b) in spans {
            write!(out, " {a}:{b}")?;
        }
        writeln!(out)?;
    }
    out.flush()
}
