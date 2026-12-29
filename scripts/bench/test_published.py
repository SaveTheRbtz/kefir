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
                               allow_accounting_changes=changes, arena_514=enabled)
        child = SimpleNamespace(returncode=code, stdout=json.dumps(actual or self.report), stderr=b"")
        with patch.object(arena.subprocess, "run", return_value=child) as launch:
            row = arena.check(self.case, self.ref, args, [], 0)
            return row, launch.call_args.args[0]

    def test_suite_has_one_exit_and_one_report_per_export(self):
        args = SimpleNamespace(checker="kefir", exports=Path("."), proof_threads=None, jobs=None,
                               allow_accounting_changes=True, arena_514=True, system_events="", allocator_env=[])
        cases = [self.case, dict(self.case, name="yes", outcome="accept")]
        yes = dict(self.report, outcome="accept", code="checked")
        refs = dict(negative=self.ref, yes=dict(stdout=json.dumps(yes), exit_code=0))
        reports = [json.dumps(dict(r, resource_profile=arena.INTEL_PROFILE)) for r in [self.report, yes]]
        child = SimpleNamespace(returncode=1, stdout="\n".join(reports), stderr=b"")
        with patch.object(arena.subprocess, "run", return_value=child) as launch:
            result = arena.measure(args, cases, refs, [], "bin", {"meta": {"git_revision": arena.ARENA_514}})
            self.assertEqual(launch.call_count, 1)
            self.assertEqual(launch.call_args.args[0][-3:], ["--", "negative.ndjson", "yes.ndjson"])
            self.assertEqual(result["jobs"], 1)
            self.assertEqual(result["process"]["process_exit"], 1)
            self.assertTrue(all("exit_code" not in r for r in result["results"]))
            self.assertEqual([r["outcome"] for r in result["results"]], ["input_error", "accept"])
            from variation import summarize
            self.assertEqual(summarize([[result]], repeated=True)["by_case"], {})
            for lines in (reports[:1], reports + reports, reports[::-1]):
                child.stdout = "\n".join(lines)
                with self.assertRaises(ValueError):
                    arena.invoke(cases, refs, args, [], 0)

    def test_exit_one_is_required_even_for_malformed_literals(self):
        row, command = self.request()
        self.assertIn("--memory=49152", command)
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
        self.assertEqual(data["meta"]["git_revision"], arena.ARENA_514)
        guide = (path.parent.parent / "README.md").read_text(encoding="utf-8")
        self.assertIn(f"github.com/leanprover/lean-kernel-arena/tree/{arena.ARENA_514}", guide)
        cases, refs = arena.workload(data, arena_514=True)
        self.assertEqual(len(cases), 514)
        self.assertEqual(sum(r["exit_code"] == 1 for r in refs.values()), 241)
        self.assertEqual(sum(json.loads(r["stdout"])["outcome"] == "input_error"
                             for r in refs.values()), 16)
        for revision, (native, digest) in arena.PUBLICATIONS_514.items():
            data["meta"]["git_revision"] = revision
            data["checkers"][0]["rev"] = native
            if digest == arena.ORACLE_514:
                self.assertEqual(arena.workload(data, arena_514=True)[0], cases)
            else:
                # Even the matching native revision cannot authenticate a
                # different generation's reports with identical verdicts.
                with self.assertRaisesRegex(ValueError, "pinned"):
                    arena.workload(data, arena_514=True)
        data["meta"]["git_revision"] = arena.ARENA_514
        data["checkers"][0]["rev"] = arena.KEFIR_514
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
        self.assertEqual(len({r["run_id"] for r in runs}), 8)
        self.assertEqual(len({r["revision"] for r in runs}), 1)
        self.assertTrue(all(float(r["verification_s"]) > 0 for r in runs))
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


if __name__ == "__main__":
    unittest.main()
