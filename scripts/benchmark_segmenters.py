"""Compare segmenters on a checkout of either development corpus linked in the README.

From the repository root, build the Rust worker and run the four library modes:
    cargo build --locked --release --example benchmark_spans
    python3 scripts/benchmark_segmenters.py CORPUS --systems rust-split-quotes rust-keep-quotes rust-split-quotes+join rust-keep-quotes+join

External adapters require the packages for the selected systems. Use --help for options.
"""

import argparse
import hashlib
import itertools
import json
import os
import platform
import random
import subprocess
import sys
import time
from collections import defaultdict
from importlib.metadata import version
from pathlib import Path
from statistics import median

from benchmark_support import (
    boundaries,
    bunkai_spans,
    digest,
    measure_memory,
    project,
    read_records,
    validate_records,
)

RUST = tuple(f"rust-{mode}{suffix}" for mode in ("split-quotes", "keep-quotes") for suffix in ("", "+join"))
NODE = ("intl-ja", "sentence-splitter")
EXTERNAL = ("bunkai", "ginza", "spacy-sentencizer", "pysbd", "ja-sentence-segmenter", "sentencex", "sentsplit",
            "rhoknp", "hasami", "sengiri")


def locate(text, parts):
    """Anchor returned strings in order, allowing only omitted inter-sentence whitespace."""
    cursor = 0
    for part in parts:
        if not part.strip():
            continue
        while not text.startswith(part, cursor) and cursor < len(text) and text[cursor].isspace():
            cursor += 1
        if not text.startswith(part, cursor):
            raise ValueError("output differs from source")
        yield cursor, cursor + len(part)
        cursor += len(part)


def load_external(name, sat_dir):
    if name == "bunkai":
        from bunkai import Bunkai
        model = Bunkai()
        return lambda text: bunkai_spans(model, text), ["bunkai", "janome"]
    if name in ("ginza", "spacy-sentencizer"):
        import spacy
        if name == "ginza":
            model = spacy.load("ja_ginza")
            packages = ["ginza", "ja-ginza"]
        else:
            model = spacy.blank("ja")
            model.add_pipe("sentencizer")
            packages = []
        return (lambda text: ((s.start_char, s.end_char) for s in model(text).sents),
                packages + ["spacy", "sudachipy", "sudachidict-core"])
    if name == "pysbd":
        import pysbd
        model = pysbd.Segmenter(language="ja", clean=False, char_span=True)
        return lambda text: ((s.start, s.end) for s in model.segment(text)), ["pysbd"]
    if name == "ja-sentence-segmenter":
        from ja_sentence_segmenter.split.simple_splitter import split_punctuation
        return (lambda text: locate(text, split_punctuation(text, punctuations=r"。！？!?")),
                ["ja-sentence-segmenter"])
    if name == "sentencex":
        import sentencex
        return lambda text: locate(text, sentencex.segment("ja", text)), ["sentencex"]
    if name == "rhoknp":
        from rhoknp import RegexSenter
        model = RegexSenter()
        return lambda text: locate(text, (s.text for s in model(text).sentences)), ["rhoknp"]
    if name == "hasami":
        import hasami
        return lambda text: locate(text, hasami.segment_sentences(text)), ["hasami"]
    if name == "sengiri":
        import ipadic
        import sengiri
        return (lambda text: locate(text, sengiri.tokenize(text, mecab_args=ipadic.MECAB_ARGS)),
                ["sengiri", "mecab-python3", "ipadic", "emoji"])
    if name == "kuzukiri":
        import kuzukiri
        model = kuzukiri.Segmenter()
        return lambda text: locate(text, model.split(text)), ["kuzukiri"]
    if name == "sentsplit":
        from sentsplit.segment import SentSplit
        model = SentSplit("ja")
        return lambda text: locate(text, model.segment(text, strip_spaces=False)), ["sentsplit", "python-crfsuite"]
    if name == "sat-3l-sm":
        import onnxruntime as ort
        from wtpsplit_lite import SaT
        options = ort.SessionOptions()
        options.intra_op_num_threads = 1
        options.inter_op_num_threads = 1
        tokenizer = sat_dir / "xlm-roberta-base/tokenizer.json"
        model = SaT(sat_dir / "sat-3l-sm", tokenizer_name_or_path=tokenizer,
                    ort_providers=["CPUExecutionProvider"], ort_kwargs={"sess_options": options})
        return lambda text: locate(text, model.split(text, threshold=0.25)), ["wtpsplit-lite", "onnxruntime", "tokenizers"]
    raise ValueError(name)


def native_frame(docs):
    frame = bytearray()
    for row in docs:
        data = row["input"].encode()
        frame.extend(len(data).to_bytes(8, "little"))
        frame.extend(data)
    return frame


def native_batch(binary, name, docs):
    output = subprocess.check_output([binary, name.removeprefix("rust-")], input=native_frame(docs))
    results = []
    for row, line in zip(docs, output.splitlines(), strict=True):
        elapsed, *items = line.split()
        char_index = {0: 0}
        offset = 0
        for i, char in enumerate(row["input"], 1):
            offset += len(char.encode())
            char_index[offset] = i
        spans = [tuple(char_index[int(k)] for k in item.split(b":")) for item in items]
        results.append((int(elapsed), spans, None))
    return results


def node_batch(name, docs):
    worker = Path(__file__).with_name("benchmark_node.cjs")
    data = json.dumps([r["input"] for r in docs], ensure_ascii=False).encode()
    reply = json.loads(subprocess.check_output(["node", worker, name], input=data))
    results = []
    for row, (ns, spans, error) in zip(docs, reply["rows"], strict=True):
        index = {0: 0}
        offset = 0
        for i, c in enumerate(row["input"], 1):
            offset += 1 + (ord(c) > 0xffff)
            index[offset] = i
        results.append((ns, [(index[a], index[b]) for a, b in spans], error))
    return results, reply["versions"]


def restore_gold(text, parts):
    stream, cuts = boundaries(parts)
    if stream != "".join(text.split()):
        raise ValueError("published references changed non-whitespace source text")
    offsets = [0]
    count = 0
    for i, char in enumerate(text):
        if not char.isspace():
            count += 1
            if count in cuts:
                offsets.append(i + 1)
    offsets.append(len(text))
    return [text[a:b] for a, b in itertools.pairwise(offsets)]


def references(path, split, policy):
    if path.is_file():
        if policy is None:
            raise ValueError("select the reference --policy for a JSONL manifest")
        return read_records(path, split, policy), {path.name: digest(path)}, policy
    hashes, rows = {}, []
    if (path / "data/vanilla").is_dir():
        reference = "utterance"
        for source in ("hotel", "spot"):
            item = path / "data" / "vanilla" / source / f"quasi_{source}.VanillaUtterance.jsonl"
            hashes[str(item.relative_to(path))] = digest(item)
            for line in item.read_text(encoding="utf8").splitlines():
                r = json.loads(line)
                parts = [u["text"] for u in r["utterances"] if u["text"]]
                key = r["docid"]["id"]
                rows.append({"id": key, "group": key, "source": source, "split": r["purpose"],
                                 "input": "".join(parts), "references": {reference: parts}})
    else:
        reference = "published"
        for source in ("wikipedia", "cc100", "emoji", "kaomoji", "named_entity", "new_line"):
            item = path / "data" / (source + ".jsonl")
            hashes[str(item.relative_to(path))] = digest(item)
            for index, line in enumerate(item.read_text(encoding="utf8").splitlines(), 1):
                r = json.loads(line)
                parts = restore_gold(r["input"], r["output"])
                key = f"{source}/{index}"
                rows.append({"id": key, "group": key, "source": source, "split": "dev",
                                 "input": r["input"], "references": {reference: parts}})
    if policy is not None:
        raise ValueError("a publisher checkout already defines the reference; omit --policy")
    return validate_records(rows, split, reference, [reference]), hashes, reference


def external_batch(segment, docs):
    results: list[tuple[int, list[tuple[int, int]], str | None]] = []
    for row in docs:
        start = time.perf_counter_ns()
        try:
            spans = list(segment(row["input"]))
        except Exception as exc:  # noqa: BLE001 -- record adapter failures per document
            results.append((time.perf_counter_ns() - start, [], f"{type(exc).__name__}: {exc}"))
        else:
            results.append((time.perf_counter_ns() - start, spans, None))
    return results


def score(row, policy, spans, error):
    gold = boundaries(row["references"][policy])[1]
    result = {"id": row["id"], "group": row["group"], "source": row["source"], "gold_cuts": len(gold)}
    if error is None:
        try:
            raw, predicted = project(row["input"], spans)
        except ValueError as exc:
            error = str(exc)
        else:
            return dict(**result, spans_utf8=raw, tp=len(predicted & gold),
                        fp=len(predicted - gold), fn=len(gold - predicted), exact=predicted == gold)
    return dict(**result, error=error)


def ratio(a, b):
    return a / b if b else None


def summarize(rows):
    valid = [r for r in rows if "error" not in r]
    tp, fp, fn = (sum(r[k] for r in valid) for k in ("tp", "fp", "fn"))
    return {"documents": len(rows), "valid": len(valid), "failed": len(rows)-len(valid),
                "gold_cuts": sum(r["gold_cuts"] for r in rows), "tp": tp, "fp": fp, "fn": fn,
                "precision_valid": ratio(tp, tp+fp), "recall_valid": ratio(tp, tp+fn),
                "f1_valid": ratio(2*tp, 2*tp+fp+fn),
                "exact_all": sum(r["exact"] for r in valid)/len(rows)}


def worker_memory(args, name, docs):
    if name in RUST:
        command = [args.rust_worker, name.removeprefix("rust-")]
        data = native_frame(docs + docs)
    else:
        data = json.dumps([r["input"] for r in docs], ensure_ascii=False).encode()
        if name in NODE:
            command = ["node", Path(__file__).with_name("benchmark_node.cjs"), name]
        else:
            python = args.kuzukiri_python if name == "kuzukiri" else sys.executable
            command = [python, Path(__file__).with_name("benchmark_python_worker.py"), name]
            if name == "sat-3l-sm":
                command.append(args.sat_dir)
    return measure_memory(command, input=data)


def benchmark(args):
    records, hashes, reference = references(args.manifest, args.split, args.policy)
    docs = [r for r in records if reference in r["references"]]
    byte_count = sum(len(r["input"].encode()) for r in docs)
    systems = args.systems
    memory = {name: worker_memory(args, name, docs) for name in systems} if args.memory else {}
    models, metadata = {}, {}
    for name in systems:
        if name in RUST:
            metadata[name] = {"worker_sha256": digest(args.rust_worker)}
        elif name in NODE or name == "kuzukiri":
            metadata[name] = {}
        else:
            model, packages = load_external(name, args.sat_dir)
            models[name] = model
            metadata[name] = {"packages": {p: version(p) for p in packages}}

    if "sat-3l-sm" in systems:
        artifact_hashes = {}
        for f in ("sat-3l-sm/config.json", "sat-3l-sm/model_optimized.onnx", "xlm-roberta-base/tokenizer.json"):
            with (args.sat_dir / f).open("rb") as src:
                artifact_hashes[f] = hashlib.file_digest(src, "sha256").hexdigest()
        metadata["sat-3l-sm"].update(artifact_sha256=artifact_hashes, threshold=0.25, provider="CPUExecutionProvider")
    rng = random.Random(args.seed)
    timings = defaultdict(list)
    predictions = {}
    for round_index in range(args.rounds + 1):
        order = docs.copy()
        rng.shuffle(order)
        for name in rng.sample(systems, len(systems)):
            if name in RUST:
                result = native_batch(args.rust_worker, name, order + order)[len(order):]
            elif name == "kuzukiri":
                worker = Path(__file__).with_name("benchmark_python_worker.py")
                data = json.dumps([r["input"] for r in order], ensure_ascii=False).encode()
                reply = json.loads(subprocess.check_output([args.kuzukiri_python, worker, name], input=data))
                result = reply.pop("rows")
                metadata[name] = reply
            elif name in NODE:
                result, versions = node_batch(name, order)
                metadata[name]["packages"] = versions
            else:
                result = external_batch(models[name], order)
            by_id = {row["id"]: score(row, reference, spans, error)
                     for row, (_, spans, error) in zip(order, result, strict=True)}
            if round_index == 0:
                predictions[name] = by_id
            else:
                if by_id != predictions[name]:
                    raise RuntimeError(f"{name}: output changed between rounds")
                timings[name].append(sum(ns for ns, _, _ in result))

    reports = {}
    for name in systems:
        rows = [predictions[name][r["id"]] for r in docs]
        by_source = defaultdict(list)
        for row in rows:
            by_source[row["source"]].append(row)
        summary = summarize(rows)
        ns = median(timings[name])
        reports[name] = dict(**metadata[name], **memory.get(name, {}), **summary, measured_ns=timings[name],
                             mb_per_s=byte_count*1000/ns if not summary["failed"] else None,
                             docs_per_s=len(rows)*1e9/ns if not summary["failed"] else None,
                             by_source={s: summarize(rs) for s, rs in by_source.items()}, rows=rows)
    return {"input_files_sha256": hashes, "split": args.split, "reference": reference,
                "documents_in_split": len(records), "labeled_documents": len(docs), "input_utf8_bytes": byte_count,
                "seed": args.seed, "rounds": args.rounds, "platform": platform.platform(),
                "machine": platform.machine(), "python": platform.python_version(),
                "affinity": sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None,
                "thread_env": {v: os.environ.get(v) for v in ("OMP_NUM_THREADS", "MKL_NUM_THREADS", "OPENBLAS_NUM_THREADS")},
                "systems": reports}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--rust-worker", type=Path, default=Path("target/release/examples/benchmark_spans"))
    parser.add_argument("--policy", help="reference key for a custom JSONL manifest")
    parser.add_argument("--split", choices=("train", "dev", "test"), default="dev")
    parser.add_argument("--systems", nargs="+", choices=RUST+NODE+EXTERNAL+("sat-3l-sm", "kuzukiri"))
    parser.add_argument("--kuzukiri-python", type=Path, help="Python 3.11 with kuzukiri installed")
    parser.add_argument("--sat-dir", type=Path, help="local root containing sat-3l-sm and xlm-roberta-base")
    parser.add_argument("--memory", action="store_true", help="measure isolated worker peak RSS (Linux, GNU time)")
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--seed", type=int, default=42)
    args = parser.parse_args()
    if args.systems is None:
        args.systems = list(RUST + NODE + EXTERNAL) + (["sat-3l-sm"] if args.sat_dir else [])
        if args.kuzukiri_python:
            args.systems.append("kuzukiri")
    if "kuzukiri" in args.systems and args.kuzukiri_python is None:
        parser.error("kuzukiri requires --kuzukiri-python")
    if "sat-3l-sm" in args.systems and args.sat_dir is None:
        parser.error("sat-3l-sm requires --sat-dir")
    if args.rounds < 1 or len(set(args.systems)) != len(args.systems):
        parser.error("choose distinct systems and at least one measured round")
    report = benchmark(args)
    memory_header = "  RSS MiB" if args.memory else ""
    print(f"{'System':22} {'valid/docs':>10} {'F1(valid)':>10} {'exact/all':>10} {'MB/s':>10}{memory_header}", file=sys.stderr)
    for name, row in report["systems"].items():
        coverage = f"{row['valid']}/{row['documents']}"
        f1 = "-" if row["f1_valid"] is None else f"{row['f1_valid']:.4f}"
        speed = "-" if row["mb_per_s"] is None else f"{row['mb_per_s']:.3f}"
        rss = f" {row['peak_rss_kib']/1024:8.1f}" if args.memory else ""
        print(f"{name:22} {coverage:>10} {f1:>10} {row['exact_all']:10.4f} {speed:>10}{rss}", file=sys.stderr)
    print(json.dumps(report, ensure_ascii=False, allow_nan=False))


if __name__ == "__main__":
    main()
