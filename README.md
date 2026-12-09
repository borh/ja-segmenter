# ja-segmenter

An experimental Rust library and CLI for splitting Japanese text into sentences, paragraphs, or segments ending at literal delimiters.

## Usage

Run with Nix from the repository root.

```sh
nix run . -- --help
echo '彼は「待て！戻れ」と言う。次へ。' | nix run . -- sentences keep-quotes
```

Alternatively, build and run with Cargo.

```sh
cargo build --release --locked
echo '彼は「待て！戻れ」と言う。次へ。' | ./target/release/ja-segmenter sentences keep-quotes
```

With `keep-quotes`, punctuation inside a matched quotation on the same line stays with the surrounding sentence. Both commands print the following sentences.

```text
彼は「待て！戻れ」と言う。
次へ。
```

The default policy, `split-quotes`, splits `「待て。戻れ」` into `「待て。` and `戻れ」`. You can omit the `sentences` command name, as in `ja-segmenter --spans < input.txt`. Use `ja-segmenter help COMMAND` for command-specific options.

With either quotation policy, `--join-attribution` keeps a short quotation with a likely reporting clause on the next line. Here `--spans` shows that the first sentence includes the newline before `と言った。` (“said”).

```sh
printf '「帰る」\nと言った。次へ。' | nix run . -- sentences --join-attribution --spans
```

```text
0	28
28	37
```

Each row gives the start and exclusive end in bytes of the original input, including when malformed UTF-8 has been replaced in the text output.

All three commands accept `--jsonl` to write one JSON string per segment, with embedded newlines escaped. Use `ja-segmenter --jsonl delimiters '。'` because every argument after `delimiters` is literal. For sentence output, `--jsonl` and `--spans` are mutually exclusive.

Exit status is 0 on success (including when a downstream reader closes the pipe), 1 for input or I/O errors, and 2 for invalid arguments. Diagnostics go to stderr.

The sentence command reads stdin in batches and preserves input order with multiple workers (`--threads 4` or `--threads=4`). A batch can grow to fit a physical line or a quotation with its reporting clauses.

All three commands accept damaged UTF-8 on stdin. Each malformed sequence is replaced with `�` using Unicode maximal-subpart substitution. The first repair produces one warning on stderr with its zero-based source byte offset. Successful recovery exits with status 0.

For pipelines that previously relied on malformed input causing an error, pass `--strict-utf8`. This exits with status 1 and reports the first affected byte. Earlier sentence batches may already be on stdout. Use `sentences --validate-first` to validate the entire input before writing anything. Place global flags before `delimiters`, as in `ja-segmenter --strict-utf8 --jsonl delimiters '。'`.

For live input, use `--line-buffered` to flush each completed line while stdin stays open. Choose either `--line-buffered` or `--validate-first`. With `--join-attribution`, a short quotation at the end of a line can delay output until its reporting clause ends or stdin closes.

In plain text output, a blank line separates paragraphs.

| Command | Paragraph boundary |
|---|---|
| `paragraphs blank-line` (default) | An empty or whitespace-only line. Wrapped lines stay together. |
| `paragraphs line` | Each nonblank line forms one paragraph, even when it contains several sentences. |
| `paragraphs indented` | A line beginning with an ideographic space (`U+3000`) starts a paragraph. Blank lines also separate paragraphs. Unindented continuation lines stay with the preceding text. |

In Rust, callbacks receive slices of the original text. `ParagraphMode::split` uses the modes above and trims surrounding whitespace, including the opening indent.

```rust
use ja_segmenter::{QuotePolicy, SentenceRules};

let mut parts = Vec::new();
SentenceRules::default().split_with_quotes("「待て！戻れ」と言う。次へ。", QuotePolicy::Keep, |s| parts.push(s));
assert_eq!(parts, ["「待て！戻れ」と言う。", "次へ。"]);
```

### Profile-guided CLI build

Use UTF-8 text typical of your workload as `training.txt`.

```sh
nix develop .#pgo -c python3 scripts/build_pgo.py training.txt
./target/pgo/ja-segmenter sentences keep-quotes < input.txt
```

To train for a specific command, append its arguments after the filename, for example `training.txt sentences --join-attribution --spans`. For a Rust application that embeds the library, profile and rebuild the application with its own workload. [Rust profile-guided optimization guide](https://doc.rust-lang.org/rustc/profile-guided-optimization.html)

Compared with a standard release build, median CLI runtime with PGO ranged from 16% shorter to 1% longer on a Ryzen 9 7950X3D (Zen 4) across corpora and quote policies, and 6–20% shorter on an M4 Pro across five single-threaded streaming workloads.

## Datasets

| Dataset | Use in this project |
|---|---|
| [Quasi Japanese Reviews](https://github.com/megagonlabs/quasi_japanese_reviews/tree/2a69131592b85d30b33ebb99860b101e9f3c8d27) | Development reviews for the benchmark below. The training split provides examples for experimental classifiers. Utterances appear in the original order. Yuta Hayashibe, CC BY 4.0. |
| [ja-senter-benchmark](https://github.com/hkiyomaru/ja-senter-benchmark/tree/f4cb5a54f7427c765fa156291eec36e3bdbcd017) | Six diagnostic sets. One contains 15 passages from Japanese Wikipedia and another contains 15 from the CC-100 web corpus. The benchmark repository uses the MIT license. |
| [Kyoto University Wikipedia Annotated Corpus](https://github.com/ku-nlp/WikipediaAnnotatedCorpus/tree/3e1d28b2120fed7e8f6c30b9ad6e18906fc3a1e7) | Training and development data for experimental classifiers. Examples consist of consecutive intact sentences from the same article. Kyoto University Language Media Processing Lab, CC BY-SA 4.0. |
| [Soranoha](https://soranoha.org/) | Source texts for a Soranoha-based dataset on sentence boundaries in Japanese literature. |

## Japanese sentence segmentation benchmark

<!-- release-benchmarks: 649f158abe5154f440df694db5c4d47f2393ae8d7cd6e3f468f484ffa9245091 -->

Reviews covers 77 development documents from [Quasi Japanese Reviews](https://github.com/megagonlabs/quasi_japanese_reviews/tree/2a69131592b85d30b33ebb99860b101e9f3c8d27). Each review joins the original utterances without adding spaces or punctuation. Diagnostics covers 66 passages from [ja-senter-benchmark](https://github.com/hkiyomaru/ja-senter-benchmark/tree/f4cb5a54f7427c765fa156291eec36e3bdbcd017).

Micro-F1 measures internal sentence boundaries on aligned documents. Parentheses give the aligned count over the total. A dash marks throughput when any document failed to align. Throughput measures warm, single-document segmentation on one hardware thread. Peak RSS includes the worker, runtime and loaded model. In the Rust rows, `+join` enables `--join-attribution`. [Methods and reproduction](docs/benchmarks.md)

Benchmark host: AMD Ryzen 9 7950X3D 16-Core Processor, L3 cache 98304K.

| Configuration | Version measured | Reviews F1 (aligned) | MB/s | Peak RSS (MiB) | Diagnostics F1 (aligned) | MB/s | Peak RSS (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|
| `rust-split-quotes` | 0.2.0 | 0.9949 (77/77) | 2,399.787 | 2.4 | 0.8618 (66/66) | 1,458.466 | 2.1 |
| `rust-split-quotes+join` | 0.2.0 | 0.9949 (77/77) | 2,225.558 | 2.3 | 0.8618 (66/66) | 1,337.141 | 2.2 |
| `rust-keep-quotes` | 0.2.0 | 0.9949 (77/77) | 2,476.096 | 2.4 | 0.8653 (66/66) | 1,101.593 | 2.0 |
| `rust-keep-quotes+join` | 0.2.0 | 0.9949 (77/77) | 2,247.711 | 2.2 | 0.8653 (66/66) | 1,032.805 | 2.0 |
| `intl-ja` | [Node 24.22.3](https://nodejs.org/api/intl.html), ICU 78.3 | 0.9934 (77/77) | 157.518 | 59.8 | 0.8046 (66/66) | 137.860 | 57.0 |
| `sentence-splitter` | [5.1.0](https://www.npmjs.com/package/sentence-splitter/v/5.1.0) | 0.9956 (77/77) | 46.659 | 68.8 | 0.8571 (66/66) | 14.466 | 66.4 |
| `bunkai` (rules only) | [1.5.7](https://pypi.org/project/bunkai/1.5.7/) | 0.9963 (77/77) | 0.151 | 165.9 | 0.8669 (66/66) | 0.146 | 164.2 |
| `ginza` | [5.3.1](https://pypi.org/project/ginza/5.3.1/) (ja_ginza 5.3.0) | 0.9876 (77/77) | 0.014 | 501.7 | 0.8603 (66/66) | 0.012 | 492.8 |
| `spacy-sentencizer` (blank Japanese pipeline) | [3.8.18](https://pypi.org/project/spacy/3.8.18/) | 0.9802 (77/77) | 0.748 | 249.1 | 0.7984 (66/66) | 0.656 | 238.8 |
| `pysbd` | [0.3.4](https://pypi.org/project/pysbd/0.3.4/) | 0.9956 (77/77) | 1.556 | 26.4 | 0.8327 (66/66) | 1.816 | 26.1 |
| `ja-sentence-segmenter` | [0.0.2](https://pypi.org/project/ja-sentence-segmenter/0.0.2/) | 0.9956 (77/77) | 56.661 | 25.1 | 0.8168 (66/66) | 41.911 | 24.9 |
| `sentencex` | [1.0.35](https://pypi.org/project/sentencex/1.0.35/) | 0.9875 (77/77) | 80.408 | 27.9 | 0.8050 (66/66) | 63.386 | 28.0 |
| `sentsplit` | [1.0.8](https://pypi.org/project/sentsplit/1.0.8/) | 0.9654 (77/77) | 0.813 | 42.1 | 0.8067 (66/66) | 0.660 | 41.9 |
| `rhoknp` (`RegexSenter`) | [1.8.2](https://pypi.org/project/rhoknp/1.8.2/) | 0.9956 (77/77) | 8.601 | 27.1 | 0.8699 (66/66) | 4.528 | 26.9 |
| `hasami` | [0.0.1](https://pypi.org/project/hasami/0.0.1/) | 0.9956 (77/77) | 83.758 | 25.0 | 0.8608 (65/66) | — | 24.9 |
| `sengiri` | [0.2.3](https://pypi.org/project/sengiri/0.2.3/) | 0.9484 (76/77) | — | 51.5 | 0.7200 (53/66) | — | 47.1 |
| [`sat-3l-sm`](https://huggingface.co/segment-any-text/sat-3l-sm/tree/137da054051ad9f1eac42025f758db4ac9f22535) | wtpsplit-lite [0.2.0](https://pypi.org/project/wtpsplit-lite/0.2.0/) | 0.9978 (77/77) | 0.015 | 1,135.9 | 0.9249 (66/66) | 0.012 | 1,136.4 |
| `kuzukiri` | [0.1.3](https://pypi.org/project/kuzukiri/0.1.3/) | 0.9926 (77/77) | 98.272 | 24.2 | 0.8618 (66/66) | 85.719 | 24.0 |

### CLI performance

Timings include process startup, whole-input UTF-8 validation, segmentation and output. Both tables use memory-backed stdin and stdout.

| Sentence mode (one copy) | Reviews (ms) | Peak RSS (MiB) | Diagnostics (ms) | Peak RSS (MiB) |
|---|---:|---:|---:|---:|
| `split-quotes` | 0.61 | 2.5 | 0.54 | 2.4 |
| `split-quotes+join` | 0.61 | 2.7 | 0.54 | 2.4 |
| `keep-quotes` | 0.61 | 2.7 | 0.54 | 2.4 |
| `keep-quotes+join` | 0.61 | 2.6 | 0.55 | 2.4 |

| Sentence mode (256 copies) | Reviews (MB/s) | Peak RSS (MiB) | Diagnostics (MB/s) | Peak RSS (MiB) |
|---|---:|---:|---:|---:|
| `split-quotes` | 901 | 18.9 | 1,194 | 7.8 |
| `split-quotes+join` | 876 | 18.9 | 1,139 | 7.9 |
| `keep-quotes` | 906 | 18.9 | 1,118 | 8.0 |
| `keep-quotes+join` | 857 | 18.9 | 1,069 | 7.9 |

### File and pipe input

One worker processes repeated one-sentence lines with `split-quotes --validate-first`. First-output latency includes startup. Throughput includes reading all output.

| Input (MiB) | Source | First output (ms) | MB/s | Peak RSS (MiB) |
|---:|---|---:|---:|---:|
| 1 | file | 0.91 | 544 | 3.1 |
| 1 | pipe | 1.09 | 476 | 3.4 |
| 64 | file | 10.83 | 979 | 66.3 |
| 64 | pipe | 16.96 | 882 | 66.5 |
