"""Refresh the four README benchmark tables on the Linux release benchmark host."""

import argparse
import hashlib
import json
import os
import platform
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path
from statistics import median

from benchmark_segmenters import RUST

ROOT = Path(__file__).resolve().parents[1]
README = ROOT / "README.md"
REVISIONS = (
    "2a69131592b85d30b33ebb99860b101e9f3c8d27",
    "f4cb5a54f7427c765fa156291eec36e3bdbcd017",
)
STAMP = re.compile(r"<!-- release-benchmarks: [0-9a-f]{64} -->")


def stamp():
    files = [
        "Cargo.toml",
        "Cargo.lock",
        "examples/benchmark_spans.rs",
        "scripts/refresh_benchmarks.py",
        "scripts/benchmark_cli.py",
        "scripts/benchmark_cli_input.py",
        "scripts/benchmark_segmenters.py",
        "scripts/benchmark_support.py",
        "scripts/benchmark_python_worker.py",
        "scripts/benchmark_node.cjs",
        "scripts/segmenter-benchmark-requirements.txt",
    ]
    files.extend(sorted(str(p.relative_to(ROOT)) for p in (ROOT / "src").rglob("*.rs")))
    h = hashlib.sha256()
    for name in files:
        h.update(
            name.encode() + b"\0" + hashlib.sha256((ROOT / name).read_bytes()).digest()
        )
    return f"<!-- release-benchmarks: {h.hexdigest()} -->"


def replace_rows(text: str, heading: str, rows: list[list[str]]) -> str:
    pattern = rf"^(\| {re.escape(heading)} \|[^\n]*\n\|[-:| ]+\|\n)(?:\|[^\n]+\|\n)+"
    body = "".join("| " + " | ".join(row) + " |\n" for row in rows)
    text, count = re.compile(pattern, re.MULTILINE).subn(lambda m: m[1] + body, text)
    if count != 1 or not body:
        raise ValueError(f"expected one populated README table for {heading}")
    return text


def version_cell(name, row, rust_version):
    if name in RUST:
        return rust_version
    packages = row["packages"]
    if name == "intl-ja":
        return f"[Node {packages['node']}](https://nodejs.org/api/intl.html), ICU {packages['icu']}"
    if name == "sentence-splitter":
        v = packages[name]
        return f"[{v}](https://www.npmjs.com/package/{name}/v/{v})"
    pkg = {"sat-3l-sm": "wtpsplit-lite", "spacy-sentencizer": "spacy"}.get(name, name)
    v = packages[pkg]
    link = f"[{v}](https://pypi.org/project/{pkg}/{v}/)"
    if name == "sat-3l-sm":
        return f"{pkg} {link}"
    if name == "ginza":
        return f"{link} (ja_ginza {packages['ja-ginza']})"
    return link


def render(text, libraries, cli, io, rust_version):
    for report in libraries:
        if report["systems"]["sat-3l-sm"]["artifact_sha256"] != {
            "sat-3l-sm/config.json": "d61498bc239f773126ee794446cdcad88822967e0b02ae7bd070f725c98be791",
            "sat-3l-sm/model_optimized.onnx": "8573277b4dbea9c5fb1b4cfd8c21e5aa628069ac8258d1342ba664e1b64ada6d",
            "xlm-roberta-base/tokenizer.json": "a898ea75433890f6610f4e470b8ebeb0c21dce5c8dd61f892eb09eb5919d2e2c",
        }:
            raise ValueError(
                "SaT model or tokenizer differs from the published comparison"
            )
    labels = {
        "rhoknp": "`rhoknp` (`RegexSenter`)",
        "bunkai": "`bunkai` (rules only)",
        "spacy-sentencizer": "`spacy-sentencizer` (blank Japanese pipeline)",
        "sat-3l-sm": "[`sat-3l-sm`](https://huggingface.co/segment-any-text/sat-3l-sm/tree/137da054051ad9f1eac42025f758db4ac9f22535)",
    }
    rows = []
    for name in libraries[0]["systems"]:
        row = libraries[0]["systems"][name]
        cells = [labels.get(name, f"`{name}`"), version_cell(name, row, rust_version)]
        for report in libraries:
            r = report["systems"][name]
            score = "—" if r["f1_valid"] is None else f"{r['f1_valid']:.4f}"
            cells.extend(
                [
                    f"{score} ({r['valid']}/{r['documents']})",
                    "—" if r["mb_per_s"] is None else f"{r['mb_per_s']:,.3f}",
                    f"{r['peak_rss_kib'] / 1024:,.1f}",
                ]
            )
        rows.append(cells)
    text = replace_rows(text, "Configuration", rows)
    for copies, heading in [("1", "one copy"), ("256", "256 copies")]:
        rows = []
        for name in cli[0]["inputs"][copies]["ns"]:
            cells = [f"`{name}`"]
            for report in cli:
                r = report["inputs"][copies]
                ns = median(r["ns"][name])
                cells.extend(
                    [
                        f"{ns / 1e6:.2f}"
                        if copies == "1"
                        else f"{r['bytes'] * 1000 / ns:,.0f}",
                        f"{r['memory'][name]['peak_rss_kib'] / 1024:.1f}",
                    ]
                )
            rows.append(cells)
        text = replace_rows(text, f"Sentence mode ({heading})", rows)
    rows = []
    for size, source in sorted({(r["bytes"], r["source"]) for r in io["raw"]}):
        samples = [r for r in io["raw"] if (r["bytes"], r["source"]) == (size, source)]
        rows.append(
            [
                str(round(size / 2**20)),
                source,
                f"{median(r['first_ms'] for r in samples):.2f}",
                f"{median(r['mb_s'] for r in samples):,.0f}",
                f"{median(r['rss_kib'] for r in samples) / 1024:.1f}",
            ]
        )
    return replace_rows(text, "Input (MiB)", rows)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "--check",
        action="store_true",
        help="check the README against the current benchmark sources",
    )
    p.add_argument("--cpu", type=int, help="logical CPU for all measurements")
    for arg in ("reviews", "diagnostics", "kuzukiri-python", "sat-dir", "out"):
        p.add_argument("--" + arg, type=Path)
    args = p.parse_args()
    original = README.read_text()
    fingerprint = stamp()
    if args.check:
        if STAMP.findall(original) != [fingerprint]:
            p.exit(
                1,
                "README benchmarks are stale. Run the full release benchmark refresh.\n",
            )
        return
    if any(v is None for k, v in vars(args).items() if k != "check"):
        p.error(
            "supply --cpu, --reviews, --diagnostics, --kuzukiri-python, --sat-dir and a new --out directory"
        )
    os.sched_setaffinity(0, {args.cpu})
    model = re.search(
        r"^model name\s*:\s*(.+)$", Path("/proc/cpuinfo").read_text(), re.MULTILINE
    )
    cpu = model[1] if model else platform.machine()
    cache = Path(f"/sys/devices/system/cpu/cpu{args.cpu}/cache/index3")
    if cache.exists() and (cache / "level").read_text().strip() == "3":
        cpu += f", L3 cache {(cache / 'size').read_text().strip()}"
    os.environ.update(
        OMP_NUM_THREADS="1", MKL_NUM_THREADS="1", OPENBLAS_NUM_THREADS="1"
    )
    corpora = (args.reviews.resolve(), args.diagnostics.resolve())
    for corpus, rev in zip(corpora, REVISIONS, strict=True):
        subprocess.run(
            ["git", "-C", corpus, "diff", "--exit-code", "--quiet", rev, "--", "data"],
            check=True,
        )
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=False)
    subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "--release",
            "--target-dir",
            "target",
            "--bin",
            "ja-segmenter",
            "--example",
            "benchmark_spans",
        ],
        cwd=ROOT,
        check=True,
    )

    def run(filename, script, *options):
        path = out / filename
        with path.open("w") as stream:
            subprocess.run(
                [sys.executable, ROOT / "scripts" / script, *options],
                cwd=ROOT,
                stdout=stream,
                check=True,
            )
        return json.loads(path.read_text())

    libraries, cli = [], []
    for name, corpus in zip(("reviews", "diagnostics"), corpora, strict=True):
        libraries.append(
            run(
                name + "-library.json",
                "benchmark_segmenters.py",
                corpus,
                "--memory",
                "--kuzukiri-python",
                args.kuzukiri_python.absolute(),
                "--sat-dir",
                args.sat_dir.resolve(),
            )
        )
        cli.append(
            run(
                name + "-cli.json",
                "benchmark_cli.py",
                corpus,
                "--memory",
                "--validate-first",
            )
        )
    io = run("io.json", "benchmark_cli_input.py", "--validate-first")
    rust_version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"][
        "version"
    ]
    updated = render(original, libraries, cli, io, rust_version)
    updated, host_count = re.subn(
        r"^Benchmark host: .*\.$",
        lambda _: f"Benchmark host: {cpu}.",
        updated,
        flags=re.MULTILINE,
    )
    if host_count != 1 or stamp() != fingerprint:
        raise ValueError(
            "missing or repeated benchmark host, or sources changed during measurement"
        )
    updated, count = STAMP.subn(fingerprint, updated)
    if count != 1 or README.read_text() != original:
        raise ValueError(
            "README benchmark marker missing, repeated, or README changed during measurement"
        )
    with tempfile.NamedTemporaryFile("w", dir=ROOT, delete=False) as f:
        f.write(updated)
    path = Path(f.name)
    path.chmod(README.stat().st_mode)
    path.replace(README)


if __name__ == "__main__":
    main()
