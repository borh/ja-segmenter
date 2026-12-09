mod cli;
mod stream;
use cli::{Command, Output, SentenceInput, SentenceOptions, Splitter, TextFormat, Utf8Policy};
use ja_segmenter::{QuotePolicy, SentenceRules, sentence_chunks_with_attribution};
use std::io::{self, IsTerminal, Read, Write};
use std::num::NonZeroUsize;

const OVERVIEW: &str = "Split Japanese UTF-8 text from stdin and write segments to stdout.

Usage
  ja-segmenter [--strict-utf8] [--jsonl] [sentences] [MODE] [OPTIONS]
  ja-segmenter [--strict-utf8] [--jsonl] paragraphs [MODE]
  ja-segmenter [--strict-utf8] [--jsonl] delimiters STRING...
  ja-segmenter help [COMMAND]
  ja-segmenter --version";

const INPUT: &str =
    "Malformed UTF-8 on stdin is replaced with �. A warning on stderr gives the first
affected input byte (counting from zero). Use --strict-utf8 to fail instead.";

const SENTENCES: &str = "Sentences (default)
  split-quotes       Split inside corner quotes (default).
  keep-quotes        Keep matched 「…」 and 『…』 intact on the same line.

  --join-attribution Join a short quote to a reporting clause on the next line.
  --spans            Write start and exclusive end byte offsets in the original input.
  --jsonl            Write one JSON string per sentence. Incompatible with --spans.
  --threads N        Use up to N workers (default 1). Output stays in input order.
                     Also accepts --threads=N.
  --line-buffered    Flush each completed line. Joining a quotation can delay output
                     until the following line or EOF.
  --strict-utf8      Fail on malformed input. Earlier batches may already be on stdout.
  --validate-first   Validate all input before writing. Implies --strict-utf8.
                     Incompatible with --line-buffered.";

const PARAGRAPHS: &str = "Paragraphs
  blank-line   Separate paragraphs at whitespace-only lines (default).
  line         Treat each nonblank line as one paragraph.
  indented     Start a paragraph after a blank line or on a line beginning with U+3000.
  --jsonl      Write one JSON string per paragraph.";

const DELIMITERS: &str = "Delimiters
  Supply one or more nonempty literal strings, including any leading hyphens.
  For JSON output, use ja-segmenter --jsonl delimiters STRING...
  Split after each match. At the same position, use the longest delimiter.";

enum CliError {
    Usage(String),
    Read(io::Error),
    Write(io::Error),
    Spawn(io::Error),
    InvalidUtf8(u64),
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

impl Output {
    fn write(
        self,
        out: &mut impl Write,
        segment: &str,
        chunk: &str,
        offset: u64,
    ) -> io::Result<()> {
        match self {
            Self::Text(TextFormat::Plain) => out.write_all(segment.as_bytes())?,
            Self::Text(TextFormat::JsonLines) => serde_json::to_writer(&mut *out, segment)?,
            Self::Spans => {
                let start = offset + (segment.as_ptr() as usize - chunk.as_ptr() as usize) as u64;
                return write_span(out, start, start + segment.len() as u64);
            }
        }
        out.write_all(b"\n")
    }
}

fn write_span(out: &mut impl Write, start: u64, end: u64) -> io::Result<()> {
    let mut digits = itoa::Buffer::new();
    out.write_all(digits.format(start).as_bytes())?;
    out.write_all(b"\t")?;
    out.write_all(digits.format(end).as_bytes())?;
    out.write_all(b"\n")
}

fn report_invalid(policy: Utf8Policy) -> impl FnMut(u64) -> Result<(), CliError> {
    let mut warned = false;
    move |first| {
        if policy == Utf8Policy::Strict {
            return Err(CliError::InvalidUtf8(first));
        }
        if !warned {
            let _ = writeln!(
                io::stderr().lock(),
                "ja-segmenter: malformed UTF-8 at input byte {first}; replacing invalid sequences with U+FFFD"
            );
            warned = true;
        }
        Ok(())
    }
}

fn help(topic: Option<&str>, out: &mut impl Write) -> Result<(), CliError> {
    match topic {
        Some("sentences") => writeln!(
            out,
            "Usage: ja-segmenter [--strict-utf8] [--jsonl] [sentences] [MODE] [OPTIONS]\n\n{SENTENCES}\n\n{INPUT}"
        ),
        Some("paragraphs") => writeln!(
            out,
            "Usage: ja-segmenter [--strict-utf8] [--jsonl] paragraphs [MODE]\n\n{PARAGRAPHS}\n\n{INPUT}"
        ),
        Some("delimiters") => writeln!(
            out,
            "Usage: ja-segmenter [--strict-utf8] [--jsonl] delimiters STRING...\n\n{DELIMITERS}\n\n{INPUT}"
        ),
        Some(name) => return Err(format!("unknown help topic {name:?}").into()),
        None => writeln!(
            out,
            "{OVERVIEW}\n\n{SENTENCES}\n\n{PARAGRAPHS}\n\n{DELIMITERS}\n\n{INPUT}"
        ),
    }.map_err(CliError::Write)?;
    out.flush().map_err(CliError::Write)?;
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
    split_sentences(chunk, quotes, attribution, &mut emit);
    result
}

fn split_sentences(text: &str, quotes: QuotePolicy, attribution: bool, emit: impl FnMut(&str)) {
    let rules = SentenceRules::default();
    if attribution {
        rules.split_with_attribution(text, quotes, emit);
    } else {
        rules.split_with_quotes(text, quotes, emit);
    }
}

fn repaired_spans(
    bytes: &[u8],
    text: &str,
    offset: u64,
    quotes: QuotePolicy,
    attribution: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    // Segment endpoints arrive in order. Translate them with one forward pass over repairs.
    let mut decoded_end = 0;
    let mut repairs = bytes
        .utf8_chunks()
        .filter_map(|chunk| {
            decoded_end += chunk.valid().len();
            let n = chunk.invalid().len();
            if n == 0 {
                return None;
            }
            decoded_end += '�'.len_utf8();
            Some((decoded_end, '�'.len_utf8() - n))
        })
        .peekable();
    let mut extra = 0;
    let mut original = |i| {
        while let Some((_, delta)) = repairs.next_if(|&(end, _)| end <= i) {
            extra += delta;
        }
        offset + (i - extra) as u64
    };
    let mut result = Ok(());
    split_sentences(text, quotes, attribution, |s| {
        if result.is_ok() {
            let i = s.as_ptr() as usize - text.as_ptr() as usize;
            result = write_span(out, original(i), original(i + s.len()));
        }
    });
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
) -> Result<(), CliError> {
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
            return write_sentences(chunk_offset(first), first, quotes, attribution, output, out)
                .map_err(CliError::Write);
        }
        std::thread::scope(|scope| -> Result<(), CliError> {
            let mut batch = Vec::new();
            for chunk in std::iter::once(first).chain(chunks.by_ref().take(workers - 1)) {
                batch.push(
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || {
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
                        })
                        .map_err(CliError::Spawn)?,
                );
            }
            for worker in batch {
                out.write_all(&worker.join().unwrap())
                    .map_err(CliError::Write)?;
            }
            Ok(())
        })?;
    }
}

fn read_stdin() -> io::Result<Vec<u8>> {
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
    Ok(input)
}

fn run_sentences(options: SentenceOptions, out: &mut impl Write) -> Result<(), CliError> {
    let SentenceOptions {
        quotes,
        attribution,
        workers,
        input,
        output,
    } = options;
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
            write_sentences(offset, text, quotes, attribution, output, out).map_err(CliError::Write)
        }
    };
    match input {
        SentenceInput::ValidateFirst => {
            let bytes = read_stdin().map_err(CliError::Read)?;
            let text = stream::decode(&bytes, 0, &mut report_invalid(Utf8Policy::Strict))?;
            write_batch(&text, 0, out)
        }
        SentenceInput::Stream {
            line_buffered,
            utf8,
        } => {
            let target = if line_buffered {
                NonZeroUsize::MIN
            } else {
                NonZeroUsize::new(count.min(16) * 512 * 1024).unwrap()
            };
            stream::read_chunks(
                io::stdin().lock(),
                target,
                attribution,
                CliError::Read,
                report_invalid(utf8),
                |bytes, text, offset| {
                    if output == Output::Spans && bytes.len() != text.len() {
                        repaired_spans(bytes, text, offset, quotes, attribution, out)
                            .map_err(CliError::Write)?;
                    } else {
                        write_batch(text, offset, out)?;
                    }
                    out.flush().map_err(CliError::Write)
                },
            )
        }
    }
}

fn run_whole(
    splitter: Splitter,
    format: TextFormat,
    utf8: Utf8Policy,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let input = read_stdin().map_err(CliError::Read)?;
    let text = stream::decode(&input, 0, &mut report_invalid(utf8))?;
    let blank_lines = matches!(splitter, Splitter::Paragraphs(_)) && format == TextFormat::Plain;
    let mut first = true;
    let mut result = Ok(());
    let mut emit = |segment: &str| {
        if result.is_ok() {
            result = (|| {
                if !first && blank_lines {
                    writeln!(out)?;
                }
                first = false;
                Output::Text(format).write(out, segment, &text, 0)
            })();
        }
    };
    match splitter {
        Splitter::Paragraphs(mode) => mode.split(&text, &mut emit),
        Splitter::Delimiters(d) => d.split(&text, emit),
    }
    result.map_err(CliError::Write)
}

fn run() -> Result<(), CliError> {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| format!("argument must be valid UTF-8: {arg:?}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let command = cli::parse(&arguments)?;
    let stdout = io::stdout().lock();
    let mut out = if stdout.is_terminal() {
        io::BufWriter::new(stdout)
    } else {
        io::BufWriter::with_capacity(64 * 1024, stdout)
    };
    match command {
        Command::Help(topic) => return help(topic, &mut out),
        Command::Version => {
            writeln!(out, "ja-segmenter {}", env!("CARGO_PKG_VERSION")).map_err(CliError::Write)?
        }
        Command::Sentences(options) => run_sentences(options, &mut out)?,
        Command::Whole(splitter, options) => {
            run_whole(splitter, options.format, options.utf8, &mut out)?
        }
    }
    out.flush().map_err(CliError::Write)?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    let (code, message) = match run() {
        Ok(()) => return std::process::ExitCode::SUCCESS,
        Err(CliError::Write(e)) if e.kind() == io::ErrorKind::BrokenPipe => {
            return std::process::ExitCode::SUCCESS;
        }
        Err(CliError::Read(e)) => (1, format!("reading stdin: {e}")),
        Err(CliError::Write(e)) => (1, format!("writing stdout: {e}")),
        Err(CliError::Spawn(e)) => (1, format!("starting sentence worker: {e}")),
        Err(CliError::InvalidUtf8(first)) => (
            1,
            format!("input did not contain valid UTF-8 at byte {first}"),
        ),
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
