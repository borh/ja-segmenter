"""Compare two sentence CLI builds on Japanese, mixed, and ASCII streaming inputs."""

import argparse
import hashlib
import json
import platform
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from benchmark_segmenters import references
from benchmark_support import digest


def workloads(checkout):
    if not (checkout / "data/vanilla").is_dir():
        raise ValueError(f"expected a Quasi Japanese Reviews checkout: {checkout}")
    records, hashes, _ = references(checkout, "dev", None)
    reviews = [record["input"] for record in records]
    return hashes, {
        "reviews": ("\n".join(reviews) + "\n").encode(),
        "mixed": ("notes-v2: 32 deg F. " + "\n".join(
            text + " (ref. v3.4, units: EUR 19.95) 🙂" for text in reviews
        ) + "\n").encode(),
        "mostly-ascii": ("計測: " + " abc def 1234567890 " * 400 + "\n").encode(),
        "ascii-runs": ("日本語" * 256 + "\n" + "plain text " * 700 + "\n").encode(),
        "ascii": b"On Tuesday the 12th, the wind dropped. Everyone went outside.\n",
    }


def output_digest(command, source):
    source.seek(0)
    with subprocess.Popen(command, stdin=source, stdout=subprocess.PIPE) as child:
        checksum = hashlib.file_digest(child.stdout, "sha256").hexdigest()
        if child.wait():
            raise RuntimeError(f"failed: {command}")
        return checksum


def measure(commands, source, pairs):
    checksums = [output_digest(command, source) for command in commands]
    if checksums[0] != checksums[1]:
        raise ValueError(f"output differs for {commands}")
    timings = []
    for pair in range(pairs):
        ns = [0, 0]
        for i in ((0, 1) if pair % 2 == 0 else (1, 0)):
            source.seek(0)
            start = time.perf_counter_ns()
            subprocess.run(commands[i], stdin=source, stdout=subprocess.DEVNULL, check=True)
            ns[i] = time.perf_counter_ns() - start
        timings.append(ns)
    gain = statistics.median(base / candidate - 1 for base, candidate in timings)
    return {"output_sha256": checksums[0], "baseline_candidate_ns": timings,
            "median_throughput_change_percent": gain * 100}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path, help="Quasi Japanese Reviews checkout")
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--threads", nargs="+", type=int, default=[1, 14])
    parser.add_argument("--pairs", type=int, default=16)
    args = parser.parse_args()
    if args.pairs < 2 or args.pairs % 2 or min(args.threads) < 1:
        parser.error("use an even positive pair count and positive thread counts")
    hashes, inputs = workloads(args.checkout)
    binaries = [args.baseline.resolve(), args.candidate.resolve()]
    results = []
    for name, unit in inputs.items():
        with tempfile.TemporaryFile() as source:
            copies = (128 << 20) // len(unit)
            for _ in range(copies // 128):
                source.write(unit * 128)
            source.write(unit * (copies % 128))
            size = source.tell()
            for workers in args.threads:
                commands = [[binary, "sentences", "--threads", str(workers)] for binary in binaries]
                row = measure(commands, source, args.pairs)
                results.append(dict(workload=name, bytes=size, threads=workers, **row))
                print(f"{name}, {workers} workers: {row['median_throughput_change_percent']:+.1f}%",
                      file=sys.stderr)
    print(json.dumps({"platform": platform.platform(), "corpus_sha256": hashes,
                      "baseline_sha256": digest(binaries[0]), "candidate_sha256": digest(binaries[1]),
                      "results": results}))


if __name__ == "__main__":
    main()
