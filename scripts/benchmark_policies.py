"""Compare internal boundary decisions on qualified Soranoha passage positions."""

import argparse
import json
import random
import re
from collections import Counter, defaultdict
from importlib.metadata import version
from operator import itemgetter
from pathlib import Path

from benchmark_segmenters import (
    EXTERNAL,
    NODE,
    RUST,
    external_batch,
    load_external,
    native_batch,
    node_batch,
)
from benchmark_support import digest, project

PARAGRAPH = ("rust-blank-line", "rust-line", "rust-indented")


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key {key}")
        result[key] = value
    return result


def read(path):
    return json.loads(path.read_text(encoding="utf8"), object_pairs_hook=unique)


def write(path, data):
    path.write_text(
        json.dumps(data, ensure_ascii=False, indent=2, allow_nan=False) + "\n"
    )


def load_inputs(passages, references, reading):
    if references is not None:
        return read(passages), read(references)
    if passages.suffix == ".json" and reading in ("outer", "quoted", "paragraph"):
        values = {
            "outer": {"ends": True, "continues": False},
            "quoted": {"cut": True, "join": False},
            "paragraph": {"new_unit": True, "same_unit": False},
        }[reading]
        docs, refs = [], []
        for r in read(passages):
            if r["layer"] != reading:
                continue
            text = r["text"]
            raw = text.encode()
            start, end = r["core"]
            lo, hi = r["gap_bytes"]
            if (
                r["window_start"] != start
                or end - start != len(raw)
                or not start <= lo <= hi <= end
                or raw[lo - start : hi - start].decode().strip()
            ):
                raise ValueError(f"unexpected focal source geometry for {r['group']}")
            if r["reference"] is not None and not r["source_eligible"]:
                raise ValueError("ineligible focal reference")
            docs.append(
                {
                    "group": r["group"],
                    "arm": r["arm"],
                    "byte": start,
                    "core": text,
                    "left": r["left"],
                    "right": r["right"],
                }
            )
            prefix = raw[: lo - start].decode().rstrip()
            refs.append(
                {
                    "group": r["group"],
                    "char": len(prefix),
                    "byte": start + len(prefix.encode()),
                    reading: values[r["reference"]]
                    if r["reference"] is not None
                    else None,
                }
            )
        return docs, refs
    if passages.suffix != ".parquet":
        raise ValueError("supply reference JSON or a Soranoha policy Parquet file")
    import pyarrow.parquet as pq

    docs, refs = [], []
    for row in pq.read_table(passages).to_pylist():
        doc = {k: row[k] for k in ("group", "slug", "left", "core", "right")}
        doc["byte"] = row["core_start_byte"]
        doc["arm"] = " / ".join(
            str(row[k])
            for k in ("source_edition", "scope", "sampling_arm", "sampling_stratum")
            if row[k]
        )
        docs.append(doc)
        for t in row["targets"]:
            refs.append(
                {
                    "group": doc["group"],
                    "char": t["char_end"],
                    "byte": t["source_byte"],
                    "keep": t["keep"],
                    "split": t["split"],
                }
            )
    return docs, refs


def allowed(row):
    core = row["core"]
    limit = len(core) if row.get("right", "").strip() else len(core.rstrip()) - 1
    return {i for i, c in enumerate(core, 1) if i <= limit and not c.isspace()}


def validate(docs, refs, policies):
    groups = {}
    for row in docs:
        g = row["group"]
        if not g or g in groups or not row["core"].strip() or not row["arm"]:
            raise ValueError(f"invalid or repeated passage {g}")
        groups[g] = allowed(row)
    seen = set()
    for r in refs:
        g, i = r["group"], r["char"]
        if type(i) is not int or i not in groups[g] or (g, i) in seen:
            raise ValueError(f"invalid or repeated site {g}/{i}")
        seen.add((g, i))
        if any(r[p] is not None and type(r[p]) is not bool for p in policies):
            raise ValueError(f"invalid label at {g}/{i}")
        tags = r.get("phenomena", [])
        if not isinstance(tags, list) or any(
            not isinstance(t, str) or not t for t in tags
        ):
            raise ValueError(f"invalid phenomena at {g}/{i}")
    if not docs or not refs:
        raise ValueError("empty passage or reference inventory")
    return groups


def validate_predictions(predictions, groups):
    for name, pred in predictions.items():
        if pred.keys() != groups.keys():
            raise ValueError(f"{name}: passage IDs differ from inventory")
        for g, offsets in pred.items():
            if offsets is None:
                continue
            if (
                not isinstance(offsets, list)
                or any(type(i) is not int or i not in groups[g] for i in offsets)
                or sorted(set(offsets)) != offsets
            ):
                raise ValueError(
                    f"{name}/{g}: expected sorted unique core character offsets"
                )


def predict(name, docs, args):
    inputs = [
        {"input": r.get("left", "") + r["core"] + r.get("right", "")} for r in docs
    ]
    if name in RUST + PARAGRAPH:
        batch = native_batch(args.rust_worker, name, inputs)
        metadata = {"worker_sha256": digest(args.rust_worker)}
    elif name in NODE:
        batch, metadata = node_batch(name, inputs)
    else:
        segment, packages = load_external(name, args.sat_dir)
        batch = external_batch(segment, inputs)
        metadata = {p: version(p) for p in packages}
        if name == "sat-3l-sm":
            metadata["model_files"] = {
                str(p.relative_to(args.sat_dir)): digest(p)
                for p in [
                    args.sat_dir / "sat-3l-sm/model_optimized.onnx",
                    args.sat_dir / "sat-3l-sm/config.json",
                    args.sat_dir / "xlm-roberta-base/tokenizer.json",
                ]
            }
    out: dict[str, list[int] | None] = {}
    errors = {}
    for doc, inp, (_, spans, error) in zip(docs, inputs, batch, strict=True):
        g = doc["group"]
        if error is None:
            text = inp["input"]
            try:
                _, cuts = project(text, spans)
                positions = (i for i, c in enumerate(text, 1) if not c.isspace())
                start = len(doc.get("left", ""))
                eligible = allowed(doc)
                out[g] = [
                    i - start
                    for n, i in enumerate(positions, 1)
                    if n in cuts and i - start in eligible
                ]
                continue
            except ValueError as exc:
                error = str(exc)
        out[g] = None
        errors[g] = error
    return out, metadata, errors


def ratio(a, b):
    return a / b if b else None


def f1(counts):
    return ratio(2 * counts["tp"], 2 * counts["tp"] + counts["fp"] + counts["fn"])


def measures(counts):
    return {
        **{k: counts[k] for k in ("tp", "fp", "fn", "tn")},
        "precision": ratio(counts["tp"], counts["tp"] + counts["fp"]),
        "recall": ratio(counts["tp"], counts["tp"] + counts["fn"]),
        "f1": f1(counts),
    }


def summarize(
    docs, refs, predictions, policies, mode_pairs, baseline, repetitions, seed
):
    groups = validate(docs, refs, policies)
    validate_predictions(predictions, groups)
    by_id = {r["group"]: r for r in docs}
    by_arm = defaultdict(list)
    for doc in docs:
        by_arm[doc["arm"]].append(doc["group"])
    sites = defaultdict(list)
    line_break = re.compile(r"[^\S\r\n]*[\r\n]")
    by_group = defaultdict(list)
    for r in refs:
        by_group[r["group"]].append(r)
    for group, passage_refs in by_group.items():
        doc = by_id[group]
        core = doc["core"]
        visible = core + doc.get("right", "")
        previous, byte = 0, doc.get("byte", 0)
        for r in sorted(passage_refs, key=itemgetter("char")):
            if r.get("arm", doc["arm"]) != doc["arm"]:
                raise ValueError("reference arm differs from passage")
            i = r["char"]
            if "byte" in doc and "byte" in r:
                byte += len(core[previous:i].encode())
                previous = i
                if byte != r["byte"]:
                    raise ValueError(f"reference byte offset differs at {group}/{i}")
            if "slug" in r and r["slug"] != doc.get("slug"):
                raise ValueError("reference work differs from passage")
            tags = {"all-listed", *r.get("phenomena", [])}
            char = core[i - 1]
            if char in "」』":
                tags.add("after-closing-quote")
            if char in "！？!?":
                tags.add("after-exclamation-or-question-mark")
            if line_break.match(visible, i):
                tags.add("before-line-break")
            sites[group].append((i, tuple(r[p] for p in policies), tags))
    arms = {}
    for arm, ids in by_arm.items():
        common = [
            g for g in ids if all(pred[g] is not None for pred in predictions.values())
        ]
        families = sorted({by_id[g].get("family", g) for g in common})
        aligned = {
            n: sum(pred[g] is not None for g in ids) for n, pred in predictions.items()
        }
        rows = [(g, i, y, tags) for g in common for i, y, tags in sites[g]]
        qualified = [(g, i, y, tags) for g, i, y, tags in rows if None not in y]
        tag_names = sorted(
            {tag for g in ids for _, _, tags in sites[g] for tag in tags}
            | ({"attached-report"} if len(policies) == 2 else {"all-listed"})
        )
        systems = {}
        clusters: dict = {}
        by_system = {
            n: {g: set(pred[g]) for g in common} for n, pred in predictions.items()
        }
        for name, cuts in by_system.items():
            clusters[name] = {}
            policy_scores = {}
            for j, policy in enumerate(policies):
                counts: Counter = Counter()
                by_family: dict = {f: Counter() for f in families}
                diagnostic: dict = {t: Counter() for t in tag_names}
                for g, i, y, tags in qualified:
                    cut = i in cuts[g]
                    key = ("tp" if cut else "fn") if y[j] else ("fp" if cut else "tn")
                    counts[key] += 1
                    by_family[by_id[g].get("family", g)][key] += 1
                    for t in tags:
                        diagnostic[t][key] += 1
                policy_scores[policy] = {
                    **measures(counts),
                    "phenomena": {t: measures(c) for t, c in diagnostic.items()},
                }
                clusters[name][policy] = by_family
            switches = [(g, i) for g, i, y, _ in qualified if y == (False, True)]
            systems[name] = {
                "policies": policy_scores,
                "split_preference": [
                    sum(i in cuts[g] for g, i in switches),
                    len(switches),
                ],
            }
        modes = {}
        for keep, split in mode_pairs:
            k, s = by_system[keep], by_system[split]
            switch = [(g, i, y) for g, i, y, _ in qualified if y[0] != y[1]]
            stable = [(g, i) for g, i, y, _ in qualified if y[0] == y[1]]
            modes[f"{keep} / {split}"] = {
                "both_requested": [
                    sum((i in k[g], i in s[g]) == y for g, i, y in switch),
                    len(switch),
                ],
                "changed_on_stable": [
                    sum((i in k[g]) != (i in s[g]) for g, i in stable),
                    len(stable),
                ],
            }
        arms[arm] = {
            "passages": len(ids),
            "aligned": aligned,
            "common_passages": len(common),
            "common_families": len(families),
            "listed_sites": sum(len(sites[g]) for g in ids),
            "common_sites": len(rows),
            "qualified_common_sites": len(qualified),
            "resolved_by_policy": {
                p: sum(y[j] is not None for _, _, y, _ in rows)
                for j, p in enumerate(policies)
            },
            "phenomenon_support": {
                t: {
                    "drawn_sites": sum(
                        t in tags for g in ids for _, _, tags in sites[g]
                    ),
                    "qualified_common_sites": sum(
                        t in tags for _, _, _, tags in qualified
                    ),
                    "qualified_families": len(
                        {
                            by_id[g].get("family", g)
                            for g, _, _, tags in qualified
                            if t in tags
                        }
                    ),
                }
                for t in tag_names
            },
            "systems": systems,
            "mode_pairs": modes,
            "paired_f1_differences": intervals(
                clusters, baseline, families, policies, repetitions, seed
            ),
        }
    return arms


def intervals(clusters, baseline, families, policies, repetitions, seed):
    if baseline is None or len(families) < 2:
        return {}
    rng = random.Random(seed)
    names = list(clusters)
    samples: dict = {n: {p: [] for p in policies} for n in names if n != baseline}
    # Resample the same work families for both systems and both readings.
    for _ in range(repetitions):
        draw = Counter(rng.choices(families, k=len(families)))
        for p in policies:
            scores = {}
            for n in names:
                counts = clusters[n][p]
                tp, fp, fn = (
                    sum(counts[f][key] * m for f, m in draw.items())
                    for key in ("tp", "fp", "fn")
                )
                scores[n] = ratio(2 * tp, 2 * tp + fp + fn)
            for n in samples:
                if scores[n] is not None and scores[baseline] is not None:
                    samples[n][p].append(scores[n] - scores[baseline])
    result: dict = {}
    for n, values in samples.items():
        result[n] = {}
        for p, v in values.items():
            v.sort()
            observed = [
                f1(sum(clusters[name][p].values(), Counter())) for name in (n, baseline)
            ]
            result[n][p] = {
                "difference": observed[0] - observed[1]
                if None not in observed
                else None,
                "valid_draws": len(v),
                "draws": repetitions,
                "percentile95": [v[int((len(v) - 1) * q)] for q in (0.025, 0.975)]
                if len(v) == repetitions
                else None,
            }
    return result


def fraction(pair):
    return f"{pair[0]}/{pair[1]}" if pair[1] else "—"


def markdown(report):
    lines = [
        "# Boundary agreement",
        "",
        "Each panel uses passages aligned by every listed system and positions resolved under every selected reading.",
        "Fractions show events / eligible positions. A dash marks an undefined result.",
        "",
    ]
    for arm, panel in report["arms"].items():
        lines += [
            f"## {arm}",
            "",
            (
                f"{panel['qualified_common_sites']:,} qualified positions in {panel['common_sites']:,} listed positions "
                f"on {panel['common_passages']} commonly aligned passages ({panel['common_families']} work families)."
            ),
            "",
        ]
        policies = report["policies"]
        headers = ["Configuration", "Aligned / drawn", *(p + " F1" for p in policies)]
        if policies == ["keep", "split"]:
            headers += [
                "Cuts at keep-join / split-cut sites",
                "Extra cuts at attached reports (keep)",
            ]
        lines += ["| " + " | ".join(headers) + " |", "|" + "---|" * len(headers)]
        for name, row in panel["systems"].items():
            cells = [name, fraction([panel["aligned"][name], panel["passages"]])]
            for policy in policies:
                value = row["policies"][policy]["f1"]
                cells.append("—" if value is None else f"{value:.3f}")
            if policies == ["keep", "split"]:
                c = row["policies"]["keep"]["phenomena"]["attached-report"]
                cells += [
                    fraction(row["split_preference"]),
                    fraction([c["fp"], c["fp"] + c["tn"]]),
                ]
            lines.append("| " + " | ".join(cells) + " |")
        lines.append("")
        for pair, value in panel["mode_pairs"].items():
            lines += [
                (
                    f"{pair} reproduced both requested decisions at {fraction(value['both_requested'])} "
                    f"policy-disagreement sites and changed output at {fraction(value['changed_on_stable'])} "
                    "policy-agreement sites."
                ),
                "",
            ]
    return "\n".join(lines)


def plot(arms, policies, path):
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    import numpy as np
    from matplotlib.backends.backend_pdf import PdfPages

    with PdfPages(path) as pdf:
        for arm, panel in arms.items():
            for policy in policies:
                systems = panel["systems"]
                names = list(systems)
                tags = sorted(systems[names[0]]["policies"][policy]["phenomena"])
                fig, axes = plt.subplots(
                    1,
                    2,
                    figsize=(max(8, len(tags) * 2.7), max(3, 0.35 * len(names) + 2.4)),
                    layout="constrained",
                    squeeze=False,
                )
                for ax, key, other, title in zip(
                    axes[0],
                    ("fn", "fp"),
                    ("tp", "tn"),
                    ("Missed cuts", "Extra cuts"),
                    strict=True,
                ):
                    cells = [
                        [r["policies"][policy]["phenomena"][t] for t in tags]
                        for r in systems.values()
                    ]
                    rates = [
                        [
                            c[key] / (c[key] + c[other])
                            if c[key] + c[other]
                            else np.nan
                            for c in row
                        ]
                        for row in cells
                    ]
                    ax.imshow(rates, vmin=0, vmax=1, cmap="Blues", aspect="auto")
                    ax.set(
                        xticks=range(len(tags)),
                        xticklabels=tags,
                        yticks=range(len(names)),
                        yticklabels=names,
                        title=title,
                    )
                    ax.tick_params(axis="x", labelrotation=30)
                    for i, row in enumerate(cells):
                        for j, c in enumerate(row):
                            ax.text(
                                j,
                                i,
                                fraction([c[key], c[key] + c[other]]),
                                ha="center",
                                va="center",
                                color="white" if rates[i][j] > 0.55 else "black",
                            )
                fig.suptitle(f"{arm} · {policy}")
                pdf.savefig(fig)
                plt.close(fig)


def main():
    parser = argparse.ArgumentParser(
        description=__doc__,
        epilog="Reference rows use group, char (exclusive core character offset), nullable Boolean readings, "
        "and optional phenomena tags. A prediction file maps system → passage group → sorted cuts "
        "or null for alignment failure. Use one edition and one split per invocation.",
    )
    parser.add_argument(
        "passages",
        type=Path,
        help="JSON array with group, arm, core and optional left, right, family",
    )
    parser.add_argument(
        "references",
        type=Path,
        nargs="?",
        help="reference JSON (omit for a Soranoha policy Parquet file)",
    )
    parser.add_argument(
        "--predictions",
        action="append",
        type=Path,
        default=[],
        help="frozen JSON, repeatable",
    )
    parser.add_argument(
        "--run",
        nargs="+",
        default=[],
        choices=RUST + PARAGRAPH + NODE + EXTERNAL + ("sat-3l-sm", "kuzukiri"),
    )
    parser.add_argument(
        "--manifest",
        type=Path,
        help="frozen metadata with a systems object keyed by configuration",
    )
    parser.add_argument(
        "--rust-worker",
        type=Path,
        default=Path("target/release/examples/benchmark_spans"),
    )
    parser.add_argument("--sat-dir", type=Path)
    parser.add_argument(
        "--mode-pair", action="append", nargs=2, default=[], metavar=("KEEP", "SPLIT")
    )
    parser.add_argument(
        "--baseline",
        help="reference configuration for paired family-bootstrap F1 differences",
    )
    parser.add_argument("--bootstrap", type=int, default=2000)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument(
        "--reading",
        choices=("outer", "quoted", "paragraph"),
        help="single focal reading; also accepts the Soranoha positions JSON directly",
    )
    parser.add_argument(
        "--figure",
        action="store_true",
        help="write a PDF of diagnostic panels (requires matplotlib)",
    )
    parser.add_argument("--out", type=Path, required=True, help="new output directory")
    args = parser.parse_args()
    if not args.predictions and not args.run:
        parser.error("supply --predictions or --run")
    if args.reading and args.mode_pair:
        parser.error("--mode-pair requires the paired keep and split references")
    if any((n in PARAGRAPH) != (args.reading == "paragraph") for n in args.run):
        parser.error(
            "paragraph configurations require --reading paragraph and vice versa"
        )
    if "sat-3l-sm" in args.run and args.sat_dir is None:
        parser.error("--sat-dir is required for sat-3l-sm")
    if args.bootstrap <= 0:
        parser.error("--bootstrap must be positive")
    if args.out.exists():
        parser.error("--out must be a new directory")
    docs, refs = load_inputs(args.passages, args.references, args.reading)
    policies = [args.reading] if args.reading else ["keep", "split"]
    validate(docs, refs, policies)
    inputs = {
        str(p): digest(p)
        for p in [args.passages, args.references, *args.predictions]
        if p is not None
    }
    if args.manifest:
        inputs[str(args.manifest)] = digest(args.manifest)
    predictions: dict = {}
    for path in args.predictions:
        frozen = read(path)
        if predictions.keys() & frozen.keys():
            parser.error("duplicate frozen configuration")
        predictions.update(frozen)
    names = list(predictions) + args.run
    if not names or len(set(names)) != len(names):
        parser.error("empty or repeated configuration")
    if args.baseline and args.baseline not in names:
        parser.error("baseline is absent from roster")
    if any(k not in names or s not in names or k == s for k, s in args.mode_pair):
        parser.error("mode pair requires two distinct roster entries")
    metadata = {}
    if args.manifest:
        roster = read(args.manifest)["systems"]
        metadata = {n: roster[n] for n in predictions}
    errors = {}
    for name in args.run:
        predictions[name], metadata[name], errors[name] = predict(name, docs, args)
    arms = summarize(
        docs,
        refs,
        predictions,
        policies,
        args.mode_pair,
        args.baseline,
        args.bootstrap,
        args.seed,
    )
    report = {
        "policies": policies,
        "inputs_sha256": inputs,
        "metadata": metadata,
        "baseline": args.baseline,
        "bootstrap": args.bootstrap,
        "seed": args.seed,
        "alignment_errors": errors,
        "arms": arms,
    }
    import tempfile

    args.out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.out.parent) as tmp:
        dest = Path(tmp) / "release"
        dest.mkdir()
        write(dest / "predictions.json", predictions)
        report["predictions_sha256"] = digest(dest / "predictions.json")
        report["scorer_sha256"] = digest(Path(__file__))
        write(dest / "scores.json", report)
        (dest / "results.md").write_text(markdown(report))
        if args.figure:
            plot(arms, policies, dest / "diagnostics.pdf")
        dest.rename(args.out)


if __name__ == "__main__":
    main()
