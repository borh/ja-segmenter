use ja_segmenter::{Delimiters, paragraphs, sentences};

#[test]
fn sentence_context() {
    for (input, expected) in [
        ("。。。", vec!["。", "。。"]),
        ("「一。二」例。次", vec!["「一。", "二」例。", "次"]),
        ("１．例！笑…まだ。\na.b", vec!["１．例！笑…まだ。", "a.b"]),
        ("前。後）末。次", vec!["前。後）末。", "次"]),
    ] {
        let mut actual = Vec::new();
        sentences(input, |s| actual.push(s));
        assert_eq!(actual, expected);
    }
}

#[test]
fn paragraphs_preserve_internal_crlf() {
    let mut parts = Vec::new();
    paragraphs("甲\r\n乙\r\n　\r\n丙", |s| parts.push(s));
    assert_eq!(parts, ["甲\r\n乙", "丙"]);
}

#[test]
fn overlapping_delimiters_match_the_longest_literal() {
    let mut parts = Vec::new();
    Delimiters::new(&["。", "。終"])
        .unwrap()
        .split("甲。終乙。", |s| parts.push(s));
    assert_eq!(parts, ["甲。終", "乙。"]);
    assert!(Delimiters::new(&[""]).is_err());
}

#[test]
fn custom_endings_split_sentences_and_continuations_suppress_a_cut() {
    let rules = ja_segmenter::SentenceRules {
        additional_endings: "♪",
        continuations: "草",
    };
    let mut segments = Vec::new();
    rules.split("歌♪次！草。終", |s| segments.push(s));
    assert_eq!(segments, ["歌♪", "次！草。", "終"]);
}

#[test]
fn quotation_scope_and_attribution() {
    use ja_segmenter::{QuotePolicy::*, SentenceRules};
    let rules = SentenceRules::default();
    for (policy, text, expected) in [
        (
            Keep,
            "彼は「待て！戻れ。今だ」と言う。次",
            vec!["彼は「待て！戻れ。今だ」と言う。", "次"],
        ),
        (
            Split,
            "彼は「待て！戻れ。今だ」と言う。次",
            vec!["彼は「待て！", "戻れ。", "今だ」と言う。", "次"],
        ),
        (
            Keep,
            "「外『中！次』。後！」と。次",
            vec!["「外『中！次』。後！」と。", "次"],
        ),
        (Keep, "「未完。次", vec!["「未完。", "次"]),
        (
            Keep,
            "「一！二」後。三』四。五\n「未完。六",
            vec!["「一！二」後。", "三』四。", "五", "「未完。", "六"],
        ),
        (
            Split,
            "「（甲。乙）。丙。」と言う。次",
            vec!["「（甲。乙）。", "丙。」と言う。", "次"],
        ),
    ] {
        let mut actual = Vec::new();
        rules.split_with_quotes(text, policy, |s| actual.push(s));
        assert_eq!(actual, expected);
    }
}

#[test]
fn attribution_keeps_source_whitespace_and_distinguishes_connectives() {
    let input = "「帰る」\r\n　と言った。\n「待つ」\nところが、日が暮れた。\n『別』\n\nと答えた。";
    let mut sentences = Vec::new();
    ja_segmenter::SentenceRules::default().split_with_attribution(
        input,
        ja_segmenter::QuotePolicy::Keep,
        |s| sentences.push(s),
    );
    assert_eq!(
        sentences,
        [
            "「帰る」\r\n　と言った。",
            "「待つ」",
            "ところが、日が暮れた。",
            "『別』",
            "と答えた。"
        ]
    );
}

#[test]
fn attribution_can_join_the_last_segment_of_a_split_quotation() {
    let input = "彼は「待て。戻れ」\nと言った。次へ。";
    let rules = ja_segmenter::SentenceRules::default();
    for (policy, expected) in [
        (
            ja_segmenter::QuotePolicy::Split,
            vec!["彼は「待て。", "戻れ」\nと言った。", "次へ。"],
        ),
        (
            ja_segmenter::QuotePolicy::Keep,
            vec!["彼は「待て。戻れ」\nと言った。", "次へ。"],
        ),
    ] {
        let mut actual = Vec::new();
        rules.split_with_attribution(input, policy, |s| actual.push(s));
        assert_eq!(actual, expected);
    }
}

#[test]
fn attribution_cli_reports_utf8_offsets() {
    let text = "　「北へ」\r\n　と言った。\n次。";
    let output = run_bytes(
        &["sentences", "--join-attribution", "--spans"],
        text.as_bytes(),
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"3\t35\n36\t42\n");
}

#[test]
fn built_in_scan_matches_custom_rule_scan_across_byte_alignments() {
    use ja_segmenter::{QuotePolicy, SentenceRules};

    // An ending absent from the input selects the general Unicode scanner.
    let general = SentenceRules {
        additional_endings: "\0",
        continuations: "笑草",
    };
    let built_in = SentenceRules {
        additional_endings: "",
        continuations: general.continuations,
    };
    let marks = ".!?．。！？…()（）「」『』【】［］〔〕〈〉《》";
    for pad in 0..64 {
        for mark in marks.chars() {
            let text = format!(
                "{}甲乙𠮟{mark}次。「外『内！次』」\r\n{}１．２。？！草……」{}{}!!!!!!!!!!!!!!!!!!!!{}",
                "あ".repeat(pad),
                "a".repeat(96 - pad),
                "𠮟。".repeat(48),
                "a".repeat(pad),
                "木".repeat(12),
            );
            for policy in [QuotePolicy::Keep, QuotePolicy::Split] {
                let mut expected = Vec::new();
                let mut actual = Vec::new();
                general.split_with_quotes(&text, policy, |s| expected.push(s));
                built_in.split_with_quotes(&text, policy, |s| actual.push(s));
                assert_eq!(actual, expected, "padding {pad}, mark {mark}");
            }
        }
    }
}

#[test]
fn mixed_sentence_lengths_preserve_source_slices() {
    let parts = [6, 127, 128, 129, 16383, 16384, 16385, 7]
        .map(|len| format!("{}。", "x".repeat(len - "。".len())));
    let text = parts.concat();
    let mut actual = Vec::new();
    sentences(&text, |s| actual.push(s));
    assert_eq!(actual, parts);
}

#[test]
fn independent_sentence_chunks_preserve_source_spans_and_attribution() {
    use ja_segmenter::{QuotePolicy, SentenceRules, sentence_chunks};
    use std::num::NonZeroUsize;

    let text = "…甲。乙\r\n　「行く」\n　と言い「まだ」\r\n　って答えた。\n…。\n\nところが。\n「未完。\n。！）\n終♪";
    let rules = SentenceRules {
        additional_endings: "♪",
        ..Default::default()
    };
    for (policy, join) in [
        (QuotePolicy::Keep, false),
        (QuotePolicy::Split, false),
        (QuotePolicy::Keep, true),
        (QuotePolicy::Split, true),
    ] {
        let scan = |chunks: Vec<&str>| {
            let mut spans = Vec::new();
            for chunk in chunks {
                let emit =
                    |s: &str| spans.push((s.as_ptr() as usize - text.as_ptr() as usize, s.len()));
                if join {
                    rules.split_with_attribution(chunk, policy, emit);
                } else {
                    rules.split_with_quotes(chunk, policy, emit);
                }
            }
            spans
        };
        let expected = scan(vec![text]);
        for size in 1..=text.len() + 1 {
            let chunks: Vec<_> = sentence_chunks(text, NonZeroUsize::new(size).unwrap()).collect();
            assert_eq!(chunks.concat(), text);
            assert_eq!(scan(chunks), expected, "target {size}");
        }
    }
}

#[test]
fn streaming_stops_on_callback_error() {
    use std::{io, num::NonZeroUsize};
    let mut calls = 0;
    let error = ja_segmenter::read_sentence_chunks(
        &b"first\nsecond\n"[..],
        NonZeroUsize::new(4).unwrap(),
        false,
        |_| {
            calls += 1;
            Err(io::ErrorKind::BrokenPipe.into())
        },
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(calls, 1);
}

#[test]
fn late_utf8_errors_preserve_only_previously_streamed_output() {
    let mut input = vec![b'x'; 512 * 1024];
    input.extend_from_slice(b"\n\xff");
    for validate_first in [false, true] {
        let mut args = vec!["sentences", "--spans", "--strict-utf8"];
        if validate_first {
            args.push("--validate-first");
        }
        let result = run_bytes(&args, &input);
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("valid UTF-8"));
        let expected = if validate_first { "" } else { "0\t524288\n" };
        assert_eq!(result.stdout, expected.as_bytes());
    }
}

#[test]
fn latin_abbreviations_before_particles_and_commas() {
    for input in [
        "担当はA.B.の研究員。次。",
        "候補はAb.、Cd.，Ef.。次。",
        "担当はPh.D.である。次。",
    ] {
        let mut parts = Vec::new();
        sentences(input, |s| parts.push(s));
        assert_eq!(parts, [input.strip_suffix("次。").unwrap(), "次。"]);
    }
    let mut parts = Vec::new();
    sentences("It ended.ここから。A.B. Next.", |s| parts.push(s));
    assert_eq!(parts, ["It ended.", "ここから。", "A.B.", "Next."]);
}

#[test]
fn threaded_cli_preserves_attribution_text_and_global_offsets() {
    let quote = "「行く」";
    let report = "\r\n　と答えた。";
    let half = 1024 * 1024;
    let mut text = "a".repeat(half - quote.len() - 1);
    text.push('\n');
    text.push_str(quote);
    assert_eq!(text.len(), half);
    text.push_str(report);
    text.push('\n');
    text.push_str(&"b".repeat(half - report.len() - 1));

    let output = |threads, format: Option<&str>, validate_first, join| {
        let mut args = vec!["sentences", threads];
        if join {
            args.push("--join-attribution");
        }
        if validate_first {
            args.push("--validate-first");
        }
        if let Some(format) = format {
            args.push(format);
        }
        let result = run_bytes(&args, text.as_bytes());
        assert!(result.status.success());
        result.stdout
    };
    for format in [None, Some("--spans"), Some("--jsonl")] {
        for join in [false, true] {
            let serial = output("--threads=1", format, false, join);
            assert!(!serial.is_empty());
            assert_eq!(serial, output("--threads=2", format, false, join));
            assert_eq!(serial, output("--threads=2", format, true, join));
        }
    }
}

#[test]
fn paragraph_boundaries_follow_the_selected_layout() {
    use ja_segmenter::ParagraphMode;
    let input = "\r\n甲。乙。\r\n 折返し\r\n　丙。\r\n続き\r\n　\r\n\n丁\n　末尾";
    for (mode, expected) in [
        (
            ParagraphMode::BlankLine,
            vec!["甲。乙。\r\n 折返し\r\n　丙。\r\n続き", "丁\n　末尾"],
        ),
        (
            ParagraphMode::Line,
            vec!["甲。乙。", "折返し", "丙。", "続き", "丁", "末尾"],
        ),
        (
            ParagraphMode::Indented,
            vec!["甲。乙。\r\n 折返し", "丙。\r\n続き", "丁", "末尾"],
        ),
    ] {
        let mut actual = Vec::new();
        mode.split(input, |s| actual.push(s));
        assert_eq!(actual, expected, "{mode:?}");
    }
}

#[test]
fn sentence_options_and_modes_work_without_the_command_name() {
    for args in [
        &["sentences", "keep-quotes", "--spans"][..],
        &["--spans", "keep-quotes"],
        &["keep-quotes", "--spans"],
    ] {
        let output = run_bytes(args, "「甲。乙」。次".as_bytes());
        assert!(output.status.success());
        assert_eq!(output.stdout, b"0\t18\n18\t21\n");
    }
}

#[test]
fn json_lines_round_trip_segment_text() {
    for (args, input, expected) in [
        (
            &["--threads", "2", "--jsonl", "--join-attribution"][..],
            "「行く」\r\nと言った。次。",
            &["「行く」\r\nと言った。", "次。"][..],
        ),
        (
            &["paragraphs", "blank-line", "--jsonl"],
            "a\"\t\\\0b\nc\n\nd",
            &["a\"\t\\\0b\nc", "d"],
        ),
        (
            &["--jsonl", "delimiters", "--jsonl"],
            "a\nb--jsonlc",
            &["a\nb--jsonl", "c"],
        ),
    ] {
        let output = run_bytes(args, input.as_bytes());
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        let records: Vec<String> = stdout
            .strip_suffix('\n')
            .unwrap()
            .split('\n')
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records, expected);
    }
}

#[test]
fn cli_help_and_argument_errors_use_separate_output_streams() {
    use std::process::Command;
    let cli = || Command::new(env!("CARGO_BIN_EXE_ja-segmenter"));
    for args in [
        ["sentences", "-h"],
        ["paragraphs", "--help"],
        ["help", "delimiters"],
    ] {
        let result = cli().args(args).output().unwrap();
        assert!(result.status.success());
        assert!(result.stdout.starts_with(b"Usage:"));
        assert!(result.stderr.is_empty());
    }
    for (args, expected) in [
        (&["--threads"][..], "positive integer"),
        (&["--threads", "0"], "positive integer"),
        (&["--threads="], "positive integer"),
        (&["--threads=0"], "positive integer"),
        (&["--threads=2", "--threads", "1"], "duplicate option"),
        (&["--jsonl", "--spans"], "cannot be combined"),
        (&["delimiters"], "at least one delimiter"),
        (&["help", "other"], "unknown help topic"),
        (&["--spans", "--spans"], "duplicate option --spans"),
        (&["--jsonl", "--jsonl"], "duplicate option --jsonl"),
        (
            &["--line-buffered", "--validate-first"],
            "cannot be combined",
        ),
        (&["paragraphs", "invalid"], "invalid"),
    ] {
        let result = cli().args(args).output().unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains(expected));
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_arguments_produce_a_cli_error() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, process::Command};
    let result = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"))
        .arg("delimiters")
        .arg(OsStr::from_bytes(b"\xff"))
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("argument must be valid UTF-8"));
}

#[test]
fn parallel_chunks_can_split_before_reporting_clauses_without_attribution() {
    use ja_segmenter::{sentence_chunks, sentence_chunks_with_attribution};
    use std::num::NonZeroUsize;

    let text = "「行く」\nと言い「待つ」\nと答えた。";
    let size = NonZeroUsize::MIN;
    assert_eq!(sentence_chunks(text, size).collect::<Vec<_>>(), [text]);
    assert_eq!(
        sentence_chunks_with_attribution(text, size, false).collect::<Vec<_>>(),
        ["「行く」", "\nと言い「待つ」", "\nと答えた。"]
    );
}

#[test]
fn line_buffered_output_arrives_while_stdin_is_open() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    use std::{sync::mpsc, thread, time::Duration};

    for join in [false, true] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"));
        command.args(["--line-buffered", "--spans"]);
        if join {
            command.arg("--join-attribution");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (send, receive) = mpsc::channel();
        let reader = thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                send.send(line.unwrap()).unwrap();
            }
        });
        let next = || receive.recv_timeout(Duration::from_secs(5)).unwrap();
        stdin.write_all("甲。\n".as_bytes()).unwrap();
        assert_eq!(next(), "0\t6");
        stdin.write_all("「帰る」\n".as_bytes()).unwrap();
        if join {
            stdin.write_all("と言った。\n".as_bytes()).unwrap();
            assert_eq!(next(), "7\t35");
            stdin.write_all("「次」\r\n乙。\n".as_bytes()).unwrap();
            assert_eq!(next(), "36\t45");
            assert_eq!(next(), "47\t53");
        } else {
            assert_eq!(next(), "7\t19");
        }
        drop(stdin);
        assert!(child.wait().unwrap().success());
        reader.join().unwrap();
    }
}

#[cfg(unix)]
#[test]
fn closed_json_output_pipe_exits_zero_with_empty_stderr() {
    use std::io::{Write, pipe};
    use std::process::{Command, Stdio};

    let (reader, writer) = pipe().unwrap();
    drop(reader);
    let mut child = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"))
        .arg("--jsonl")
        .stdin(Stdio::piped())
        .stdout(writer)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&vec![b'x'; 128 * 1024])
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
}

fn run_bytes(args: &[&str], input: &[u8]) -> std::process::Output {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(move || stdin.write_all(input).unwrap());
        child.wait_with_output().unwrap()
    })
}

#[test]
fn recover_text_and_source_spans_after_malformed_input() {
    let mut input = "�。\n".as_bytes().to_vec();
    input.extend_from_slice(b"\xe3\x81");
    input.extend_from_slice("。次。\n".as_bytes());
    input.extend_from_slice(b"\xf0\x9f\x92");
    for flags in [
        &["--line-buffered", "--spans"][..],
        &["--threads=2", "--spans"],
    ] {
        let out = run_bytes(flags, &input);
        assert!(out.status.success());
        assert_eq!(out.stdout, b"0\t6\n7\t12\n12\t18\n19\t22\n");
        assert_eq!(
            String::from_utf8(out.stderr)
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            [
                "ja-segmenter: malformed UTF-8 at input byte 7; replacing invalid sequences with U+FFFD"
            ]
        );
    }
    for (args, expected) in [
        (&["--jsonl"][..], vec!["�。", "�。", "次。", "�"]),
        (
            &["paragraphs", "line", "--jsonl"],
            vec!["�。", "�。次。", "�"],
        ),
        (
            &["--jsonl", "delimiters", "。"],
            vec!["�。", "�。", "次。", "�"],
        ),
    ] {
        let out = run_bytes(args, &input);
        assert!(out.status.success());
        assert_eq!(
            String::from_utf8(out.stdout)
                .unwrap()
                .lines()
                .map(|s| serde_json::from_str::<String>(s).unwrap())
                .collect::<Vec<_>>(),
            expected
        );
    }
    for args in [
        &["--validate-first"][..],
        &["paragraphs", "--strict-utf8"],
        &["--strict-utf8", "delimiters", "。"],
    ] {
        let out = run_bytes(args, &input);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8(out.stderr).unwrap().contains("byte 7"));
    }
    assert!(run_bytes(&[], "�。".as_bytes()).stderr.is_empty());
}

#[test]
fn repair_attribution_lookahead_and_preserve_following_offsets() {
    let mut input = "「帰る」\nと言".as_bytes().to_vec();
    input.push(0xff);
    input.extend_from_slice("った。次。".as_bytes());
    for flags in [
        &["--line-buffered", "--join-attribution", "--spans"][..],
        &["--join-attribution", "--threads=2", "--spans"],
    ] {
        let out = run_bytes(flags, &input);
        assert!(out.status.success());
        assert_eq!(
            out.stdout,
            format!(
                "0\t{}\n{}\t{}\n",
                input.len() - 6,
                input.len() - 6,
                input.len()
            )
            .as_bytes()
        );
    }
}

#[test]
fn utf8_across_stream_batch_target() {
    let mut bytes = vec![b'x'; 512 * 1024 - 1];
    bytes.extend_from_slice("日。\n次。".as_bytes());
    let end = bytes.len();
    let out = run_bytes(&["--spans"], &bytes);
    assert!(out.status.success() && out.stderr.is_empty());
    assert_eq!(
        out.stdout,
        format!("0\t{}\n{}\t{end}\n", end - 7, end - 6).as_bytes()
    );
}

#[test]
fn help_precedes_sentence_option_validation_and_remains_a_literal_delimiter() {
    let help = run_bytes(&["sentences", "--threads", "--help"], b"");
    assert!(help.status.success() && help.stderr.is_empty());
    assert!(help.stdout.starts_with(b"Usage:"));
    let literal = run_bytes(&["delimiters", "--help"], b"x--helpy");
    assert!(literal.status.success() && literal.stderr.is_empty());
    assert_eq!(literal.stdout, b"x--help\ny\n");
}

#[test]
fn malformed_quoted_line_is_reported_while_stdin_remains_open() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    for strict in [true, false] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"));
        cmd.args(["--line-buffered", "--join-attribution"]);
        if strict {
            cmd.arg("--strict-utf8");
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        let (send, recv) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut line = String::new();
            stderr.read_line(&mut line).unwrap();
            let _ = send.send(line);
            stderr.lines().collect::<Result<Vec<_>, _>>().unwrap()
        });
        input.write_all("先。\n「".as_bytes()).unwrap();
        input.write_all(b"\xff").unwrap();
        input.write_all("」\n".as_bytes()).unwrap();
        let diagnostic = recv.recv_timeout(Duration::from_secs(5));
        if !strict && diagnostic.is_ok() {
            input.write_all("と言った。".as_bytes()).unwrap();
        }
        drop(input);
        let output = child.wait_with_output().unwrap();
        let extra = reader.join().unwrap();
        assert!(
            diagnostic
                .expect("diagnostic before next line or EOF")
                .contains("byte 10")
        );
        assert!(extra.is_empty());
        if strict {
            assert_eq!(output.status.code(), Some(1));
            assert_eq!(output.stdout, "先。\n".as_bytes());
        } else {
            assert!(output.status.success());
            assert_eq!(output.stdout, "先。\n「�」\nと言った。\n".as_bytes());
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn io_errors_identify_the_failed_stream() {
    use std::fs::File;
    use std::process::{Command, Stdio};
    for args in [&[][..], &["--validate-first"], &["paragraphs"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"))
            .args(args)
            .stdin(File::open(".").unwrap())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stderr.starts_with(b"ja-segmenter: reading stdin: "));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"))
        .arg("--help")
        .stdout(File::options().write(true).open("/dev/full").unwrap())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.starts_with(b"ja-segmenter: writing stdout: "));
}

#[test]
fn quotation_lookahead_reports_the_earliest_error_in_the_batch() {
    let mut input = vec![b'x'; 512 * 1024 - 9];
    input[12] = 0xff;
    input.extend_from_slice("\n「".as_bytes());
    input.push(0xff);
    input.extend_from_slice("」\n".as_bytes());
    let out = run_bytes(&["--strict-utf8", "--join-attribution"], &input);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .ends_with("at byte 12\n")
    );
}
