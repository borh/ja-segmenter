use ja_segmenter::{
    Delimiters, ParagraphMode, QuotePolicy, SentenceRules, read_sentence_chunks, sentence_chunks,
};
use std::io::{self, IsTerminal, Read, Write};
use std::num::NonZeroUsize;

const OVERVIEW: &str = "Split Japanese UTF-8 text from stdin and write segments to stdout.

Usage
  ja-segmenter [sentences] [MODE] [OPTIONS]
  ja-segmenter paragraphs [MODE]
  ja-segmenter delimiters STRING...
  ja-segmenter help [COMMAND]
  ja-segmenter --version";

const SENTENCES: &str = "Sentences (default)
  split-quotes       Split inside corner quotes (default).
  keep-quotes        Keep matched 「…」 and 『…』 intact on the same line.

  --join-attribution Join a short quote to a reporting clause on the next line.
  --spans            Write tab-separated start and exclusive end byte offsets.
                     Use spans when a sentence can contain a newline.
  --threads N        Use up to N workers, preserving order (default 1).
  --validate-first   Check the entire input for valid UTF-8 before writing.
                     By default, a late input error can leave earlier batches on stdout.";

const PARAGRAPHS: &str = "Paragraphs
  blank-line   Separate paragraphs at whitespace-only lines (default).
  line         Treat each nonblank line as one paragraph.
  indented     Start a paragraph after a blank line or at an ideographic space (U+3000).";

const DELIMITERS: &str = "Delimiters
  Supply one or more nonempty literal strings, including any leading hyphens.
  Keep each delimiter with the preceding text. The longest match at a position wins.";

fn help(topic: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let mut out = io::stdout().lock();
    match topic {
        Some("sentences") => writeln!(
            out,
            "Usage: ja-segmenter [sentences] [MODE] [OPTIONS]\n\n{SENTENCES}"
        )?,
        Some("paragraphs") => {
            writeln!(out, "Usage: ja-segmenter paragraphs [MODE]\n\n{PARAGRAPHS}")?
        }
        Some("delimiters") => writeln!(
            out,
            "Usage: ja-segmenter delimiters STRING...\n\n{DELIMITERS}"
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
    spans: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut result = Ok(());
    let mut emit = |s: &str| {
        if result.is_ok() {
            result = if spans {
                let start = offset + (s.as_ptr() as usize - chunk.as_ptr() as usize) as u64;
                (|| {
                    let mut digits = itoa::Buffer::new();
                    out.write_all(digits.format(start).as_bytes())?;
                    out.write_all(b"\t")?;
                    out.write_all(digits.format(start + s.len() as u64).as_bytes())?;
                    out.write_all(b"\n")
                })()
            } else {
                out.write_all(s.as_bytes())
                    .and_then(|()| out.write_all(b"\n"))
            };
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
    spans: bool,
    out: &mut impl Write,
) -> io::Result<()> {
    let chunk_offset =
        |chunk: &str| offset + (chunk.as_ptr() as usize - text.as_ptr() as usize) as u64;
    let chunk_bytes = text
        .len()
        .div_ceil(workers)
        .clamp(256 * 1024, 2 * 1024 * 1024);
    let mut chunks = sentence_chunks(text, NonZeroUsize::new(chunk_bytes).unwrap()).peekable();
    loop {
        let Some(first) = chunks.next() else {
            return Ok(());
        };
        if chunks.peek().is_none() {
            return write_sentences(chunk_offset(first), first, quotes, attribution, spans, out);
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
                        spans,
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

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|arg| {
            arg.into_string()
                .map_err(|arg| format!("argument must be valid UTF-8: {arg:?}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut args = arguments.iter().map(String::as_str).peekable();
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
    let mut spans = false;
    let mut workers = None;
    let mut validate_first = false;
    let mut paragraph_mode = ParagraphMode::default();
    let delimiters = match mode {
        "delimiters" => Some(Delimiters::new(&args.collect::<Vec<_>>())?),
        "sentences" => {
            while let Some(arg) = args.next() {
                match arg {
                    "keep-quotes" | "split-quotes" if quote_mode.is_some() => {
                        return Err("supply only one sentence mode".into());
                    }
                    "keep-quotes" => quote_mode = Some(QuotePolicy::Keep),
                    "split-quotes" => quote_mode = Some(QuotePolicy::Split),
                    "--join-attribution" if !attribution => attribution = true,
                    "--spans" if !spans => spans = true,
                    "--validate-first" if !validate_first => validate_first = true,
                    "--threads" if workers.is_none() => {
                        let value = args.next().ok_or("--threads requires a positive integer")?;
                        workers = Some(value.parse::<NonZeroUsize>().map_err(|_| {
                            format!("--threads requires a positive integer, got {value:?}")
                        })?);
                    }
                    "--join-attribution" | "--spans" | "--validate-first" | "--threads" => {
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
            paragraph_mode =
                match args.next() {
                    None | Some("blank-line") => ParagraphMode::BlankLine,
                    Some("line") => ParagraphMode::Line,
                    Some("indented") => ParagraphMode::Indented,
                    Some(value) => return Err(format!(
                        "unknown paragraph mode {value:?}; expected blank-line, line, or indented"
                    )
                    .into()),
                };
            if let Some(extra) = args.next() {
                return Err(format!("unexpected paragraph argument {extra:?}").into());
            }
            None
        }
        _ => unreachable!(),
    };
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
            parallel_sentences(offset, text, count, quotes, attribution, spans, out)
        } else {
            write_sentences(offset, text, quotes, attribution, spans, out)
        }
    };
    if mode == "sentences" && !validate_first {
        let mut offset = 0;
        let target = NonZeroUsize::new(count.min(16) * 512 * 1024).unwrap();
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
                    if !first && mode == "paragraphs" {
                        writeln!(out)?;
                    }
                    first = false;
                    writeln!(out, "{s}")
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

fn main() {
    if let Err(e) = run() {
        if e.downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
        {
            return;
        }
        let _ = writeln!(io::stderr().lock(), "ja-segmenter: {e}");
        std::process::exit(1);
    }
}
