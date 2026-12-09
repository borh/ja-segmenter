"""Compare regular-file and pipe input for the release CLI on Linux with GNU time."""
import argparse
import json
import os
import random
import subprocess
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from benchmark_support import digest


@contextmanager
def open_input(path, kind):
    with path.open("rb") as source:
        if kind == "file":
            yield source
        else:
            with subprocess.Popen(["cat"], stdin=source, stdout=subprocess.PIPE) as producer:
                assert producer.stdout is not None
                with producer.stdout as pipe:
                    yield pipe
                if producer.wait():
                    raise RuntimeError("input producer failed")


def timed_run(command, source, expected_size):
    start = time.perf_counter_ns()
    with subprocess.Popen(command, stdin=source, stdout=subprocess.PIPE, bufsize=0) as process:
        assert process.stdout is not None
        with process.stdout as output:
            size = len(output.read(1))
            first = time.perf_counter_ns()
            while chunk := output.read(1024 * 1024):
                size += len(chunk)
        if process.wait() or size != expected_size:
            raise RuntimeError("incomplete CLI output")
    elapsed = time.perf_counter_ns() - start
    return {"first_ms": (first - start) / 1e6, "mb_s": expected_size * 1000 / elapsed}


def benchmark(binary, directory, validate_first=False):
    command = [binary, "sentences", "split-quotes"]
    strict_command = [*command, "--validate-first"]
    if validate_first:
        command = strict_command
    path = directory / "input"
    rss = directory / "rss"
    unit = "今日の天気を調べました。\n".encode()
    rng = random.Random(23)
    rows = []
    for mib in (1, 64):
        count = mib * 2**20 // len(unit)
        with path.open("wb") as stream:
            for _ in range(count // 4096):
                stream.write(unit * 4096)
            stream.write(unit * (count % 4096))
        size = path.stat().st_size
        for repetition in range(8):
            for kind in rng.sample(["file", "pipe"], 2):
                with open_input(path, kind) as source:
                    timing = timed_run(command, source, size)
                with open_input(path, kind) as source:
                    subprocess.run(["time", "-f", "%M", "-o", rss, "--", *command],
                                   stdin=source, stdout=subprocess.DEVNULL, check=True)
                if repetition:
                    rows.append(dict(bytes=size, source=kind, rep=repetition,
                                     rss_kib=int(rss.read_text()), **timing))
        with path.open("ab") as stream:
            stream.write(b"\xff")
        for kind in ("file", "pipe"):
            with open_input(path, kind) as source:
                result = subprocess.run(strict_command, stdin=source,
                                        capture_output=True, check=False)
            if result.returncode == 0 or result.stdout:
                raise RuntimeError(f"invalid UTF-8 accepted or partial output written for {kind}")
    return {"binary_sha256": digest(binary), "validate_first": validate_first, "affinity": sorted(os.sched_getaffinity(0)), "raw": rows}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/ja-segmenter"))
    parser.add_argument("--validate-first", action="store_true", help="time whole-input validation")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        print(json.dumps(benchmark(args.binary.resolve(), Path(directory), args.validate_first)))
