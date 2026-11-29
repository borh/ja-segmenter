# ja-segmenter

A Rust library and CLI for Japanese text segmentation, with configurable sentence-boundary rules for quoted speech.

## Usage

From a checkout, run the CLI with Nix or build it with Cargo.

```sh
nix run . -- --help
printf '彼は「待て！戻れ」と言う。次へ。' | nix run . -- sentences keep
cargo build --release --locked
```

The example prints two sentences. The `keep` mode preserves the quotation inside the first sentence.

```text
彼は「待て！戻れ」と言う。
次へ。
```

Use `sentences attribution --spans` for source offsets when a quotation and its reporting clause span two lines. Each output row gives a start byte and an exclusive end byte in the original UTF-8 input. The CLI also supports blank-line paragraphs and literal delimiters.

In Rust, the callback receives slices of the input.

```rust
use ja_segmenter::{QuotePolicy, SentenceRules};

let mut parts = Vec::new();
SentenceRules::default().split_with_quotes("「待て！戻れ」と言う。次へ。", QuotePolicy::Keep, |s| parts.push(s));
assert_eq!(parts, ["「待て！戻れ」と言う。", "次へ。"]);
```

## Japanese sentence segmentation benchmark

The table compares four configurations of this library (`rust-*`) and 14 external configurations on two development sets. On these inputs, `rust-simple` had the highest measured throughput and `sat-3l-sm` had the highest boundary F1 among systems that aligned every document.

- **Reviews** comprises 77 Quasi Japanese Reviews development documents. Each input joins the original utterances without inserting punctuation or line breaks. The joins supply the reference boundaries.
- **Diagnostics** comprises 66 ja-senter-benchmark passages covering Wikipedia, web prose, emoji, kaomoji, named entities and line breaks. Each passage uses the suite’s reference boundaries.

F1 measures agreement on internal sentence boundaries, pooled across documents after ignoring whitespace. **Aligned** counts documents whose predicted spans preserve the source text in order. F1 uses only aligned documents. For systems with different coverage, compare F1 on their shared document IDs. A dash indicates that incomplete coverage precluded a whole-corpus throughput measurement.

| Configuration | Reviews F1 | Reviews aligned | Reviews MB/s | Diagnostics F1 | Diagnostics aligned | Diagnostics MB/s |
|---|---:|---:|---:|---:|---:|---:|
| `rust-simple` | 0.9949 | 77/77 | 1,957.411 | 0.8618 | 66/66 | 1,120.520 |
| `rust-keep` | 0.9949 | 77/77 | 1,258.541 | 0.8653 | 66/66 | 735.341 |
| `rust-split` | 0.9949 | 77/77 | 1,882.932 | 0.8618 | 66/66 | 1,104.792 |
| `rust-attribution` | 0.9949 | 77/77 | 1,124.620 | 0.8653 | 66/66 | 691.876 |
| `intl-ja` | 0.9934 | 77/77 | 160.622 | 0.8046 | 66/66 | 132.883 |
| `sentence-splitter` | 0.9956 | 77/77 | 23.551 | 0.8571 | 66/66 | 12.818 |
| `bunkai` | 0.9963 | 77/77 | 0.140 | 0.8669 | 66/66 | 0.144 |
| `ginza` | 0.9876 | 77/77 | 0.014 | 0.8603 | 66/66 | 0.011 |
| `spacy-sentencizer` | 0.9802 | 77/77 | 0.737 | 0.7984 | 66/66 | 0.636 |
| `pysbd` | 0.9956 | 77/77 | 1.554 | 0.8327 | 66/66 | 1.763 |
| `ja-sentence-segmenter` | 0.9956 | 77/77 | 56.301 | 0.8168 | 66/66 | 40.906 |
| `sentencex` | 0.9875 | 77/77 | 78.539 | 0.8050 | 66/66 | 59.317 |
| `sentsplit` | 0.9654 | 77/77 | 0.742 | 0.8067 | 66/66 | 0.635 |
| `rhoknp` | 0.9956 | 77/77 | 8.712 | 0.8699 | 66/66 | 4.522 |
| `hasami` | 0.9956 | 77/77 | 84.290 | 0.8608 | 65/66 | — |
| `sengiri` | 0.9484 | 76/77 | — | 0.7200 | 53/66 | — |
| `sat-3l-sm` | 0.9978 | 77/77 | 0.015 | 0.9249 | 66/66 | 0.012 |
| `kuzukiri` | 0.9926 | 77/77 | 97.775 | 0.8618 | 66/66 | 73.351 |

Throughput is measured in millions of input UTF-8 bytes per second on a Ryzen 9 7950X3D pinned to one logical CPU. Each system processed one document at a time. The denominator is the median total processing time across five passes after warm-up. Timing includes the adapter work to produce spans and excludes model loading, CLI I/O, interprocess transfer and scoring. The Rust rows measure direct library calls.

Development inputs come from [Quasi Japanese Reviews](https://github.com/megagonlabs/quasi_japanese_reviews/tree/2a69131592b85d30b33ebb99860b101e9f3c8d27) and [ja-senter-benchmark](https://github.com/hkiyomaru/ja-senter-benchmark/tree/f4cb5a54f7427c765fa156291eec36e3bdbcd017).
