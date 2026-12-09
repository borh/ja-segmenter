import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import benchmark_policies as bench


class PolicyBenchmark(unittest.TestCase):
    def test_common_support_controls_scores_mode_changes_and_denominators(self):
        docs = [
            {"group": g, "arm": "ordinary", "core": "甲！乙」\n丙丁", "family": f}
            for g, f in zip("abc", ["same", "same", "missing"], strict=True)
        ]
        refs = [
            {"group": g, "char": i, "keep": k, "split": s, "phenomena": tags}
            for g in "abc"
            for i, k, s, tags in [
                (1, True, True, []),
                (2, False, True, []),
                (3, None, False, []),
                (4, False, False, ["attached-report"]),
            ]
        ]
        pred = {
            "fixed": {key: [1] for key in "abc"},
            "split": {"a": [1, 2, 3, 4], "b": [1, 2], "c": None},
        }
        arm = bench.summarize(
            docs, refs, pred, ["keep", "split"], [("fixed", "split")], "fixed", 20, 0
        )["ordinary"]
        self.assertEqual(
            (
                arm["common_sites"],
                arm["qualified_common_sites"],
                arm["common_families"],
            ),
            (8, 6, 1),
        )
        self.assertEqual(arm["aligned"], {"fixed": 3, "split": 2})
        self.assertEqual(
            arm["mode_pairs"]["fixed / split"],
            {"both_requested": [2, 2], "changed_on_stable": [1, 4]},
        )
        row = arm["systems"]["split"]
        self.assertEqual(row["split_preference"], [2, 2])
        keep = row["policies"]["keep"]
        self.assertEqual((keep["tp"], keep["fp"], keep["fn"]), (2, 3, 0))
        for tag in ("attached-report", "before-line-break", "after-closing-quote"):
            self.assertEqual(keep["phenomena"][tag]["fp"], 1)
        self.assertEqual(arm["paired_f1_differences"], {})

    def test_unordered_byte_offsets_and_line_break_in_right_context(self):
        docs = [
            {
                "group": "a",
                "arm": "x",
                "core": "甲𠮷乙",
                "byte": 11,
                "right": "　\r\n次",
            }
        ]
        refs = [
            {"group": "a", "char": i, "keep": True, **offset}
            for i, offset in [(3, {"byte": 21}), (2, {}), (1, {"byte": 14})]
        ]
        pred = {"tool": {"a": [3]}}

        def scores():
            return bench.summarize(docs, refs, pred, ["keep"], [], None, 0, 0)

        tags = scores()["x"]["systems"]["tool"]["policies"]["keep"]["phenomena"]
        self.assertEqual(tags["before-line-break"]["tp"], 1)
        refs[0]["byte"] = 20
        with self.assertRaisesRegex(ValueError, "byte offset differs at a/3"):
            scores()

    def test_focal_gap_after_crlf_maps_to_preceding_nonspace_character(self):
        row = {
            "group": "work",
            "layer": "outer",
            "arm": "ordinary",
            "text": "𠮷\r\n甲",
            "core": [100, 109],
            "window_start": 100,
            "gap_bytes": [106, 106],
            "left": "",
            "right": "",
            "source_eligible": True,
            "reference": "ends",
        }
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "positions.json"
            path.write_text(json.dumps([row]))
            docs, refs = bench.load_inputs(path, None, "outer")
        bench.validate(docs, refs, ["outer"])
        self.assertEqual(
            (refs[0]["char"], refs[0]["byte"], refs[0]["outer"]), (1, 104, True)
        )

    def test_rejects_duplicate_or_noncanonical_offsets_and_invalid_labels(self):
        doc = {"group": "a", "core": "甲\r\n乙", "arm": "x"}
        ref = {"group": "a", "char": 1, "keep": False, "split": True}
        for bad in (dict(ref, char=2), dict(ref, char=4), dict(ref, split=1)):
            with self.assertRaises(ValueError):
                bench.validate([doc], [bad], ["keep", "split"])
        with self.assertRaises(ValueError):
            bench.validate([doc], [ref, ref], ["keep", "split"])
        groups = bench.validate([doc], [ref], ["keep", "split"])
        for bad_pred in ({}, {"a": [2]}, {"a": [1, 1]}, {"a": [True]}):
            with self.assertRaises(ValueError):
                bench.validate_predictions({"tool": bad_pred}, groups)

    def test_cli_reads_frozen_paragraph_offsets_and_bootstraps_paired_families(self):
        docs = [{"group": g, "arm": "x", "core": "甲乙", "right": "丙"} for g in "abc"]
        refs = [{"group": g, "char": 2, "paragraph": True} for g in "abc"]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = []
            for i, data in enumerate(
                [
                    docs,
                    refs,
                    {
                        "cuts": {key: [2] for key in "abc"},
                        "joins": {key: [] for key in "abc"},
                    },
                ]
            ):
                path = root / f"{i}.json"
                path.write_text(json.dumps(data))
                files.append(path)
            out = root / "report"
            subprocess.run(
                [
                    sys.executable,
                    bench.__file__,
                    *files[:2],
                    "--predictions",
                    files[2],
                    "--reading",
                    "paragraph",
                    "--baseline",
                    "joins",
                    "--bootstrap",
                    "20",
                    "--out",
                    out,
                ],
                check=True,
            )
            scores = bench.read(out / "scores.json")["arms"]["x"]
            interval = scores["paired_f1_differences"]["cuts"]["paragraph"]
            self.assertEqual(interval["percentile95"], [1, 1])
            self.assertEqual(interval["difference"], 1)
            self.assertIn("paragraph F1", (out / "results.md").read_text())


if __name__ == "__main__":
    unittest.main()
