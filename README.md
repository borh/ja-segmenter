# ja-segmenter

A Rust library and CLI for Japanese text segmentation, with configurable sentence-boundary rules for quoted speech.

The sentence scanner uses NEON intrinsics on AArch64 (including Apple silicon) and AVX2 or AVX-512BW/VBMI on supported x86-64 CPUs. Short lines and custom sentence endings use the portable scalar scanner.

## Usage

**Run with Nix** from the repository root.

```sh
nix run . -- --help
echo '彼は「待て！戻れ」と言う。次へ。' | nix run . -- sentences keep-quotes
```

**Build and run with Cargo** from the repository root.

```sh
cargo build --release --locked
echo '彼は「待て！戻れ」と言う。次へ。' | ./target/release/ja-segmenter sentences keep-quotes
```

With no mode argument, the CLI and Rust API use `split-quotes`. For example, `「待て。戻れ」` yields two segments, `「待て。` and `戻れ」`. Choose `keep-quotes` when the whole quotation belongs to the surrounding sentence.

Both examples above select `keep-quotes` and print two sentences.

```text
彼は「待て！戻れ」と言う。
次へ。
```

You can omit `sentences` when passing sentence options, for example `ja-segmenter --spans < input.txt`. Use `ja-segmenter help paragraphs` or `ja-segmenter help delimiters` for the other commands. Every argument after `delimiters` is a literal delimiter.

In this example, `「帰る」` is on one line and `と言った。` (“said”) begins the next. Add `--join-attribution` to either quotation policy to keep a short quotation with a likely reporting clause on the next line. Add `--spans` to see where each sentence starts and ends in the original text.

```sh
printf '「帰る」\nと言った。次へ。' | nix run . -- sentences --join-attribution --spans
```

```text
0	28
28	37
```

Each pair of numbers is a UTF-8 byte range with an exclusive end. The first sentence includes the newline. The second sentence, `次へ。`, starts at byte 28.

For shell pipelines, `--jsonl` writes one JSON string per segment, with embedded newlines escaped. It works with all three commands. Place it before `delimiters`, as in `ja-segmenter --jsonl delimiters '。'`. For sentences, choose either `--jsonl` for text or `--spans` for byte ranges. Both `--threads 4` and `--threads=4` preserve input order.

Exit status is 0 on success (including when a downstream reader closes the pipe), 1 for input or I/O errors, and 2 for invalid arguments. Diagnostics go to stderr.

The sentence command reads files and pipes in batches. A batch can grow to fit a physical line or a quotation with its reporting clauses. If the input contains invalid UTF-8, the command exits with an error. Earlier batches may already be on stdout. Use `--validate-first` to check the entire input before writing.

For live input, use `--line-buffered` to flush each completed line while stdin stays open. With `--join-attribution`, a short quotation at the end of a line can delay output until its reporting clause ends or stdin closes.

Choose the paragraph mode that matches the source layout. Plain text output separates paragraphs with a blank line.

| Command | Paragraph boundary |
|---|---|
| `paragraphs blank-line` (default) | An empty or whitespace-only line. Wrapped lines stay together. |
| `paragraphs line` | Each nonblank line forms one paragraph, even when it contains several sentences. |
| `paragraphs indented` | A line beginning with an ideographic space (`U+3000`) starts a paragraph. Blank lines also separate paragraphs. Unindented continuation lines stay with the preceding text. |

The Rust API exposes the same conventions through `ParagraphMode::split`. Each paragraph is a source slice with surrounding whitespace trimmed, including the opening indent. The CLI also supports splitting after literal delimiters.

In Rust, the callback receives slices of the input.

```rust
use ja_segmenter::{QuotePolicy, SentenceRules};

let mut parts = Vec::new();
SentenceRules::default().split_with_quotes("「待て！戻れ」と言う。次へ。", QuotePolicy::Keep, |s| parts.push(s));
assert_eq!(parts, ["「待て！戻れ」と言う。", "次へ。"]);
```

### Profile-guided CLI build

Train the release binary on UTF-8 text representative of the files you process. On a Ryzen 9 7950X3D, median bulk CLI time with profile-guided optimization (PGO) ranged from 16% shorter to 1% longer than the standard release build, depending on the corpus and quote policy. By default the build exercises both quote policies with and without attribution joining.

```sh
nix develop .#pgo -c python3 scripts/build_pgo.py training.txt
./target/pgo/ja-segmenter sentences keep-quotes < input.txt
```

To train for a specific command, append its arguments after the filename, for example `training.txt sentences --join-attribution --spans`. For a Rust application that embeds the library, profile and rebuild the application with its own workload. [Rust profile-guided optimization guide](https://doc.rust-lang.org/rustc/profile-guided-optimization.html)

## Status

**v0.1** (experimental)

## Datasets

| Dataset | Use in this project |
|---|---|
| [Quasi Japanese Reviews](https://github.com/megagonlabs/quasi_japanese_reviews/tree/2a69131592b85d30b33ebb99860b101e9f3c8d27) | Development reviews for the benchmark below. The training split provides examples for experimental classifiers. Utterances appear in the original order. Yuta Hayashibe, CC BY 4.0. |
| [ja-senter-benchmark](https://github.com/hkiyomaru/ja-senter-benchmark/tree/f4cb5a54f7427c765fa156291eec36e3bdbcd017) | Six diagnostic sets. One contains 15 passages from Japanese Wikipedia and another contains 15 from the CC-100 web corpus. The benchmark repository uses the MIT license. |
| [Kyoto University Wikipedia Annotated Corpus](https://github.com/ku-nlp/WikipediaAnnotatedCorpus/tree/3e1d28b2120fed7e8f6c30b9ad6e18906fc3a1e7) | Training and development data for experimental classifiers. Examples consist of consecutive intact sentences from the same article. Kyoto University Language Media Processing Lab, CC BY-SA 4.0. |
| [Soranoha](https://soranoha.org/) | Source texts for a Soranoha-based dataset on sentence boundaries in Japanese literature. |

## Japanese sentence segmentation benchmark

The benchmark scores internal sentence boundaries in 77 development reviews from [Quasi Japanese Reviews](https://github.com/megagonlabs/quasi_japanese_reviews/tree/2a69131592b85d30b33ebb99860b101e9f3c8d27) and 66 diagnostic passages from [ja-senter-benchmark](https://github.com/hkiyomaru/ja-senter-benchmark/tree/f4cb5a54f7427c765fa156291eec36e3bdbcd017). Each review input joins the original utterances without adding punctuation or spaces. The score measures how well each segmenter recovers the breaks between utterances. Micro-F1 covers only documents whose predicted spans align with the input. A dash in the throughput column indicates that at least one document failed to align.

In the Rust rows, `+join` enables `--join-attribution`. Throughput measures warm, single-document segmentation on one hardware thread on a Ryzen 9 7950X3D (CCD0/3D V-Cache chiplet). [Benchmark script](scripts/benchmark_segmenters.py) · [Dependency versions](scripts/segmenter-benchmark-requirements.txt)

Pass `--memory` to either benchmark script on Linux with GNU time installed. Peak RSS is the median of three fresh processes per configuration, measured separately from throughput. The library figures include the benchmark worker, language runtime, and any loaded model.

| Configuration | Version measured | Reviews F1 (aligned) | MB/s | Peak RSS (MiB) | Diagnostics F1 (aligned) | MB/s | Peak RSS (MiB) |
|---|---|---:|---:|---:|---:|---:|---:|
| `rust-split-quotes` | 0.1.0 | 0.9949 (77/77) | 2,298.033 | 2.4 | 0.8618 (66/66) | 1,017.610 | 2.1 |
| `rust-keep-quotes` | 0.1.0 | 0.9949 (77/77) | 2,380.477 | 2.2 | 0.8653 (66/66) | 1,035.617 | 2.0 |
| `rust-split-quotes+join` | 0.1.0 | 0.9949 (77/77) | 2,136.424 | 2.2 | 0.8618 (66/66) | 1,158.042 | 2.1 |
| `rust-keep-quotes+join` | 0.1.0 | 0.9949 (77/77) | 2,085.840 | 2.4 | 0.8653 (66/66) | 886.787 | 2.1 |
| `intl-ja` | [Node 24.22.2](https://nodejs.org/api/intl.html), ICU 78.3 | 0.9934 (77/77) | 167.421 | 60.8 | 0.8046 (66/66) | 135.462 | 59.8 |
| `sentence-splitter` | [5.1.0](https://www.npmjs.com/package/sentence-splitter/v/5.1.0) | 0.9956 (77/77) | 47.522 | 69.3 | 0.8571 (66/66) | 12.331 | 69.1 |
| `bunkai` (rules only) | [1.5.7](https://pypi.org/project/bunkai/1.5.7/) | 0.9963 (77/77) | 0.153 | 165.9 | 0.8669 (66/66) | 0.149 | 164.3 |
| `ginza` | [5.3.1](https://pypi.org/project/ginza/5.3.1/) (ja_ginza 5.3.0) | 0.9876 (77/77) | 0.014 | 502.4 | 0.8603 (66/66) | 0.012 | 494.6 |
| `spacy-sentencizer` (blank Japanese pipeline) | [3.8.18](https://pypi.org/project/spacy/3.8.18/) | 0.9802 (77/77) | 0.764 | 249.0 | 0.7984 (66/66) | 0.652 | 239.0 |
| `pysbd` | [0.3.4](https://pypi.org/project/pysbd/0.3.4/) | 0.9956 (77/77) | 1.501 | 26.4 | 0.8327 (66/66) | 1.830 | 26.2 |
| `ja-sentence-segmenter` | [0.0.2](https://pypi.org/project/ja-sentence-segmenter/0.0.2/) | 0.9956 (77/77) | 56.948 | 25.2 | 0.8168 (66/66) | 42.143 | 24.9 |
| `sentencex` | [1.0.35](https://pypi.org/project/sentencex/1.0.35/) | 0.9875 (77/77) | 79.334 | 28.0 | 0.8050 (66/66) | 63.623 | 28.3 |
| `sentsplit` | [1.0.8](https://pypi.org/project/sentsplit/1.0.8/) | 0.9654 (77/77) | 0.681 | 42.1 | 0.8067 (66/66) | 0.685 | 41.9 |
| `rhoknp` (`RegexSenter`) | [1.8.2](https://pypi.org/project/rhoknp/1.8.2/) | 0.9956 (77/77) | 8.762 | 27.4 | 0.8699 (66/66) | 4.819 | 27.0 |
| `hasami` | [0.0.1](https://pypi.org/project/hasami/0.0.1/) | 0.9956 (77/77) | 82.857 | 25.1 | 0.8608 (65/66) | — | 24.9 |
| `sengiri` | [0.2.3](https://pypi.org/project/sengiri/0.2.3/) | 0.9484 (76/77) | — | 51.5 | 0.7200 (53/66) | — | 46.9 |
| [`sat-3l-sm`](https://huggingface.co/segment-any-text/sat-3l-sm/tree/137da054051ad9f1eac42025f758db4ac9f22535) | wtpsplit-lite [0.2.0](https://pypi.org/project/wtpsplit-lite/0.2.0/) | 0.9978 (77/77) | 0.015 | 1,136.3 | 0.9249 (66/66) | 0.012 | 1,135.9 |
| `kuzukiri` | [0.1.3](https://pypi.org/project/kuzukiri/0.1.3/) | 0.9926 (77/77) | 97.702 | 24.2 | 0.8618 (66/66) | 88.162 | 23.8 |

## CLI performance

Elapsed time includes process startup, segmentation and text output, with memory-backed stdin and stdout on the same hardware. Bulk throughput uses 256 corpus copies per invocation. [CLI benchmark script](scripts/benchmark_cli.py)

| Sentence mode (one copy) | Reviews (ms) | Peak RSS (MiB) | Diagnostics (ms) | Peak RSS (MiB) |
|---|---:|---:|---:|---:|
| `split-quotes` | 0.65 | 2.6 | 0.60 | 2.3 |
| `split-quotes+join` | 0.65 | 2.6 | 0.60 | 2.4 |
| `keep-quotes` | 0.65 | 2.6 | 0.59 | 2.4 |
| `keep-quotes+join` | 0.66 | 2.7 | 0.63 | 2.4 |

| Sentence mode (256 copies) | Reviews (MB/s) | Peak RSS (MiB) | Diagnostics (MB/s) | Peak RSS (MiB) |
|---|---:|---:|---:|---:|
| `split-quotes` | 1,118 | 18.9 | 876 | 7.9 |
| `split-quotes+join` | 967 | 18.8 | 800 | 7.9 |
| `keep-quotes` | 1,091 | 18.9 | 808 | 7.8 |
| `keep-quotes+join` | 904 | 18.8 | 746 | 7.9 |

## Peak memory

The published CLI measurements used whole-input validation, available with `sentences --validate-first`. The paragraph and delimiter commands validate the whole input.

### File and pipe input

The single-threaded benchmark uses `split-quotes` on repeated one-sentence lines. First-output latency includes process startup. Throughput includes reading all output. Each value is the median of seven runs on a Ryzen 9 7950X3D. [I/O benchmark](scripts/benchmark_cli_input.py)

| Input (MiB) | Source | First output (ms) | MB/s | Peak RSS (MiB) |
|---:|---|---:|---:|---:|
| 1 | file | 1.18 | 364 | 3.1 |
| 1 | pipe | 1.46 | 298 | 3.1 |
| 64 | file | 12.44 | 830 | 66.3 |
| 64 | pipe | 16.87 | 793 | 66.1 |

To measure your own input with GNU time:

```sh
env time -f 'peak RSS: %M KiB' target/release/ja-segmenter sentences keep-quotes < input.txt > /dev/null
```
