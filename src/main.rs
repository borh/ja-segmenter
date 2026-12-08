use ja_segmenter::{
    Delimiters, ParagraphMode, QuotePolicy, SentenceRules, read_sentence_chunks, sentence_chunks,
};
use std::io::{self, IsTerminal, Read, Write};
use std::num::NonZeroUsize;

const USAGE: &str = "ja-segmenter [sentences [split-quotes|keep-quotes] [--join-attribution] [--spans] [--threads N] [--validate-first] | paragraphs [blank-line|line|indented] | delimiters STRING...] < input.txt";

const HELP: &str = r#"Split Japanese UTF-8 text from standard input and write the segments to standard output.

Usage
  ja-segmenter [sentences [MODE] [--join-attribution] [--spans] [--threads N] [--validate-first]] < input.txt
  ja-segmenter paragraphs [MODE] < input.txt
  ja-segmenter delimiters STRING... < input.txt

Sentences (default)
  split-quotes Apply sentence punctuation rules inside corner quotes too (default).
  keep-quotes  Keep matched 「…」 and 『…』 intact on the same line.

  --join-attribution  Join a short quote to a likely reporting clause on the next line.

  --spans      Write start and exclusive end UTF-8 byte offsets, separated by a tab.
               Use spans when a sentence can contain a newline.
  --threads N  Use up to N workers on large inputs, preserving order (default 1).
  --validate-first  Check the entire input for valid UTF-8 before writing.
                    By default, a late input error can leave earlier batches on stdout.

Paragraphs
  blank-line   Separate paragraphs at whitespace-only lines (default).
  line         Treat each nonblank line as one paragraph.
  indented     Start a paragraph at a line beginning with an ideographic space (U+3000)
               or after a blank line. Keep other line breaks inside the paragraph.

Other commands
  delimiters   Split after each literal delimiter, keeping it with the preceding text.
               Use the longest delimiter when several start at the same position.

Examples
  ja-segmenter sentences keep-quotes < novel.txt
  ja-segmenter sentences --join-attribution --spans < dialogue.txt
  ja-segmenter delimiters '。' '！？' < notes.txt"#;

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
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "sentences".into());
    let mut quotes = QuotePolicy::default();
    let mut attribution = false;
    let mut spans = false;
    let mut workers = None;
    let mut validate_first = false;
    let mut paragraph_mode = ParagraphMode::default();
    let delimiters = match mode.as_str() {
        "--help" | "-h" => {
            println!("{HELP}");
            return Ok(());
        }
        "delimiters" => Some(Delimiters::new(&args.collect::<Vec<_>>())?),
        "sentences" => {
            let mut args = args.peekable();
            if args.peek().is_some_and(|arg| !arg.starts_with("--")) {
                quotes = match args.next().as_deref() {
                    Some("keep-quotes") => QuotePolicy::Keep,
                    Some("split-quotes") => QuotePolicy::Split,
                    _ => return Err(USAGE.into()),
                };
            }
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--join-attribution" if !attribution => attribution = true,
                    "--spans" if !spans => spans = true,
                    "--validate-first" if !validate_first => validate_first = true,
                    "--threads" if workers.is_none() => {
                        workers = Some(
                            args.next()
                                .and_then(|n| n.parse::<NonZeroUsize>().ok())
                                .ok_or(USAGE)?,
                        );
                    }
                    _ => return Err(USAGE.into()),
                }
            }
            None
        }
        "paragraphs" => {
            paragraph_mode = match args.next().as_deref() {
                None | Some("blank-line") => ParagraphMode::BlankLine,
                Some("line") => ParagraphMode::Line,
                Some("indented") => ParagraphMode::Indented,
                _ => return Err(USAGE.into()),
            };
            if args.next().is_some() {
                return Err(USAGE.into());
            }
            None
        }
        _ => return Err(USAGE.into()),
    };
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
        eprintln!("{e}");
        std::process::exit(1);
    }
}
