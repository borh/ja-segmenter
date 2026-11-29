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

We compared four configurations of this library (`rust-*`) and 14 external configurations on two development sets. On these inputs, `rust-simple` had the highest measured throughput and `sat-3l-sm` had the highest boundary F1 among systems that aligned every document.

- **Reviews** includes 77 development documents from [Quasi Japanese Reviews](https://github.com/megagonlabs/quasi_japanese_reviews/tree/2a69131592b85d30b33ebb99860b101e9f3c8d27). We joined the original utterances without adding punctuation or line breaks and scored against the boundaries at those joins.
- **Diagnostics** includes 66 passages from [ja-senter-benchmark](https://github.com/hkiyomaru/ja-senter-benchmark/tree/f4cb5a54f7427c765fa156291eec36e3bdbcd017) covering Wikipedia, web prose, emoji, kaomoji, named entities and line breaks. We scored each passage against the published reference boundaries.

F1 measures agreement on internal sentence boundaries, pooled across documents after ignoring whitespace. **Aligned** is the number of documents whose predicted spans preserve the source text in order. We calculated F1 over those documents. For systems with different coverage, compare F1 on their shared document IDs. A dash indicates that incomplete coverage precluded a whole-corpus throughput measurement.

| Configuration | Version measured | Reviews F1 | Reviews aligned | Reviews MB/s | Diagnostics F1 | Diagnostics aligned | Diagnostics MB/s |
|---|---|---:|---:|---:|---:|---:|
| `rust-simple` | 0.1.0 | 0.9949 | 77/77 | 1,957.411 | 0.8618 | 66/66 | 1,120.520 |
| `rust-keep` | 0.1.0 | 0.9949 | 77/77 | 1,258.541 | 0.8653 | 66/66 | 735.341 |
| `rust-split` | 0.1.0 | 0.9949 | 77/77 | 1,882.932 | 0.8618 | 66/66 | 1,104.792 |
| `rust-attribution` | 0.1.0 | 0.9949 | 77/77 | 1,124.620 | 0.8653 | 66/66 | 691.876 |
| `intl-ja` | [Node 24.22.2](https://nodejs.org/api/intl.html), ICU 78.3 | 0.9934 | 77/77 | 160.622 | 0.8046 | 66/66 | 132.883 |
| `sentence-splitter` | [5.1.0](https://www.npmjs.com/package/sentence-splitter/v/5.1.0) | 0.9956 | 77/77 | 23.551 | 0.8571 | 66/66 | 12.818 |
| `bunkai` | [1.5.7](https://pypi.org/project/bunkai/1.5.7/) | 0.9963 | 77/77 | 0.140 | 0.8669 | 66/66 | 0.144 |
| `ginza` | [5.3.1](https://pypi.org/project/ginza/5.3.1/) (ja_ginza 5.3.0) | 0.9876 | 77/77 | 0.014 | 0.8603 | 66/66 | 0.011 |
| `spacy-sentencizer` | [3.8.18](https://pypi.org/project/spacy/3.8.18/) | 0.9802 | 77/77 | 0.737 | 0.7984 | 66/66 | 0.636 |
| `pysbd` | [0.3.4](https://pypi.org/project/pysbd/0.3.4/) | 0.9956 | 77/77 | 1.554 | 0.8327 | 66/66 | 1.763 |
| `ja-sentence-segmenter` | [0.0.2](https://pypi.org/project/ja-sentence-segmenter/0.0.2/) | 0.9956 | 77/77 | 56.301 | 0.8168 | 66/66 | 40.906 |
| `sentencex` | [1.0.35](https://pypi.org/project/sentencex/1.0.35/) | 0.9875 | 77/77 | 78.539 | 0.8050 | 66/66 | 59.317 |
| `sentsplit` | [1.0.8](https://pypi.org/project/sentsplit/1.0.8/) | 0.9654 | 77/77 | 0.742 | 0.8067 | 66/66 | 0.635 |
| `rhoknp` (`RegexSenter`) | [1.8.2](https://pypi.org/project/rhoknp/1.8.2/) | 0.9956 | 77/77 | 8.712 | 0.8699 | 66/66 | 4.522 |
| `hasami` | [0.0.1](https://pypi.org/project/hasami/0.0.1/) | 0.9956 | 77/77 | 84.290 | 0.8608 | 65/66 | — |
| `sengiri` | [0.2.3](https://pypi.org/project/sengiri/0.2.3/) | 0.9484 | 76/77 | — | 0.7200 | 53/66 | — |
| `sat-3l-sm` | wtpsplit-lite [0.2.0](https://pypi.org/project/wtpsplit-lite/0.2.0/) | 0.9978 | 77/77 | 0.015 | 0.9249 | 66/66 | 0.012 |
| `kuzukiri` | [0.1.3](https://pypi.org/project/kuzukiri/0.1.3/) | 0.9926 | 77/77 | 97.775 | 0.8618 | 66/66 | 73.351 |

Each run used one hardware thread on the Ryzen 9 7950X3D’s 3D V-Cache chiplet. Throughput is measured in millions of input UTF-8 bytes per second. Each system processed one document at a time. The denominator is the median total processing time across five passes after warm-up. Timing includes the adapter work to produce spans and excludes model loading, CLI I/O, interprocess transfer and scoring. For Rust, we timed direct library calls.

Both Node configurations used Node 24.22.2 with ICU 78.3. We ran Bunkai in rules-only mode with Janome 0.5.2. GiNZA ran the full `ja_ginza` 5.3.0 model. The spaCy baseline used a blank Japanese pipeline (`spacy.blank("ja")`) with the rule-based `sentencizer` component. Both spaCy configurations used spaCy 3.8.18, SudachiPy 0.6.11 and SudachiDict-core 20260723. SentSplit used python-crfsuite 0.9.12. Sengiri used mecab-python3 1.0.12, IPADIC 1.0.0 and emoji 2.16.0.

SaT ran on CPU with ONNX Runtime 1.32.0, tokenizers 0.23.3 and a split threshold of 0.25. [Model revision](https://huggingface.co/segment-any-text/sat-3l-sm/tree/137da054051ad9f1eac42025f758db4ac9f22535) · [Tokenizer revision](https://huggingface.co/FacebookAI/xlm-roberta-base/tree/e73636d4f797dec63c3081bb6ed5c7b0bb3f2089)

## CLI performance

We timed the release executable from launch to exit, including UTF-8 validation, segmentation and writing sentence text to stdout. Each invocation used one hardware thread on the same 3D V-Cache chiplet, with stdin and stdout redirected to memory-backed files.

| Sentence mode | Reviews, one copy (ms) | Diagnostics, one copy (ms) | Reviews, 256 copies (MB/s) | Diagnostics, 256 copies (MB/s) |
|---|---:|---:|---:|---:|
| `simple` | 0.58 | 0.54 | 1,552 | 1,095 |
| `keep` | 0.61 | 0.56 | 1,286 | 922 |
| `split` | 0.58 | 0.54 | 1,562 | 1,105 |
| `attribution` | 0.61 | 0.56 | 1,219 | 880 |

Each document was followed by a blank line. One copy totaled 67,900 bytes for Reviews and 22,957 bytes for Diagnostics. For bulk throughput we repeated each input 256 times within a single invocation. Results are medians of 21 invocations per mode and input size after one warm-up. We checked the output against the concatenated results of processing each document separately.
