use super::CliError;
use ja_segmenter::{Delimiters, ParagraphMode, QuotePolicy};
use std::num::NonZeroUsize;

const CONFLICT: &str = "--jsonl and --spans cannot be combined";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum TextFormat {
    #[default]
    Plain,
    JsonLines,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Output {
    Text(TextFormat),
    Spans,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Utf8Policy {
    #[default]
    Replace,
    Strict,
}

pub(super) enum SentenceInput {
    Stream {
        line_buffered: bool,
        utf8: Utf8Policy,
    },
    ValidateFirst,
}

pub(super) struct SentenceOptions {
    pub(super) quotes: QuotePolicy,
    pub(super) attribution: bool,
    pub(super) workers: Option<NonZeroUsize>,
    pub(super) input: SentenceInput,
    pub(super) output: Output,
}

#[derive(Default)]
pub(super) struct CommonOptions {
    pub(super) format: TextFormat,
    pub(super) utf8: Utf8Policy,
}

impl CommonOptions {
    fn consume(&mut self, arg: &str) -> Result<bool, CliError> {
        match arg {
            "--strict-utf8" if self.utf8 == Utf8Policy::Strict => {
                return Err("duplicate option --strict-utf8".into());
            }
            "--strict-utf8" => self.utf8 = Utf8Policy::Strict,
            "--jsonl" if self.format == TextFormat::JsonLines => {
                return Err("duplicate option --jsonl".into());
            }
            "--jsonl" => self.format = TextFormat::JsonLines,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

pub(super) enum Splitter {
    Paragraphs(ParagraphMode),
    Delimiters(Delimiters),
}

pub(super) enum Command<'a> {
    Help(Option<&'a str>),
    Version,
    Sentences(SentenceOptions),
    Whole(Splitter, CommonOptions),
}

pub(super) fn parse(arguments: &[String]) -> Result<Command<'_>, CliError> {
    let mut args = arguments.iter().map(String::as_str).peekable();
    let mut common = CommonOptions::default();
    while let Some(&arg) = args.peek() {
        if !common.consume(arg)? {
            break;
        }
        args.next();
    }
    let mode = match args.peek().copied() {
        Some("help" | "-h" | "--help") => {
            args.next();
            let topic = args.next();
            if let Some(extra) = args.next() {
                return Err(format!("unexpected help argument {extra:?}").into());
            }
            return Ok(Command::Help(topic));
        }
        Some("--version" | "-V") if arguments.len() == 1 => {
            return Ok(Command::Version);
        }
        Some("sentences" | "paragraphs" | "delimiters") => args.next().unwrap(),
        Some("split-quotes" | "keep-quotes") | None => "sentences",
        Some(option) if option.starts_with('-') => "sentences",
        Some(name) => {
            return Err(format!("unknown command {name:?}; see 'ja-segmenter --help'").into());
        }
    };
    if mode != "delimiters" && args.clone().any(|arg| matches!(arg, "-h" | "--help")) {
        return Ok(Command::Help(Some(mode)));
    }
    if mode == "delimiters" {
        let d = Delimiters::new(&args.collect::<Vec<_>>()).map_err(|e| e.to_string())?;
        return Ok(Command::Whole(Splitter::Delimiters(d), common));
    }
    if mode == "paragraphs" {
        let mut layout = None;
        for arg in args {
            if common.consume(arg)? {
                continue;
            }
            if layout.is_some() {
                return Err(format!("unexpected paragraph argument {arg:?}").into());
            }
            layout =
                Some(match arg {
                    "blank-line" => ParagraphMode::BlankLine,
                    "line" => ParagraphMode::Line,
                    "indented" => ParagraphMode::Indented,
                    value => return Err(format!(
                        "unknown paragraph mode {value:?}; expected blank-line, line, or indented"
                    )
                    .into()),
                });
        }
        return Ok(Command::Whole(
            Splitter::Paragraphs(layout.unwrap_or_default()),
            common,
        ));
    }
    parse_sentences(args, common).map(Command::Sentences)
}

fn parse_sentences<'a>(
    mut args: impl Iterator<Item = &'a str>,
    mut common: CommonOptions,
) -> Result<SentenceOptions, CliError> {
    let mut quote_mode = None;
    let mut attribution = false;
    let mut workers = None;
    let mut line_buffered = false;
    let mut validate_first = false;
    let mut spans = false;
    while let Some(arg) = args.next() {
        if common.consume(arg)? {
            if spans && common.format == TextFormat::JsonLines {
                return Err(CONFLICT.into());
            }
            continue;
        }
        match arg {
            "keep-quotes" | "split-quotes" if quote_mode.is_some() => {
                return Err("supply only one sentence mode".into());
            }
            "keep-quotes" => quote_mode = Some(QuotePolicy::Keep),
            "split-quotes" => quote_mode = Some(QuotePolicy::Split),
            "--join-attribution" if !attribution => attribution = true,
            "--spans" if common.format == TextFormat::JsonLines => return Err(CONFLICT.into()),
            "--spans" if spans => return Err("duplicate option --spans".into()),
            "--spans" => spans = true,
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
            _ => {
                return Err(format!(
                    "unexpected sentence argument {arg:?}; see 'ja-segmenter help sentences'"
                )
                .into());
            }
        }
    }
    let input = match (validate_first, line_buffered) {
        (true, true) => {
            return Err("--line-buffered and --validate-first cannot be combined".into());
        }
        (true, false) => SentenceInput::ValidateFirst,
        (false, line_buffered) => SentenceInput::Stream {
            line_buffered,
            utf8: common.utf8,
        },
    };
    Ok(SentenceOptions {
        quotes: quote_mode.unwrap_or_default(),
        attribution,
        workers,
        input,
        output: if spans {
            Output::Spans
        } else {
            Output::Text(common.format)
        },
    })
}
