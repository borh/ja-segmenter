use ja_segmenter::{Delimiters, paragraphs, sentences};

#[test]
fn sentence_context() {
    for (input, expected) in [
        ("。。。", vec!["。", "。。"]),
        ("「一。二」例。次", vec!["「一。二」例。", "次"]),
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
fn overlapping_literals() {
    let mut parts = Vec::new();
    Delimiters::new(&["。", "。終"])
        .unwrap()
        .split("甲。終乙。", |s| parts.push(s));
    assert_eq!(parts, ["甲。終", "乙。"]);
    assert!(Delimiters::new(&[""]).is_err());
}

#[test]
fn sentence_rule_data() {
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
            Simple,
            "彼は「待て！戻れ。今だ」と言う。次",
            vec!["彼は「待て！", "戻れ。今だ」と言う。", "次"],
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
    ja_segmenter::SentenceRules::default().split_with_attribution(input, |s| sentences.push(s));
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
fn attribution_cli_reports_utf8_offsets() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"))
        .args(["sentences", "attribution", "--spans"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let text = "　「北へ」\r\n　と言った。\n次。";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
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
            for policy in [QuotePolicy::Simple, QuotePolicy::Keep, QuotePolicy::Split] {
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
    for mode in ["simple", "keep", "split", "attribution"] {
        let scan = |chunks: Vec<&str>| {
            let mut spans = Vec::new();
            for chunk in chunks {
                let emit =
                    |s: &str| spans.push((s.as_ptr() as usize - text.as_ptr() as usize, s.len()));
                match mode {
                    "attribution" => rules.split_with_attribution(chunk, emit),
                    "keep" => rules.split_with_quotes(chunk, QuotePolicy::Keep, emit),
                    "split" => rules.split_with_quotes(chunk, QuotePolicy::Split, emit),
                    _ => rules.split(chunk, emit),
                }
            }
            spans
        };
        let expected = scan(vec![text]);
        for size in 1..=text.len() + 1 {
            let chunks: Vec<_> = sentence_chunks(text, NonZeroUsize::new(size).unwrap()).collect();
            assert_eq!(chunks.concat(), text);
            assert_eq!(scan(chunks), expected, "mode {mode}, target {size}");
        }
    }
}

#[test]
fn cli_rejects_invalid_utf8_before_emitting_any_segments() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut input = "甲。乙。\n".repeat(40000).into_bytes();
    input.push(0xff);
    let mut child = Command::new(env!("CARGO_BIN_EXE_ja-segmenter"))
        .args(["sentences", "simple", "--threads", "4"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&input).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(!result.status.success());
    assert!(result.stdout.is_empty());
    assert!(String::from_utf8_lossy(&result.stderr).contains("valid UTF-8"));
}
