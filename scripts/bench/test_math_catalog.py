"""Checks on the locally reproducible OpenAI challenge inventory."""
import json
from pathlib import Path
import unittest

from windows import math_cases


class MathInventory(unittest.TestCase):
    def setUp(self):
        self.directory = Path(__file__).parent / "windows"
        self.jobs = math_cases.names(self.directory / "jobs.csv")

    def test_solution_roots(self):
        self.assertEqual(len(self.jobs), 456)
        self.assertEqual(len({j["solution_module"] for j in self.jobs.values()}), 449)
        targets = [t for j in self.jobs.values() for t in j["targets"].split()]
        self.assertEqual((len(targets), len(set(targets))), (630, 629))
        self.assertIn("OAI.elementaryPositivityWitness", targets)
        self.assertEqual(self.jobs["HodgeConjectureCMAbelianVarieties"]["config"],
                         "ComparatorChallenges/HodgeConjectureCMAbelianVarieties/main.json")
        erh = self.jobs["ExtendedRiemannHypothesis"]
        self.assertEqual(erh["solution_module"], "OAI.NumberTheory.ExtendedRiemannHypothesis.FormalConjectures")
        self.assertEqual(erh["targets"].split(), [
            "OAI.NumberTheory.ExtendedRiemannHypothesis.riemannHypothesis",
            "OAI.NumberTheory.GRH.generalized_riemann_hypothesis",
            "OAI.NumberTheory.ERH.extended_riemann_hypothesis",
        ])

    def test_pair_order_is_stable_across_restarts_and_subsets(self):
        pair = ("current16", "original16")
        first = set()
        for name, job in self.jobs.items():
            major = name in math_cases.MAJOR
            orders = [math_cases.pair_order(job["config"], i, major=major) for i in range(4)]
            a, b = orders[:2]
            self.assertCountEqual(a, pair)
            self.assertEqual(orders, [a, a[::-1], a[::-1], a])
            self.assertEqual(b, math_cases.pair_order(job["config"], 5, major=major))
            if major:
                self.assertEqual(a, pair)
            else:
                first.add(a[0])
        self.assertEqual(first, set(pair))

    def test_prepared_solutions(self):
        pinned = json.loads((self.directory / "published.json").read_bytes())
        self.assertEqual(len(pinned), 27)
        self.assertEqual(len({p["sha256"] for p in pinned.values()}), len(pinned))
        self.assertTrue(math_cases.MAJOR.keys() <= pinned.keys() <= self.jobs.keys())
        for name, spec in pinned.items():
            with self.subTest(name=name):
                self.assertRegex(spec["sha256"], r"^[0-9a-f]{64}$")
                self.assertGreater(spec["compressed_bytes"], 0)
                self.assertTrue(spec["url"].startswith("https://math.mit.edu/~drew/"))
                self.assertTrue(spec["url"].endswith("/" + name + ".solution.ndjson.zst"))


class MathResults(unittest.TestCase):
    def setUp(self):
        import zen3
        from test_zen3 import fixture

        self.zen3 = zen3
        folder = Path(__file__).parent / "windows"
        self.published = json.loads((folder / "published.json").read_bytes())
        self.jobs = math_cases.names(folder / "jobs.csv")
        self.data = fixture("ns")
        self.data.update(corpus=math_cases.REVISION, inputs={}, bytes={})
        self.trial = self.data["trials"].pop()
        self.data["images"]["B"] = dict(self.data["images"]["A"], revision=self.data["current"],
                                        features=["short-graph-hash", "large-graph-cache"])

    def add(self, name, block, arm, wall, outcome="accept"):
        digest = self.data["inputs"][name] = self.published[name]["sha256"]
        size = self.data["bytes"][name] = 200
        opts = self.trial["options"] + (["--single-pass"] if arm == "B" else [])
        report = dict(outcome=outcome, code="checked" if outcome == "accept" else "resource.storage",
                      accounting={"input_bytes": str(size)}, checked_declarations="7")
        self.data["trials"].append(dict(
            self.trial, task=name, config=self.jobs[name]["config"], input=digest, size=size,
            corpus=math_cases.REVISION, revision=self.data["images"][arm]["revision"], binary=arm,
            block=block, seconds=wall, matched=1, outcomes={outcome: 1}, options=opts, report=report))

    def test_count_matched_exports_once_per_pass(self):
        for name, wall in (("ExtendedRiemannHypothesis", 30), ("HeckeArtin", 10), ("ZagierMZV", 20)):
            for arm in "AB":
                self.add(name, 0, arm, wall)
        for arm in "AB":
            self.add("ExtendedRiemannHypothesis", 1, arm, 60)
        self.add("HeckeArtin", 1, "A", 15)
        self.add("FourExponentials", 0, "A", 400)
        self.add("SharpHigherABC", 0, "A", 1, "decline")
        self.add("SharpHigherABC", 0, "B", 3)
        row, note = self.zen3.math_summary(self.data)
        self.assertIn("3/4 accepted by both | 1 | 60.0", row.details())
        self.assertIn("**60.0** (0%)", row.summary())
        self.assertIn("4 of 456", note)
        self.assertIn("time is the total", note)
        for key in ("instructions", "peak", "median"):
            self.assertEqual(row.runs[0][key], self.trial[key])
        self.add("HeckeArtin", 1, "B", 15)
        for arm in "AB":
            self.add("ZagierMZV", 1, arm, 15)
        row, _ = self.zen3.math_summary(self.data)
        self.assertEqual([r["seconds"] for r in row.runs], [60, 90])
        self.assertIn("3/4 accepted by both | 2 | 75.0 ±", row.details())

    def test_time_delta_compares_complete_pass_totals(self):
        for name, baseline, current in (("HeckeArtin", 90, 40), ("ZagierMZV", 10, 10)):
            self.add(name, 0, "A", baseline)
            self.add(name, 0, "B", current)
        row, _ = self.zen3.math_summary(self.data)
        self.assertIn("**50.0** (−50%)", row.summary())

    def test_one_openai_row_in_each_table(self):
        from test_zen3 import fixture
        for name in math_cases.MAJOR:
            for arm in "AB":
                self.add(name, 0, arm, 30)
        summary, details = self.zen3.render(fixture(), self.data).split("<details>")
        for table in (summary, details):
            self.assertEqual(table.count("| [openai/math]"), 1)
            for label in (*math_cases.MAJOR.values(), "Other math"):
                self.assertNotIn(f"| {label} |", table)
        self.assertIn("3/3 accepted by both", details)

    def test_unpaired_export_remains_pending(self):
        self.add("HeckeArtin", 0, "A", 10)
        row, note = self.zen3.math_summary(self.data)
        self.assertIn("0 of 456", note)
        self.assertIn("| pending | —", row.summary())

    def test_source_progress_counts_each_compiled_root_once(self):
        for arm in "AB":
            self.add("HeckeArtin", 0, arm, 10)
        self.assertIn("0/449 solution modules", self.zen3.source_progress(self.data))
        source = dict(math=math_cases.REVISION, mathlib=math_cases.MATHLIB,
                      lean=math_cases.LEAN, lean4export=math_cases.EXPORTER,
                      full=True, config_sha256="a"*64, exporter_sha256="b"*64)
        jobs = self.jobs | math_cases.library_jobs()
        receipts = self.data["source_builds"] = {
            name: dict(module=jobs[name]["solution_module"], config=jobs[name]["config"],
                       build=source, olean_sha256="e"*64)
            for name in ("HeckeArtin", "library-001")
        }
        self.assertIn("1/449 solution modules and 1/512 additional library roots",
                      self.zen3.source_progress(self.data))
        self.assertEqual(self.zen3.math_summary(self.data)[0].runs[0]["seconds"], 10)
        receipts["library-001"]["module"] = receipts["HeckeArtin"]["module"]
        with self.assertRaisesRegex(ValueError, "Unrelated build"):
            self.zen3.source_progress(self.data)

    def test_failed_baseline_has_no_delta(self):
        self.add("ExtendedRiemannHypothesis", 0, "A", 3, "decline")
        self.add("ExtendedRiemannHypothesis", 0, "B", 9)
        summary = self.zen3.math_summary(self.data)[0].summary()
        self.assertIn("0/1 accepted by both | —", summary)
        self.assertNotIn("%", summary)

    def test_reject_changed_input_or_different_checks(self):
        from copy import deepcopy
        name = "ExtendedRiemannHypothesis"
        for arm in "AB":
            self.add(name, 0, arm, 20)
        for change in ({"size": 201}, {"corpus": "wrong"}, {"config": self.jobs["Schanuel"]["config"]},
                       {"report": dict(self.data["trials"][0]["report"], checked_declarations="6")}):
            data = deepcopy(self.data)
            data["trials"][-1].update(change)
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.zen3.math_summary(data)
        self.data["inputs"][name] = "a" * 64
        for r in self.data["trials"]:
            r["input"] = "a" * 64
        with self.assertRaisesRegex(ValueError, "published solution"):
            self.zen3.math_summary(self.data)

    def test_generated_export_requires_matching_provenance(self):
        name = next(n for n in self.jobs if n not in self.published)
        self.published[name] = {"sha256": "d" * 64}  # fixture input
        source = dict(math=math_cases.REVISION, mathlib=math_cases.MATHLIB,
                      lean=math_cases.LEAN, lean4export=math_cases.EXPORTER,
                      full=False, config_sha256="a"*64, exporter_sha256="b"*64)
        for arm in "AB":
            self.add(name, 0, arm, 20)
            self.data["trials"][-1]["export"] = source.copy()
        self.assertIn("1/1 accepted", self.zen3.math_summary(self.data)[0].details())
        self.assertIn("1/449 solution modules", self.zen3.source_progress(self.data))
        for change in (None, dict(source, mathlib="c"*40), dict(source, full=1),
                       dict(source, config_sha256="a"), dict(source, exporter_sha256="d"*64)):
            self.data["trials"][-1]["export"] = change
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.zen3.math_summary(self.data)
