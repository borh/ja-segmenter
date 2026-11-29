import hashlib
import json
import re
import subprocess
import tempfile
from pathlib import Path
from statistics import median


def boundaries(parts):
    # Compare cuts in the non-whitespace character stream so trimming is neutral.
    parts = ["".join(part.split()) for part in parts]
    position = 0
    cuts = set()
    for part in filter(None, parts):
        position += len(part)
        cuts.add(position)
    cuts.discard(position)
    return "".join(parts), cuts


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def read_records(path, split, policy):
    with path.open(encoding="utf8") as stream:
        return validate_records(map(json.loads, stream), split, policy)


def validate_records(rows, split, policy, reference_keys=None):
    records = []
    seen_ids = set()
    partitions: dict[tuple[str, str], str] = {}
    for n, row in enumerate(rows, 1):
        for key in ("id", "group", "source", "input"):
            if not isinstance(row.get(key), str) or not row[key].strip():
                raise ValueError(f"row {n}: missing {key}")
        if row["id"] in seen_ids or row["split"] not in ("train", "dev", "test"):
            raise ValueError(f"row {n}: duplicate ID or unknown split")
        seen_ids.add(row["id"])
        for identity in (("group", row["group"]), ("text", "".join(row["input"].split()))):
            if partitions.setdefault(identity, row["split"]) != row["split"]:
                raise ValueError(f"row {n}: group or text crosses splits")
        refs = row["references"]
        if not isinstance(refs, dict) or (reference_keys is not None and refs.keys() - set(reference_keys)):
            raise ValueError(f"row {n}: invalid reference policies")
        for parts in refs.values():
            if (not isinstance(parts, list) or not parts
                    or any(not isinstance(s, str) or not s.strip() for s in parts)
                    or "".join(parts) != row["input"]):
                raise ValueError(f"row {n}: references must partition the original input exactly")
        if row["split"] == split:
            records.append(row)
    if not any(policy in row["references"] for row in records):
        raise ValueError(f"no {split} references for {policy}")
    return records


def bunkai_spans(segment, text):
    if "▁" in text:
        raise ValueError("literal U+2581 collides with Bunkai's line-break marker")
    units = re.findall(r"\r\n|[\s\S]", text)
    encoded = "".join("▁" if unit in ("\r", "\n", "\r\n") else unit for unit in units)
    cursor = original = 0
    for part in segment(encoded):
        if not part or not encoded.startswith(part, cursor):
            raise ValueError("Bunkai output changed source text")
        end = original + sum(map(len, units[cursor:cursor + len(part)]))
        yield original, end
        original = end
        cursor += len(part)
    if cursor != len(encoded):
        raise ValueError("incomplete Bunkai output")


def project(text, spans):
    offsets = [0]
    for char in text:
        offsets.append(offsets[-1] + len(char.encode()))
    raw = []
    parts = []
    cursor = 0
    for start, end in spans:
        if not cursor <= start < end <= len(text) or text[cursor:start].strip():
            raise ValueError("invalid span order or missing source text")
        raw.append((offsets[start], offsets[end]))
        parts.append(text[start:end])
        cursor = end
    if text[cursor:].strip():
        raise ValueError("missing sentence at end of passage")
    return raw, boundaries(parts)[1]


def measure_memory(command, *, input=None, stdin=None, stdout=None):
    """Measure median Linux peak RSS over three fresh processes, outside timed rounds."""
    with tempfile.TemporaryDirectory() as directory:
        report = Path(directory) / "peak-rss"
        samples = []
        for _ in range(3):
            if stdin is not None:
                stdin.seek(0)
            if stdout is not None:
                stdout.seek(0)
                stdout.truncate()
            subprocess.run(["time", "-f", "%M", "-o", report, "--", *command], check=True,
                           input=input, stdin=stdin, stdout=subprocess.DEVNULL if stdout is None else stdout)
            samples.append(int(report.read_text().strip()))
    return {"peak_rss_kib": median(samples), "peak_rss_samples_kib": samples}
