# ja-segmenter

A Rust library and CLI for Japanese text segmentation, with configurable sentence-boundary rules for quoted speech.

## Usage

**Run with Nix** from the repository root.

```sh
nix run . -- --help
echo '彼は「待て！戻れ」と言う。次へ。' | nix run . -- sentences keep
```

**Build and run with Cargo** from the repository root.

```sh
cargo build --release --locked
echo '彼は「待て！戻れ」と言う。次へ。' | ./target/release/ja-segmenter sentences keep
```

Both examples print two sentences. The `keep` mode preserves the quotation inside the first sentence.

```text
彼は「待て！戻れ」と言う。
次へ。
```

In this example, `「帰る」` is on one line and `と言った。` (“said”) begins the next. The `attribution` mode keeps them together as one sentence. Add `--spans` to see where each sentence starts and ends in the original text.

```sh
printf '「帰る」\nと言った。次へ。' | nix run . -- sentences attribution --spans
```

```text
0	28
28	37
```

Each pair of numbers is a UTF-8 byte range with an exclusive end. The first sentence includes the newline. The second sentence, `次へ。`, starts at byte 28.

The CLI also supports blank-line paragraphs and literal delimiters.

In Rust, the callback receives slices of the input.

```rust
use ja_segmenter::{QuotePolicy, SentenceRules};

let mut parts = Vec::new();
SentenceRules::default().split_with_quotes("「待て！戻れ」と言う。次へ。", QuotePolicy::Keep, |s| parts.push(s));
assert_eq!(parts, ["「待て！戻れ」と言う。", "次へ。"]);
```

## Datasets

| Dataset | Use in this project |
|---|---|
| [Quasi Japanese Reviews](https://github.com/megagonlabs/quasi_japanese_reviews/tree/2a69131592b85d30b33ebb99860b101e9f3c8d27) | Development reviews for the benchmark below. A separate training split supplied examples for experimental classifiers. Utterances appear in the original order. Yuta Hayashibe, CC BY 4.0. |
| [ja-senter-benchmark](https://github.com/hkiyomaru/ja-senter-benchmark/tree/f4cb5a54f7427c765fa156291eec36e3bdbcd017) | The six diagnostic sets in the benchmark below. The repository is MIT-licensed. The Wikipedia and CC-100 passages also have upstream provenance. |
| [Kyoto University Wikipedia Annotated Corpus](https://github.com/ku-nlp/WikipediaAnnotatedCorpus/tree/3e1d28b2120fed7e8f6c30b9ad6e18906fc3a1e7) | Training and development data for experimental classifiers. We reconstructed runs of consecutive intact sentences within each article. Kyoto University Language Media Processing Lab, CC BY-SA 4.0. |
| [Soranoha](https://soranoha.org/) | We use a Soranoha-based dataset to study sentence boundaries in Japanese literature. |

## Japanese sentence segmentation benchmark

We scored internal sentence boundaries on 77 development reviews from [Quasi Japanese Reviews](https://github.com/megagonlabs/quasi_japanese_reviews/tree/2a69131592b85d30b33ebb99860b101e9f3c8d27) and 66 diagnostic passages from [ja-senter-benchmark](https://github.com/hkiyomaru/ja-senter-benchmark/tree/f4cb5a54f7427c765fa156291eec36e3bdbcd017). Each review is stored as a sequence of utterances. We combine them without adding punctuation or spaces and score how well each segmenter recovers the original breaks. Micro-F1 covers only documents whose predicted spans align with the input. A dash marks incomplete coverage.

Throughput measures warm, single-document segmentation on one hardware thread on a Ryzen 9 7950X3D (3D V-Cache chiplet). [Benchmark script](scripts/benchmark_segmenters.py) · [Dependency versions](scripts/segmenter-benchmark-requirements.txt)

| Configuration | Version measured | Reviews F1 | Reviews aligned | Reviews MB/s | Diagnostics F1 | Diagnostics aligned | Diagnostics MB/s |
|---|---|---:|---:|---:|---:|---:|
| `rust-simple` | 0.1.0 | 0.9949 | 77/77 | 2,033.193 | 0.8618 | 66/66 | 1,216.036 |
| `rust-keep` | 0.1.0 | 0.9949 | 77/77 | 2,091.636 | 0.8653 | 66/66 | 957.023 |
| `rust-split` | 0.1.0 | 0.9949 | 77/77 | 1,919.205 | 0.8618 | 66/66 | 1,214.742 |
| `rust-attribution` | 0.1.0 | 0.9949 | 77/77 | 1,854.581 | 0.8653 | 66/66 | 890.558 |
| `intl-ja` | [Node 24.22.2](https://nodejs.org/api/intl.html), ICU 78.3 | 0.9934 | 77/77 | 160.622 | 0.8046 | 66/66 | 132.883 |
| `sentence-splitter` | [5.1.0](https://www.npmjs.com/package/sentence-splitter/v/5.1.0) | 0.9956 | 77/77 | 23.551 | 0.8571 | 66/66 | 12.818 |
| `bunkai` (rules only) | [1.5.7](https://pypi.org/project/bunkai/1.5.7/) | 0.9963 | 77/77 | 0.140 | 0.8669 | 66/66 | 0.144 |
| `ginza` | [5.3.1](https://pypi.org/project/ginza/5.3.1/) (ja_ginza 5.3.0) | 0.9876 | 77/77 | 0.014 | 0.8603 | 66/66 | 0.011 |
| `spacy-sentencizer` (blank Japanese pipeline) | [3.8.18](https://pypi.org/project/spacy/3.8.18/) | 0.9802 | 77/77 | 0.737 | 0.7984 | 66/66 | 0.636 |
| `pysbd` | [0.3.4](https://pypi.org/project/pysbd/0.3.4/) | 0.9956 | 77/77 | 1.554 | 0.8327 | 66/66 | 1.763 |
| `ja-sentence-segmenter` | [0.0.2](https://pypi.org/project/ja-sentence-segmenter/0.0.2/) | 0.9956 | 77/77 | 56.301 | 0.8168 | 66/66 | 40.906 |
| `sentencex` | [1.0.35](https://pypi.org/project/sentencex/1.0.35/) | 0.9875 | 77/77 | 78.539 | 0.8050 | 66/66 | 59.317 |
| `sentsplit` | [1.0.8](https://pypi.org/project/sentsplit/1.0.8/) | 0.9654 | 77/77 | 0.742 | 0.8067 | 66/66 | 0.635 |
| `rhoknp` (`RegexSenter`) | [1.8.2](https://pypi.org/project/rhoknp/1.8.2/) | 0.9956 | 77/77 | 8.712 | 0.8699 | 66/66 | 4.522 |
| `hasami` | [0.0.1](https://pypi.org/project/hasami/0.0.1/) | 0.9956 | 77/77 | 84.290 | 0.8608 | 65/66 | — |
| `sengiri` | [0.2.3](https://pypi.org/project/sengiri/0.2.3/) | 0.9484 | 76/77 | — | 0.7200 | 53/66 | — |
| [`sat-3l-sm`](https://huggingface.co/segment-any-text/sat-3l-sm/tree/137da054051ad9f1eac42025f758db4ac9f22535) | wtpsplit-lite [0.2.0](https://pypi.org/project/wtpsplit-lite/0.2.0/) | 0.9978 | 77/77 | 0.015 | 0.9249 | 66/66 | 0.012 |
| `kuzukiri` | [0.1.3](https://pypi.org/project/kuzukiri/0.1.3/) | 0.9926 | 77/77 | 97.775 | 0.8618 | 66/66 | 73.351 |

## CLI performance

Elapsed time includes process startup, segmentation and text output, with memory-backed stdin and stdout on the same hardware. Bulk throughput uses 256 corpus copies per invocation. [CLI benchmark script](scripts/benchmark_cli.py)

| Sentence mode | Reviews, one copy (ms) | Diagnostics, one copy (ms) | Reviews, 256 copies (MB/s) | Diagnostics, 256 copies (MB/s) |
|---|---:|---:|---:|---:|
| `simple` | 0.59 | 0.55 | 1,099 | 1,089 |
| `keep` | 0.59 | 0.55 | 1,089 | 1,009 |
| `split` | 0.59 | 0.55 | 1,088 | 1,088 |
| `attribution` | 0.59 | 0.55 | 1,034 | 969 |

On a synthetic long-line input ending each line with 32 exclamation marks, the AVX2 change after `f016882` improved median throughput 3.12× for the library and 1.81× for the CLI in `simple` mode (21 paired runs).

## Peak memory

Median peak resident memory for the release CLI in `keep` mode, across 11 paired Linux runs with file input and stdout redirected to `/dev/null`. The CLI holds the input in memory to validate UTF-8 before writing output.

| Input | Size (MiB) | Peak RSS before (`aeaf4e7`, MiB) | Peak RSS with compact boundaries (MiB) |
|---|---:|---:|---:|
| Repeated review documents | 61.1 | 63.4 | 63.5 |
| One line of repeated `甲。` | 64.0 | 152.4 | 78.0 |
| One line of repeated `「甲」。` | 64.0 | 194.5 | 157.0 |

To measure your own input with GNU time:

```sh
env time -f 'peak RSS: %M KiB' target/release/ja-segmenter sentences keep < input.txt > /dev/null
```
