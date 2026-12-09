"""Build with cargo build --release --locked. Run on Linux with:
    taskset -c N python3 scripts/benchmark_cli.py CORPUS
"""

import argparse
import json
import os
import random
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from benchmark_segmenters import references
from benchmark_support import digest, measure_memory

parser = argparse.ArgumentParser(description="Time the release CLI on a pinned corpus checkout using memory-backed files (Linux).")
parser.add_argument("checkout", type=Path)
parser.add_argument("--binary", type=Path, default=Path("target/release/ja-segmenter"))
parser.add_argument("--memory", action="store_true", help="measure CLI peak RSS (Linux, GNU time)")
parser.add_argument("--validate-first", action="store_true", help="time whole-input validation")
args = parser.parse_args()
binary = args.binary.resolve()
modes = {mode + suffix: [binary, "sentences", mode, *flags]
         for mode in ("split-quotes", "keep-quotes")
         for suffix, flags in [("", []), ("+join", ["--join-attribution"])]}
if args.validate_first:
    for command in modes.values():
        command.append("--validate-first")
rows, hashes, _ = references(args.checkout, "dev", None)
result = {"binary_sha256": digest(binary), "validate_first": args.validate_first,
          "input_files_sha256": hashes, "affinity": sorted(os.sched_getaffinity(0)), "inputs": {}}
docs = [r["input"].encode() for r in rows]
block = b"".join(doc + b"\n\n" for doc in docs)
rng = random.Random(42)
expected = {}
for mode, command in modes.items():
    expected[mode] = b"".join(subprocess.check_output(command, input=doc) for doc in docs)
for copies in (1, 256):
    data = block * copies
    ns: dict[str, list[int]] = {m: [] for m in modes}
    with tempfile.TemporaryFile(dir="/dev/shm") as src, tempfile.TemporaryFile(dir="/dev/shm") as dst:
        src.write(data)
        for round_no in range(22):
            for mode in rng.sample(list(modes), len(modes)):
                src.seek(0)
                dst.seek(0)
                dst.truncate()
                start = time.perf_counter_ns()
                subprocess.run(modes[mode], stdin=src, stdout=dst, check=True)
                elapsed = time.perf_counter_ns() - start
                if round_no:
                    ns[mode].append(elapsed)
                if round_no in (0, 21):
                    dst.seek(0)
                    if dst.read() != expected[mode] * copies:
                        raise ValueError(f"batch output differs from per-document output for {mode}")
        record = {"bytes": len(data), "ns": ns}
        if args.memory:
            memory = {mode: measure_memory(modes[mode], stdin=src, stdout=dst)
                                for mode in modes}
            record["memory"] = memory
    result["inputs"][copies] = record
    for mode, times in ns.items():
        median_ns = statistics.median(times)
        rss = f", {memory[mode]['peak_rss_kib']/1024:.1f} MiB peak RSS" if args.memory else ""
        print(f"{mode} {copies} copies: {median_ns / 1e6:.2f} ms, {len(data) * 1000 / median_ns:.0f} MB/s{rss}", file=sys.stderr)
print(json.dumps(result))
