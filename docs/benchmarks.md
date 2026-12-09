# Benchmark guide

## Refresh the README before a release

Run the refresh from the repository root on Linux. For results comparable with earlier releases, use the same benchmark host and set `BENCH_CPU` to a logical CPU on the 3D V-Cache chiplet.

- Install Cargo, GNU time, Node and Python 3.11 or later. Install the [pinned Python packages](../scripts/segmenter-benchmark-requirements.txt) in the environment that runs the command.
- Make the Node package `sentence-splitter` available through `NODE_PATH`. Supply a separate Python interpreter with Kuzukiri installed. The [results table](../README.md#japanese-sentence-segmentation-benchmark) lists the measured versions.
- Check out both benchmark corpora at the [listed revisions](../README.md#datasets). Under `--sat-dir`, provide `sat-3l-sm/config.json`, `sat-3l-sm/model_optimized.onnx` and `xlm-roberta-base/tokenizer.json`.

```sh
python scripts/refresh_benchmarks.py --cpu "$BENCH_CPU" \
  --reviews /path/to/quasi_japanese_reviews --diagnostics /path/to/ja-senter-benchmark \
  --kuzukiri-python /path/to/kuzukiri-env/bin/python --sat-dir /path/to/models \
  --out target/benchmarks-vX.Y.Z
```

Choose a new output directory for each run. It holds five JSON files with the raw measurements. After the run succeeds, review the four updated README tables and commit them before tagging. Run `python scripts/refresh_benchmarks.py --check` to verify that the benchmark source fingerprint is current. CI runs this check on version tags.

## Read the measurements

| Benchmark | What the timing includes |
|---|---|
| [Library](../scripts/benchmark_segmenters.py) | Warm segmentation of individual documents. Micro-F1 counts internal sentence boundaries across aligned documents. |
| [CLI](../scripts/benchmark_cli.py) | Process startup, whole-input validation, segmentation and output. One corpus copy measures latency. A batch of 256 copies measures throughput. |
| [File and pipe](../scripts/benchmark_cli_input.py) | Time until the first output byte and throughput through the last byte, each reported as the median of seven runs. |

Peak RSS measures memory for the whole process, including any runtime and loaded model. For the library and CLI tables, RSS is the median of three fresh processes per configuration, measured separately from throughput. When running the scripts individually, use `--memory` for those two tables and `--validate-first` for both CLI benchmarks.

## Compare quotation policies

A boundary inside a quotation can be correct under one policy and incorrect under another. In `「待て！戻れ」`, the position after `！` has character offset 4. To score keeping the quotation together under one reading and splitting it under the other, label that position `"keep": false, "split": true`.

Run one dataset edition and partition at a time. This example uses saved predictions from two configurations named `rules-keep` and `rules-split`.

```sh
python scripts/benchmark_policies.py passages.json references.json \
  --predictions predictions.json --mode-pair rules-keep rules-split \
  --baseline rules-keep --out comparison
```

| File | Contents |
|---|---|
| `passages.json` | An array of passages with a unique ID (`group`), sampling stratum (`arm`) and scored text (`core`). Optional `left` and `right` fields supply context. Set `family` for passages from the same work family. |
| `references.json` | An array of labeled positions. Each row gives the passage ID, `char` (the number of Unicode code points through the preceding non-whitespace character in the core), and Boolean or null `keep` and `split` labels. Optional `phenomena` tags group errors for analysis. |
| `predictions.json` | A mapping from configuration name to passage ID to sorted cut offsets in the same units. Use `[]` for a passage with zero cuts and `null` when predictions could not be aligned. |

The Markdown report gives missed and extra cuts by phenomenon. Comparisons use passages aligned by every configuration and positions labeled under both policies. With `--baseline`, the report also gives paired differences in F1 with bootstrap intervals by work family. Add `--figure` for a PDF (requires Matplotlib).

Use `--run` to evaluate installed segmenters on the core and its surrounding context. For Soranoha data, a policy Parquet file can replace both input arrays (requires PyArrow). For a single reading, pass the focal positions JSON with `--reading outer`, `quoted` or `paragraph`. Use paragraph predictions for the paragraph reading. [Policy benchmark](../scripts/benchmark_policies.py)

## Compare UTF-8 validators

Build both binaries with the same release settings. For profile-guided builds, train both on the same input. Use the Quasi Japanese Reviews revision in the [dataset table](../README.md#datasets).

```sh
python scripts/benchmark_cli_utf8.py /path/to/quasi_japanese_reviews ./baseline ./candidate > timings.json
```

The comparison checks output hashes before timing roughly 128 MiB each of review text, mixed Japanese and English, and ASCII-heavy text. It alternates binary order across 16 pairs and records each elapsed time. The default worker counts are 1 and 14. Use `--threads` to select others.
