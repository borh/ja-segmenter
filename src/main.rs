use ja_segmenter::{
    Delimiters, ParagraphMode, QuotePolicy, SentenceRules, read_sentence_chunks,
    sentence_chunks_with_attribution,
};
use std::io::{self, IsTerminal, Read, Write};
use std::num::NonZeroUsize;

const OVERVIEW: &str = "Split Japanese UTF-8 text from stdin and write segments to stdout.

Usage
  ja-segmenter [--jsonl] [sentences] [MODE] [OPTIONS]
  ja-segmenter [--jsonl] paragraphs [MODE]
  ja-segmenter [--jsonl] delimiters STRING...
  ja-segmenter help [COMMAND]
  ja-segmenter --version";

const SENTENCES: &str = "Sentences (default)
  split-quotes       Split inside corner quotes (default).
  keep-quotes        Keep matched 「…」 and 『…』 intact on the same line.

  --join-attribution Join a short quote to a reporting clause on the next line.
  --spans            Write tab-separated start and exclusive end byte offsets.
  --jsonl            Write one JSON string per sentence. Incompatible with --spans.
  --threads N        Use up to N workers (default 1). Output stays in input order.
                     Also accepts --threads=N.
  --line-buffered    Flush each completed line. Joining a quotation can delay output
                     until the following line or EOF.
  --validate-first   Check all input for valid UTF-8 before writing. Incompatible
                     with --line-buffered.
                     By default, a late input error can leave earlier batches on stdout.";

const PARAGRAPHS: &str = "Paragraphs
  blank-line   Separate paragraphs at whitespace-only lines (default).
  line         Treat each nonblank line as one paragraph.
  indented     Start a paragraph after a blank line or on a line beginning with U+3000.
  --jsonl      Write one JSON string per paragraph.";

const DELIMITERS: &str = "Delimiters
  Supply one or more nonempty literal strings, including any leading hyphens.
  Put --jsonl before delimiters to write one JSON string per segment.
  Split after each match. At the same position, use the longest delimiter.";

enum CliError {
    Usage(String),
    Io(io::Error),
}

impl From<String> for CliError {
    fn from(message: String) -> Self {
        Self::Usage(message)
    }
}

impl From<&str> for CliError {
    fn from(message: &str) -> Self {
        Self::Usage(message.into())
    }
}

impl From<io::Error> for CliError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Text,
    Spans,
    JsonLines,
}

impl Output {
    fn select(&mut self, format: Self) -> Result<(), CliError> {
        if *self == format {
            return Err("duplicate option for output format".into());
        }
        if *self != Self::Text {
            return Err("--jsonl and --spans cannot be combined".into());
        }
        *self = format;
        Ok(())
    }

    fn write(
        self,
        out: &mut impl Write,
        segment: &str,
        chunk: &str,
        offset: u64,
    ) -> io::Result<()> {
        match self {
            Self::Text => out.write_all(segment.as_bytes())?,
            Self::JsonLines => serde_json::to_writer(&mut *out, segment)?,
            Self::Spans => {
                let start = offset + (segment.as_ptr() as usize - chunk.as_ptr() as usize) as u64;
                let mut digits = itoa::Buffer::new();
                out.write_all(digits.format(start).as_bytes())?;
                out.write_all(b"\t")?;
                out.write_all(digits.format(start + segment.len() as u64).as_bytes())?;
            }
        }
        out.write_all(b"\n")
    }
}

fn help(topic: Option<&str>) -> Result<(), CliError> {
    let mut out = io::stdout().lock();
    match topic {
        Some("sentences") => writeln!(
            out,
            "Usage: ja-segmenter [--jsonl] [sentences] [MODE] [OPTIONS]\n\n{SENTENCES}"
        )?,
        Some("paragraphs") => writeln!(
            out,
            "Usage: ja-segmenter [--jsonl] paragraphs [MODE]\n\n{PARAGRAPHS}"
        )?,
        Some("delimiters") => writeln!(
            out,
            "Usage: ja-segmenter [--jsonl] delimiters STRING...\n\n{DELIMITERS}"
        )?,
        Some(name) => return Err(format!("unknown help topic {name:?}").into()),
        None => writeln!(
            out,
            "{OVERVIEW}\n\n{SENTENCES}\n\n{PARAGRAPHS}\n\n{DELIMITERS}"
        )?,
    }
    out.flush()?;
    Ok(())
}

fn write_sentences(
    offset: u64,
    chunk: &str,
    quotes: QuotePolicy,
    attribution: bool,
    output: Output,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut result = Ok(());
    let mut emit = |s: &str| {
        if result.is_ok() {
            result = output.write(out, s, chunk, offset);
        }
    };
    let rules = SentenceRules::default();
    if attribution {
        rules.split_with_attribution(chunk, quotes, emit);
    } else {
        rules.split_with_quotes(chunk, quotes, &mut emit);
    }
    result
}

fn parallel_sentences(
    offset: u64,
    text: &str,
    workers: usize,
    quotes: QuotePolicy,
    attribution: bool,
    output: Output,
    out: &mut impl Write,
) -> io::Result<()> {
    let chunk_offset =
        |chunk: &str| offset + (chunk.as_ptr() as usize - text.as_ptr() as usize) as u64;
    let chunk_bytes = text
        .len()
        .div_ceil(workers)
        .clamp(256 * 1024, 2 * 1024 * 1024);
    let mut chunks = sentence_chunks_with_attribution(
        text,
        NonZeroUsize::new(chunk_bytes).unwrap(),
        attribution,
    )
    .peekable();
    loop {
        let Some(first) = chunks.next() else {
            return Ok(());
        };
        if chunks.peek().is_none() {
            return write_sentences(chunk_offset(first), first, quotes, attribution, output, out);
        }
        std::thread::scope(|scope| -> io::Result<()> {
            let mut batch = Vec::new();
            for chunk in std::iter::once(first).chain(chunks.by_ref().take(workers - 1)) {
                batch.push(std::thread::Builder::new().spawn_scoped(scope, move || {
                    let mut buffer = Vec::new();
                    write_sentences(
                        chunk_offset(chunk),
                        chunk,
                        quotes,
                        attribution,
                        output,
                        &mut buffer,
                    )
                    .expect("writing to a vector cannot fail");
                    buffer
                })?);
            }
            for worker in batch {
                out.write_all(&worker.join().unwrap())?;
            }
            Ok(())
        })?;
    }
}

fn run() -> Result<(), CliError> {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| format!("argument must be valid UTF-8: {arg:?}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut args = arguments.iter().map(String::as_str).peekable();
    let mut output = Output::Text;
    if args.next_if_eq(&"--jsonl").is_some() {
        output = Output::JsonLines;
    }
    let mode = match args.peek().copied() {
        Some("help" | "-h" | "--help") => {
            args.next();
            let topic = args.next();
            if let Some(extra) = args.next() {
                return Err(format!("unexpected help argument {extra:?}").into());
            }
            return help(topic);
        }
        Some("--version" | "-V") if arguments.len() == 1 => {
            writeln!(
                io::stdout().lock(),
                "ja-segmenter {}",
                env!("CARGO_PKG_VERSION")
            )?;
            return Ok(());
        }
        Some("sentences" | "paragraphs" | "delimiters") => args.next().unwrap(),
        Some("split-quotes" | "keep-quotes") | None => "sentences",
        Some(option) if option.starts_with('-') => "sentences",
        Some(name) => {
            return Err(format!("unknown command {name:?}; see 'ja-segmenter --help'").into());
        }
    };
    if mode != "delimiters" && args.clone().any(|arg| matches!(arg, "-h" | "--help")) {
        return help(Some(mode));
    }
    let mut quote_mode = None;
    let mut attribution = false;
    let mut workers = None;
    let mut validate_first = false;
    let mut line_buffered = false;
    let mut paragraph_mode = ParagraphMode::default();
    let delimiters = match mode {
        "delimiters" => {
            Some(Delimiters::new(&args.collect::<Vec<_>>()).map_err(|e| e.to_string())?)
        }
        "sentences" => {
            while let Some(arg) = args.next() {
                match arg {
                    "keep-quotes" | "split-quotes" if quote_mode.is_some() => {
                        return Err("supply only one sentence mode".into());
                    }
                    "keep-quotes" => quote_mode = Some(QuotePolicy::Keep),
                    "split-quotes" => quote_mode = Some(QuotePolicy::Split),
                    "--join-attribution" if !attribution => attribution = true,
                    "--spans" => output.select(Output::Spans)?,
                    "--jsonl" => output.select(Output::JsonLines)?,
                    "--line-buffered" if !line_buffered => line_buffered = true,
                    "--validate-first" if !validate_first => validate_first = true,
                    arg if arg == "--threads" || arg.starts_with("--threads=") => {
                        if workers.is_some() {
                            return Err("duplicate option --threads".into());
                        }
                        let value = arg
                            .strip_prefix("--threads=")
                            .or_else(|| args.next())
                            .ok_or("--threads requires a positive integer")?;
                        workers = Some(value.parse::<NonZeroUsize>().map_err(|_| {
                            format!("--threads requires a positive integer, got {value:?}")
                        })?);
                    }
                    "--join-attribution" | "--validate-first" | "--line-buffered" => {
                        return Err(format!("duplicate option {arg}").into());
                    }
                    _ => return Err(format!(
                        "unexpected sentence argument {arg:?}; see 'ja-segmenter help sentences'"
                    )
                    .into()),
                }
            }
            None
        }
        "paragraphs" => {
            let mut mode_seen = false;
            for arg in args {
                if arg == "--jsonl" {
                    output.select(Output::JsonLines)?;
                    continue;
                }
                if mode_seen {
                    return Err(format!("unexpected paragraph argument {arg:?}").into());
                }
                paragraph_mode = match arg {
                    "blank-line" => ParagraphMode::BlankLine,
                    "line" => ParagraphMode::Line,
                    "indented" => ParagraphMode::Indented,
                    value => return Err(format!(
                        "unknown paragraph mode {value:?}; expected blank-line, line, or indented"
                    )
                    .into()),
                };
                mode_seen = true;
            }
            None
        }
        _ => unreachable!(),
    };
    if line_buffered && validate_first {
        return Err("--line-buffered and --validate-first cannot be combined".into());
    }
    let quotes = quote_mode.unwrap_or_default();
    let stdout = io::stdout().lock();
    let mut out = if stdout.is_terminal() {
        io::BufWriter::new(stdout)
    } else {
        io::BufWriter::with_capacity(64 * 1024, stdout)
    };
    let count = workers.filter(|n| n.get() > 1).map_or(1, |n| {
        n.get().min(
            std::thread::available_parallelism()
                .unwrap_or(NonZeroUsize::MIN)
                .get(),
        )
    });
    let write_batch = |text: &str, offset, out: &mut _| {
        if count > 1 && text.len() >= 512 * 1024 {
            parallel_sentences(offset, text, count, quotes, attribution, output, out)
        } else {
            write_sentences(offset, text, quotes, attribution, output, out)
        }
    };
    if mode == "sentences" && !validate_first {
        let mut offset = 0;
        let target = if line_buffered {
            NonZeroUsize::MIN
        } else {
            NonZeroUsize::new(count.min(16) * 512 * 1024).unwrap()
        };
        read_sentence_chunks(io::stdin().lock(), target, attribution, |text| {
            write_batch(text, offset, &mut out)?;
            offset += text.len() as u64;
            out.flush()
        })?;
        return Ok(());
    }
    let mut input = Vec::new();
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        // File::read_to_end can reserve the remaining size of redirected files.
        match io::stdin().as_fd().try_clone_to_owned() {
            Ok(fd) => std::fs::File::from(fd).read_to_end(&mut input)?,
            Err(_) => io::stdin().lock().read_to_end(&mut input)?,
        };
    }
    #[cfg(not(unix))]
    io::stdin().lock().read_to_end(&mut input)?;
    let text = simdutf8::basic::from_utf8(&input).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })?;
    if mode == "sentences" {
        write_batch(text, 0, &mut out)?;
    } else {
        let mut first = true;
        let mut result = Ok(());
        let emit = |s: &str| {
            if result.is_ok() {
                result = (|| {
                    if !first && mode == "paragraphs" && output == Output::Text {
                        writeln!(out)?;
                    }
                    first = false;
                    output.write(&mut out, s, text, 0)
                })();
            }
        };
        if let Some(d) = delimiters {
            d.split(text, emit);
        } else {
            paragraph_mode.split(text, emit);
        }
        result?;
    }
    out.flush()?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    let (code, message) = match run() {
        Ok(()) => return std::process::ExitCode::SUCCESS,
        Err(CliError::Io(e)) if e.kind() == io::ErrorKind::BrokenPipe => {
            return std::process::ExitCode::SUCCESS;
        }
        Err(CliError::Io(e)) => (1, e.to_string()),
        Err(CliError::Usage(message)) => (2, message),
    };
    let _ = writeln!(io::stderr().lock(), "ja-segmenter: {message}");
    std::process::ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_spans_cross_four_gibibytes() {
        let mut output = Vec::new();
        write_sentences(
            u64::from(u32::MAX) - 2,
            "甲。乙。",
            QuotePolicy::Split,
            false,
            Output::Spans,
            &mut output,
        )
        .unwrap();
        assert_eq!(output, b"4294967293\t4294967299\n4294967299\t4294967305\n");
    }
}
