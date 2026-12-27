"""Reference-policy tests. No checker or perf process is launched."""
from copy import deepcopy
import csv
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import arena


class Published(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.case = dict(name="negative", sha256="fixed", size=10, outcome="reject")
        cls.report = dict(build="b", specification="s", resource_profile=arena.PROFILE_514,
                          outcome="input_error", code="input.field", location=dict(record="2"),
                          accounting=dict(input_bytes="9", records="1", work_charged="18",
                                          peak_live_capacity_bytes="20"))
        cls.ref = dict(test="negative", checker="kefir", exit_code=1, stdout=json.dumps(cls.report))

    def request(self, *, actual=None, code=1, enabled=True, changes=True):
        args = SimpleNamespace(checker="kefir", exports=Path("."), proof_threads=8,
                               allow_accounting_changes=changes, arena_514=enabled, single_pass=False)
        child = SimpleNamespace(returncode=code, stdout=json.dumps(actual or self.report), stderr=b"")
        with patch.object(arena.subprocess, "run", return_value=child) as launch:
            row = arena.check(self.case, self.ref, args, [], 0)
            return row, launch.call_args.args[0]

    def test_exit_one_is_required_even_for_malformed_literals(self):
        row, command = self.request()
        self.assertIn("--reject-malformed-literals", command)
        self.assertEqual((row["exit_code"], row["outcome"]), (1, "input_error"))
        with self.assertRaisesRegex(ValueError, "exit 3"):
            self.request(code=3)
        row, command = self.request(enabled=False)
        self.assertNotIn("--reject-malformed-literals", command)
        self.assertNotIn("exit_code", row)

    def test_profile_change_needs_both_switches(self):
        actual = dict(self.report, resource_profile=arena.STANDARD_PROFILES[21])
        self.request(actual=actual)
        for enabled, changes in [(False, False), (False, True), (True, False)]:
            with self.assertRaisesRegex(ValueError, "report differs"):
                self.request(actual=actual, enabled=enabled, changes=changes)
        for delta in [
            dict(resource_profile=arena.STANDARD_PROFILES[17]),
            dict(resource_profile=arena.STANDARD_PROFILES[18]), dict(code="input.io"),
            dict(outcome="reject"), dict(location=dict(record="3")),
            dict(accounting=dict(actual["accounting"], records="2")),
            dict(accounting=dict(actual["accounting"], input_bytes="10")),
        ]:
            with self.subTest(delta=delta), self.assertRaisesRegex(ValueError, "report differs"):
                self.request(actual={**actual, **delta})

    def test_published_inventory_and_negative_outcomes(self):
        path = Path(arena.__file__).parent / "evidence/arena-514.json"
        data = json.loads(path.read_bytes())
        cases, refs = arena.workload(data, arena_514=True)
        self.assertEqual(len(cases), 514)
        self.assertEqual(sum(r["exit_code"] == 1 for r in refs.values()), 241)
        self.assertEqual(sum(json.loads(r["stdout"])["outcome"] == "input_error"
                             for r in refs.values()), 16)
        for revision in arena.PUBLICATIONS_514:
            data["meta"]["git_revision"] = revision
            self.assertEqual(arena.workload(data, arena_514=True)[0], cases)
        # A subset must not let a change to an unselected report slip past.
        refs["mathlib"]["exit_code"] = 2
        with self.assertRaisesRegex(ValueError, "pinned"):
            arena.workload(data, ["std"], arena_514=True)

    def test_cannot_select_past_an_unverified_reference(self):
        data = dict(meta=dict(git_revision=arena.ARENA_514), tests=[self.case],
                    results=[self.ref], checkers=[dict(name="kefir", rev=arena.KEFIR_514)])
        with self.assertRaisesRegex(ValueError, "requires --arena-514"):
            arena.workload(data)
        with self.assertRaisesRegex(ValueError, "pinned"):
            arena.workload(data, ["negative"], arena_514=True)
        dup = deepcopy(data)
        dup["results"].append(self.ref)
        with self.assertRaisesRegex(ValueError, "distinct input"):
            arena.workload(dup, arena_514=True)

    def test_comparison_preserves_native_reports_for_windows(self):
        actual = dict(self.report, resource_profile=arena.STANDARD_PROFILES[21])
        actual["accounting"] = dict(actual["accounting"], work_charged="19")
        saved = deepcopy(actual)
        changes = arena.compare_report("negative", actual, self.ref, published=True,
                                       allow_accounting_changes=True)
        self.assertEqual(changes, {"work_charged": ["18", "19"]})
        self.assertEqual(actual, saved)

    def test_intel_counters_add_up_over_the_same_514_exports(self):
        evidence = arena.PINNED_RESULTS.parent
        cases, refs = arena.workload(json.loads(arena.PINNED_RESULTS.read_bytes()), arena_514=True)
        with (evidence / "arena-514-intel-exports.csv").open(newline="") as f:
            exports = list(csv.DictReader(f))
        self.assertEqual(len(exports), len(cases))
        self.assertEqual({row["name"] for row in exports}, refs.keys())
        for row in exports:
            ref = refs[row["name"]]
            self.assertEqual(int(row["exit"]), ref["exit_code"])
            self.assertEqual(row["outcome"], json.loads(ref["stdout"])["outcome"])
        with (evidence / "arena-514-intel-runs.csv").open(newline="") as f:
            runs = list(csv.DictReader(f))
        self.assertEqual(len({r["binary_sha256"] for r in runs}), 1)
        with (evidence / "arena-514-intel-direct.csv").open(newline="") as f:
            direct = list(csv.DictReader(f))
        self.assertEqual(len(direct), 4)
        self.assertEqual(len({r["run_id"] for r in runs + direct}), 12)
        for row in direct:
            self.assertEqual(row["binary_sha256"], runs[0]["binary_sha256"])
            self.assertEqual(int(row["matched"]), len(cases))
            self.assertGreater(float(row["verification_s"]), 0)
        self.assertEqual([r["mode"] for r in runs].count("direct"), 4)
        self.assertEqual([r["mode"] for r in runs].count("pmu"), 4)
        for i, run in enumerate(runs, 1):
            self.assertEqual(int(run["trial"]), i)
            self.assertEqual(int(run["matched"]), len(cases))
            if run["mode"] == "pmu":
                self.assertGreaterEqual(float(run["min_coverage_pct"]), 95)
                self.assertEqual(sum(int(row[f"instructions_u_{i}"]) for row in exports),
                                 int(run["instructions_u"]))
            else:
                self.assertEqual(run["instructions_u"], "")

    def test_universe_walk_comparison(self):
        self.assert_arena_runs("universes", direct=True)

    def test_k_comparison(self):
        self.assert_arena_runs("k")

    def test_eta_comparison(self):
        self.assert_arena_runs("eta")

    def test_quotient_and_sequence_comparison(self):
        self.assert_arena_runs("quotient-sequences", arms="ABC", direct=True,
                               replay_cases=("cslib", "mathlib"))

    def assert_arena_runs(self, experiment, *, arms="AB", direct=False,
                          replay_cases=("std", "cslib", "mathlib")):
        def read(group):
            path = arena.PINNED_RESULTS.parent / f"arena-514-{experiment}-{group}.csv"
            with path.open(newline="") as f:
                return list(csv.DictReader(f))

        cases, refs = arena.workload(json.loads(arena.PINNED_RESULTS.read_bytes()), arena_514=True)
        exports = read("exports")
        self.assertEqual(len(exports), len(cases))
        self.assertEqual({r["name"] for r in exports}, refs.keys())
        if experiment == "universes":
            self.assertTrue(all(r["managed_A"] == r["managed_B"] for r in exports))
        else:
            # Independently instrumented graph attempts have to reproduce
            # the production accounting for that exact input and build.
            by_name = {r["name"]: r for r in exports}
            replays = read("replays")
            # In the three-build comparison only the quotient change
            # (A to B) had worker instrumentation.
            self.assertCountEqual([(r["name"], r["arm"]) for r in replays],
                                  [(name, arm) for name in replay_cases for arm in "AB"])
            for row in replays:
                item = by_name[row["name"]]
                self.assertEqual(int(row["attempts"]), int(row["completed"]) + int(row["replays"]))
                self.assertEqual(row["managed_bytes"], item["managed_" + row["arm"]])
                self.assertEqual(row["work"], item["work_" + row["arm"]])
        runs = read("runs")
        direct_runs = read("direct") if direct else []
        self.assertEqual([r["arm"] + r["pair"] for r in runs],
                         [arm + str(i) for i, order in enumerate((arms, arms[::-1], arms[::-1], arms), 1)
                          for arm in order])
        self.assertEqual(len(direct_runs), 4 if direct else 0)
        self.assertEqual(len({r["run_id"] for r in runs + direct_runs}), len(runs) + len(direct_runs))
        images = {r["arm"]: r["binary_sha256"] for r in runs}
        self.assertEqual(len(set(images.values())), len(arms))
        for row in runs + direct_runs:
            self.assertEqual(int(row["matched"]), len(cases))
            self.assertEqual(row["binary_sha256"], images[row.get("arm", arms[-1])])
        for row in direct_runs:
            self.assertGreater(float(row["verification_s"]), 0)
        stress = [r for r in exports if r["name"].startswith("perf/")]
        self.assertEqual(len(stress), 54)
        if experiment == "quotient-sequences":
            controls = read("controls")
            self.assertCountEqual([(r["name"], r["arm"], r["block"]) for r in controls],
                                  [(r["name"], arm, block) for r in stress
                                   for arm in "abcd" for block in ("1", "2")])
            traces = read("phases")
            self.assertCountEqual([r["arm"] for r in traces], ["A", "C"])
            for row in traces:
                self.assertEqual(row["binary_sha256"], images[row["arm"]])
                self.assertEqual(int(row["matched"]), len(cases))
                self.assertLess(float(row["team_start_s"]), float(row["team_end_s"]))
                self.assertLessEqual(float(row["team_end_s"]), float(row["elapsed_s"]))
                for event in ("instruction", "cycle"):
                    total = int(row[f"worker_{event}_samples"])
                    self.assertLessEqual(int(row[f"eval_new_{event}_samples"]), total)
        for row in runs:
            column = row["arm"] + row["pair"]
            self.assertGreaterEqual(float(row["min_coverage_pct"]), 95)
            self.assertEqual(sum(int(r[column]) for r in exports), int(row["user_ins"]))
            self.assertEqual(sum(int(r[column]) for r in stress), int(row["perf_user_ins"]))
            for name in ("mathlib", "cslib"):
                local = next(r for r in exports if r["name"] == name)
                self.assertEqual(row[name + "_user_ins"], local[column])
                self.assertEqual(row[name + "_managed_bytes"], local["managed_" + row["arm"]])
                self.assertEqual(row[name + "_work"], local["work_" + row["arm"]])


if __name__ == "__main__":
    unittest.main()
