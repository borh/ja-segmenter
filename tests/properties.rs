use hegel::{TestCase, generators as gs};
use ja_segmenter::{
    QuotePolicy, SentenceRules, read_sentence_chunks, sentence_chunks_with_attribution,
};
use std::{num::NonZeroUsize, ops::Range};

fn document(tc: &TestCase) -> String {
    let fragments = [
        "日本語",
        "甲。甲。",
        "。！？…",
        "笑",
        "１．２",
        "𠮟",
        "👩‍🔬",
        "「",
        "』",
        "（",
        "「外『内？』」",
        "「行く」\r\n　と答えた。",
        "って言う",
        "\r\n",
        "\n\n",
        "　",
        "♪",
    ];
    let mut text = String::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(40)) {
        if tc.draw(gs::booleans()) {
            text.push_str(tc.draw(gs::sampled_from(&fragments)));
        } else {
            text.push_str(&tc.draw(gs::text().max_size(12)));
        }
    }
    text
}

const MODES: [(QuotePolicy, bool); 4] = [
    (QuotePolicy::Split, false),
    (QuotePolicy::Split, true),
    (QuotePolicy::Keep, false),
    (QuotePolicy::Keep, true),
];

fn ranges(
    source: &str,
    chunk: &str,
    rules: &SentenceRules,
    (policy, join): (QuotePolicy, bool),
) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut emit = |s: &str| {
        let start = s.as_ptr() as usize - source.as_ptr() as usize;
        ranges.push(start..start + s.len());
    };
    if join {
        rules.split_with_attribution(chunk, policy, &mut emit);
    } else {
        rules.split_with_quotes(chunk, policy, &mut emit);
    }
    ranges
}

#[hegel::test]
fn sentence_ranges_cover_every_non_whitespace_byte(tc: TestCase) {
    let text = document(&tc);
    for mode in MODES {
        let mut end = 0;
        for span in ranges(&text, &text, &SentenceRules::default(), mode) {
            assert!(text[end..span.start].trim().is_empty());
            let segment = &text[span.clone()];
            assert!(!segment.is_empty());
            assert_eq!(segment, segment.trim());
            end = span.end;
        }
        assert!(text[end..].trim().is_empty());
    }
}

#[hegel::test]
fn built_in_and_scalar_scans_emit_identical_ranges(tc: TestCase) {
    let pad = tc.draw(gs::integers::<usize>().max_value(63));
    let dense = tc.draw(gs::integers::<usize>().max_value(48));
    let text = format!(
        "{}𠮟{}{}日本語。{}",
        "x".repeat(64 + pad),
        "！？".repeat(dense),
        document(&tc),
        "甲".repeat(32)
    );
    // Repeating a built-in ending selects the scalar scanner with identical rules.
    let scalar = SentenceRules {
        additional_endings: "。",
        ..Default::default()
    };
    for mode in MODES {
        assert_eq!(
            ranges(&text, &text, &SentenceRules::default(), mode),
            ranges(&text, &text, &scalar, mode)
        );
    }
}

#[hegel::test]
fn independent_chunks_emit_whole_document_ranges(tc: TestCase) {
    let text = document(&tc);
    let target = tc.draw(
        gs::integers::<usize>()
            .min_value(1)
            .max_value(text.len() + 1),
    );
    let target = NonZeroUsize::new(target).unwrap();
    let rules = SentenceRules {
        additional_endings: "♪",
        ..Default::default()
    };
    for mode in MODES {
        let chunks: Vec<_> = sentence_chunks_with_attribution(&text, target, mode.1).collect();
        assert_eq!(chunks.concat(), text);
        let chunked: Vec<_> = chunks
            .iter()
            .flat_map(|chunk| ranges(&text, chunk, &rules, mode))
            .collect();
        assert_eq!(chunked, ranges(&text, &text, &rules, mode));
        let mut offset = 0;
        let mut streamed = Vec::new();
        read_sentence_chunks(text.as_bytes(), target, mode.1, |part| {
            assert_eq!(part, &text[offset..offset + part.len()]);
            streamed.extend(
                ranges(part, part, &rules, mode)
                    .into_iter()
                    .map(|r| offset + r.start..offset + r.end),
            );
            offset += part.len();
            Ok(())
        })
        .unwrap();
        assert_eq!(offset, text.len());
        assert_eq!(streamed, chunked);
    }
}

#[test]
fn dense_terminators_preserve_the_first_cut_and_cross_block_lookahead() {
    let scalar = SentenceRules {
        additional_endings: "。",
        ..Default::default()
    };
    for pad in 0..64 {
        for run in [
            ".!?",
            "。！？．",
            "!?。",
            "？！笑",
            "「。」",
            "（）",
            "１２３（甲。乙）。次",
            "１２３［甲。乙］。次",
            "１２３【甲。乙】。次",
            "１２３〔甲。乙〕。次",
            "１２３〈甲。乙〉。次",
            "１２３《甲。乙》。次",
            "１２",
        ] {
            let text = format!(
                "{}{}次。\n{}{}終。{}",
                "x".repeat(pad),
                run.repeat(40),
                "甲".repeat(64 - pad),
                run.repeat(32),
                "x".repeat(pad)
            );
            for mode in MODES {
                assert_eq!(
                    ranges(&text, &text, &SentenceRules::default(), mode),
                    ranges(&text, &text, &scalar, mode),
                    "padding {pad}, run {run}"
                );
            }
        }
    }
}
