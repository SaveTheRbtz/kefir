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

    def test_lambda_and_recursor_comparisons(self):
        first = self.assert_arena_runs("lambda", arms="ABC")
        second = self.assert_arena_runs("proof-majors", direct=True)
        counted = self.assert_arena_runs("natural-count")
        bounded = self.assert_arena_runs("natural-window", direct=True)
        descent = self.assert_arena_runs("natural-descent", direct=True)
        self.assertEqual(first["C"], second["A"])
        self.assertEqual(second["B"], counted["A"])
        self.assertEqual(second["B"], bounded["A"])
        self.assertEqual(bounded["B"], descent["A"])
        appended = self.assert_arena_runs("graph-appends", direct=True)
        self.assertEqual(descent["B"], appended["A"])
        equations = self.assert_arena_runs("equation-retry", direct=True)
        self.assertEqual(appended["B"], equations["A"])
        masks = self.assert_arena_runs("binding-filter", direct=True)
        self.assertEqual(equations["B"], masks["A"])
        trained = self.assert_arena_runs("binding-filter-retrain", pairs=2)
        self.assertEqual(masks["B"], trained["A"])
        dense = self.assert_arena_runs("dense-reader")
        self.assertEqual(masks["B"], dense["A"])
        demand = self.assert_arena_runs("typed-arguments", direct=True)
        self.assertEqual(dense["B"], demand["A"])
        pairs = self.assert_arena_runs("binder-pairs", direct=True)
        self.assertEqual(demand["B"], pairs["A"])
        cases = ("std", "cslib", "mathlib", "con-leche")
        classified = self.assert_arena_runs("data-results", direct=True, replay_cases=cases)
        self.assertEqual(pairs["B"], classified["A"])
        maxima = self.assert_arena_runs("maxima", arms="ABC", direct=True)
        self.assertEqual(classified["B"], maxima["A"])
        fields = self.assert_arena_runs("fields", arms="ABC", direct=True)
        self.assertEqual(maxima["C"], fields["A"])
        supports = self.assert_arena_runs("supports", direct=True)
        self.assertEqual(fields["C"], supports["A"])
        traversal = self.assert_arena_runs("traversal", arms="ABC", order="ACB", direct=True)
        self.assertEqual(supports["B"], traversal["A"])
        control = self.assert_arena_runs("display-order")
        display = self.assert_arena_runs("display")
        self.assertEqual(traversal["C"], control["A"])
        self.assertEqual(traversal["C"], display["A"])
        formals = self.assert_arena_runs("formals", direct=True)
        self.assertEqual(display["B"], formals["A"])

    def assert_display_screens(self, read, runs):
        screens = read("screens")
        programs = {}
        for t in screens:
            if t["arm"] == "baseline":
                self.assertEqual(t["build_inputs_sha256"], runs[0]["build_inputs_sha256"])
            self.assertGreaterEqual(float(t["min_coverage_pct"]), 95)
            self.assertEqual(programs.setdefault(t["arm"], t["binary_sha256"]), t["binary_sha256"])
        for experiment, case in {(t["experiment"], t["case"]) for t in screens}:
            group = [r for r in screens if (r["experiment"], r["case"]) == (experiment, case)]
            first = [t["arm"] for t in group if t["pair"] == "1"]
            self.assertGreater(len(first), 1)
            self.assertEqual(first[0], "baseline")
            self.assertEqual([r["arm"] for r in group], first + first[::-1])
        generated = read("synthetic")
        self.assertEqual(len({r["input_sha256"] for r in generated}), 5)
        for r in generated:
            self.assertEqual(r["binary_sha256"], programs[r["arm"]])
            self.assertGreaterEqual(float(r["min_coverage_pct"]), 95)
        self.assertCountEqual([(r["case"], r["pair"], r["arm"]) for r in generated],
                              [(k, p, a) for k in {r["case"] for r in generated}
                               for p in "1234" for a in ("baseline", "source", "prefix")])
        checks = read("fixtures")
        self.assertEqual(len({t["input_sha256"] for t in checks}), 64)
        for t in checks:
            self.assertEqual(t["outcome"] == "accept", t["mutation"] == "none")

    def assert_support_rebuilds(self, read, runs, images, cases):
        rebuilds = read("rebuilds")
        self.assertEqual([(r["pair"], r["arm"]) for r in rebuilds],
                         [("1", "A"), ("1", "B"), ("2", "B"), ("2", "A")])
        for arm in "AB":
            sources = {r["build_inputs_sha256"] for r in runs + rebuilds if r["arm"] == arm}
            self.assertEqual(len(sources), 1)
            self.assertEqual(len({r["binary_sha256"] for r in rebuilds if r["arm"] == arm}), 1)
        for key in ("training_sha256", "invalid_sha256"):
            self.assertEqual(len({r[key] for r in rebuilds}), 1)
        for r in rebuilds:
            for key in ("training_sha256", "invalid_sha256", "merged_sha256"):
                self.assertRegex(r[key], r"^[a-f0-9]{64}$")
            self.assertEqual(int(r["matched"]), len(cases))
            self.assertGreaterEqual(float(r["min_coverage_pct"]), 95)
            same = r["binary_sha256"] == images[r["arm"]]
            self.assertEqual(same, r["arm"] == "B")
            self.assertEqual(int(r["changed_text_bytes"]) == 0,
                             r["initial_text_sha256"] == r["rebuilt_text_sha256"])
            self.assertEqual(int(r["changed_text_bytes"]) == 0, same)
            for name in ("mathlib", "cslib"):
                for k in ("work", "managed_bytes"):
                    key = "work_" if k == "work" else "managed_"
                    self.assertEqual(r[name + "_" + k], cases[name][key + r["arm"]])
            total = int(r["mathlib_user_ins"]) + int(r["cslib_user_ins"]) + int(r["other_user_ins"])
            self.assertEqual(total, int(r["user_ins"]))

    def assert_worker_overlap(self, read, previous):
        with (arena.PINNED_RESULTS.parent / f"arena-514-{previous}-phases.csv").open(newline="") as f:
            prior, = csv.DictReader(f)
        current, = read("phases")
        ready = read("ready")
        self.assertCountEqual([(r["run_id"], r["phase"]) for r in ready],
                              [(p["run_id"], phase) for p in (prior, current) for phase in ("overlap", "tail")])
        for p in (prior, current):
            rows = [r for r in ready if r["run_id"] == p["run_id"]]
            seconds = sum(float(p[f"worker_{i}_ready_s"]) for i in range(8))
            self.assertAlmostEqual(sum(float(r["ready_s"]) for r in rows), seconds, places=5)
            self.assertAlmostEqual(sum(float(r["cpu_s"]) for r in rows), float(p["team_cpu_s"]), places=5)
            for r in rows:
                total = sum(float(r[k]) for k in ("full_s", "uncertain_s", "partial_s"))
                self.assertAlmostEqual(float(r["ready_s"]), total, places=5)
                self.assertLessEqual(float(r["team_present_s"]), 8 * float(r["elapsed_s"]) + 0.00001)
                if r["phase"] == "tail":
                    self.assertEqual(float(r["other_s"]), 0)

    def assert_support_controls(self, read, images, cases):
        trials = read("screens")
        arms = {
            "spine": ("standard", "right-to-left"),
            "shift": ("standard", "witness"),
            "source": ("standard", "eager", "demand"),
            "continued": ("standard", "eager", "signatures"),
            "prefix": ("standard", "extend"),
            "defer": ("standard", "cold"),
            "probe": ("standard", "probe"),
            "first": ("standard", "first"),
            "pair": ("standard", "program"),
            "groups": ("standard", "neighbors"),
            "children": ("neighbors", "prune"),
            "universe": ("standard", "ordered"),
        }
        self.assertCountEqual(
            [(r["experiment"], r["name"], r["arm"], r["pair"]) for r in trials],
            [(exp, name, arm, pair) for exp, variants in arms.items()
             for name in (("std", "cslib") if exp in ("groups", "universe") else ("std",))
             for arm in variants for pair in ("1", "2")])
        binaries = {}
        for r in trials:
            self.assertEqual(r["build"], "O2")
            self.assertGreaterEqual(float(r["min_coverage_pct"]), 95)
            binary = r["binary_sha256"]
            self.assertNotIn(binary, images.values())
            self.assertEqual(binaries.setdefault(r["arm"], binary), binary)
            if r["arm"] == "standard":
                self.assertEqual(r["work"], cases[r["name"]]["work_A"])
                self.assertEqual(r["managed_bytes"], cases[r["name"]]["managed_A"])
        counts = read("counts")
        self.assertCountEqual(
            [(r["name"], r["origin"], r["mask"]) for r in counts],
            [(name, origin, mask) for name in ("std", "cslib")
             for origin in ("source", "template") for mask in ("closed", "one", "other_open")])
        for r in counts:
            self.assertEqual(r["work"], cases[r["name"]]["work_A"])
            self.assertEqual(r["count_managed_bytes"], cases[r["name"]]["managed_A"])
            self.assertEqual(int(r["witness_managed_bytes"]), int(r["count_managed_bytes"]) + 192)
            self.assertNotEqual(r["count_binary"], r["witness_binary"])
            older = int(r["older"]) + int(r["protected_older"])
            self.assertEqual(older, sum(int(r[k]) for k in r
                                       if k.startswith("changed_") or k in ("same_key", "no_predecessor")))
            self.assertLessEqual(int(r["no_alloc"]), older)
            self.assertLessEqual(int(r["constant_head"]), int(r["built_short"]))

    def assert_field_selection(self, read, images, cases):
        # Only the baseline of the direct-map experiment is an image in
        # the main comparison. None of the O2 binaries stand in for PGO.
        panels = read("screens")
        expected = {
            "direct-map": (("std", "cslib", "mathlib"), ("baseline", "plan")),
            "definition": (("std", "cslib"), ("baseline", "selector")),
            "memo": (("std", "cslib"), ("baseline", "field", "combined")),
            "paired-binders": (("std",), ("baseline", "congruence")),
            "capture-check": (("std",), ("baseline", "renaming")),
            "shuffle": (("std",), ("baseline", "two-masks")),
            "packed-shuffle": (("std",), ("baseline", "one-mask")),
        }
        self.assertCountEqual(
            [(r["experiment"], r["name"], r["arm"], r["pair"]) for r in panels],
            [(exp, name, arm, pair) for exp, (names, arms) in expected.items()
             for name in names for arm in arms for pair in ("1", "2")])
        for r in panels:
            direct = r["experiment"] == "direct-map"
            self.assertEqual(r["build"], "PGO" if direct else "O2")
            self.assertGreaterEqual(float(r["min_coverage_pct"]), 95)
            if r["arm"] == "baseline":
                self.assertEqual(r["work"], cases[r["name"]]["work_A"])
                self.assertEqual(r["managed_bytes"], cases[r["name"]]["managed_A"])
                if direct:
                    self.assertEqual(r["binary_sha256"], images["A"])
        counts = read("counts")
        self.assertCountEqual([r["name"] for r in counts], ["std", "cslib"])
        for r in counts:
            panel = [p for p in panels if p["name"] == r["name"] and p["arm"] == "plan"]
            for k in ("managed_bytes", "work"):
                self.assertEqual({p[k] for p in panel}, {r[k]})
            self.assertLessEqual(int(r["selected"]), int(r["constant_subjects"]))
            self.assertLessEqual(int(r["revisited_subject"]), int(r["selected"]))
            self.assertLessEqual(int(r["revisited_different_field"]), int(r["revisited_subject"]))
            self.assertLessEqual(int(r["later_unfolded"]), int(r["selected"]) - int(r["revisited_subject"]))

    def assert_maxima_controls(self, controls, images):
        patterns = ("exact", "repeated", "distinct", "floor", "succ", "var", "guard",
                    "guarded", "wide", "diamond", "full", "overflow", "deep")
        self.assertCountEqual([(r["version"], r["pattern"], r["invalid"]) for r in controls],
                              [(v, p, bad) for v in ("3.1.0", "3.2.0") for p in patterns for bad in "01"])
        results = {"accept": ("checked", 0), "reject": ("checking.failed", 1),
                   "decline": ("support.semantic", 2)}
        for row in controls:
            for arm in "ABC":
                self.assertEqual(row["binary_" + arm], images[arm])
            invalid = row["invalid"] == "1"
            if row["version"] == "3.1.0":
                self.assertEqual(row["work_A"], row["work_B"])
                self.assertEqual(row["managed_A"], row["managed_B"])
                expected = "reject" if invalid or row["pattern"] == "guarded" else "accept"
            else:
                expected = "decline" if invalid else "accept"
            self.assertEqual(row["outcome"], expected)
            self.assertEqual((row["code"], int(row["exit_code"])), results[expected])

    def assert_dense_reader_scaling(self, rows, images):
        expected = {(chain, size, block, arm)
                    for chain in ("mask-left", "mask-delay", "wide-left")
                    for size in ("20000", "200000") for block in "1234" for arm in "AB"}
        inputs = {}
        for row in rows:
            case = row["chain"], row["rows"]
            expected.remove((*case, row["block"], row["arm"]))
            self.assertEqual(row["binary_sha256"], images[row["arm"]])
            self.assertGreaterEqual(float(row["min_coverage"]), 95)
            identity = row["input_sha256"], row["work"], row["managed_bytes"]
            self.assertEqual(inputs.setdefault(case, identity), identity)
        self.assertFalse(expected)

    def assert_typed_replays(self, read, by_name):
        controls = read("controls")
        counters = read("replays")
        changes = read("declarations")
        cases = ("perf/magma-string-pair-n9", "perf/loop-unfolded-once-bad")
        self.assertCountEqual([(r["name"], r["variant"]) for r in counters],
                              [(case, v) for case in cases for v in ("eager", "lambda", "recursive", "both")])
        cold = read("cold")
        self.assertCountEqual([(r["name"], r["arm"]) for r in cold],
                              [(case, arm) for case in cases for arm in "AB"])
        for probe in cold:
            history = [r for r in changes if (r["name"], r["arm"]) == (probe["name"], probe["arm"])]
            original = history[int(probe["earlier_retries"])]
            for field in ("name_id", "type_slot", "completed", "formation", "serial"):
                self.assertEqual(probe[field], original[field])
            self.assertEqual((original["restored"], probe["restored"]), ("1", "0"))
        for case in cases:
            self.assertEqual(len({v["ordinary_steps"] for v in cold if v["name"] == case}), 1)
        for row in counters:
            name, variant = row["name"], row["variant"]
            probes = [v for v in controls if v["case"] == name and v["arm"] == variant]
            self.assertEqual(len(probes), 4 if variant == "eager" else 2)
            for probe in probes:
                self.assertEqual(row["work"], probe["work"])
                self.assertEqual(row["managed_bytes"], probe["managed_bytes"])
                self.assertGreaterEqual(float(probe["min_coverage_pct"]), 95)
            if variant in ("eager", "both"):
                arm = "A" if variant == "eager" else "B"
                self.assertEqual(row["work"], by_name[name]["work_" + arm])
                self.assertEqual(row["managed_bytes"], by_name[name]["managed_" + arm])
                trials = [v for v in changes if v["name"] == name and v["arm"] == arm]
                self.assertEqual(len(trials), int(row["replays"]))
                self.assertEqual(sum(int(v["ordinary_steps"]) for v in trials),
                                 int(row["ordinary_steps"]))
                self.assertEqual(sum(int(v["completed"]) for v in trials),
                                 int(row["ordinary_successes"]))

    def assert_lambda_diagnostics(self, read, by_name, replay_cases):
        # Packing the child summaries changes no logical charge.
        for r in by_name.values():
            self.assertEqual(r["managed_A"], r["managed_B"])
            self.assertEqual(r["work_A"], r["work_B"])
        reuse = read("reuse")
        self.assertCountEqual([r["name"] for r in reuse], replay_cases)
        for r in reuse:
            item = by_name[r["name"]]
            self.assertEqual(r["work"], item["work_C"])
            self.assertEqual(r["managed_bytes"], item["managed_C"])
            self.assertGreaterEqual(int(r["hits"]), int(r["distinct_lambdas"]))
            self.assertGreaterEqual(int(r["distinct_lambdas"]), int(r["later_demanded"]))
        metadata = {"name", "binary_sha256", "work", "managed_bytes", "source", "unit", "total"}
        populations = []
        for source in ("misses", "origin"):
            totals = {}
            for r in read(source):
                item = by_name[r["name"]]
                self.assertEqual(r["work"], item["work_A"])
                self.assertEqual(r["managed_bytes"], item["managed_A"])
                key = (r["name"], r["source"], r["unit"])
                self.assertNotIn(key, totals)
                parts = (int(v) for k, v in r.items() if k not in metadata)
                self.assertEqual(sum(parts), int(r["total"]))
                totals[key] = r["total"]
            self.assertEqual(set(totals), {
                (name, mode, unit) for name in ("std", "cslib")
                for mode in ("original", "identity", "substitution")
                for unit in ("misses", "exclusive_steps")
            })
            populations.append(totals)
        self.assertEqual(*populations)

    def assert_natural_controls(self, experiment, read, by_name, images, runs):
        if experiment == "natural-count":
            demands = read("demands")
            self.assertEqual({r["name"] for r in demands}, {"std", "cedar", "reachability"})
            for name in {r["name"] for r in demands}:
                calls = [r for r in demands if r["name"] == name]
                self.assertLessEqual(len(calls), 64)
                steps = [int(r["at_step"]) for r in calls]
                self.assertEqual(steps, sorted(steps))
                for i, r in enumerate(calls, 1):
                    self.assertEqual(int(r["demand"]), i)
                    self.assertGreaterEqual(int(r["major"]), 64)
                    self.assertLessEqual(int(r["at_step"]), int(r["graph_steps"]))
            return

        # The short release screens must agree with the same images
        # and accounting in the independent four-pair suite.
        names = ["std", "reachability", "perf/short-circuit-and-bad",
                 "perf/ite-taken-branch-bad"]
        if experiment == "natural-window":
            labels = ("baseline", "window")
            tests = ("recheck", "window-release")
        else:
            labels = ("window", "descent")
            tests = ("descent-release",)
            names.append("cedar")
        checks = [r for r in read("controls") if r["experiment"] in tests]
        self.assertCountEqual([(r["name"], r["arm"], r["pair"]) for r in checks],
                              [(name, arm, pair) for name in names
                               for arm in labels for pair in ("1", "2")])
        for row in checks:
            which = "A" if row["arm"] == labels[0] else "B"
            item = by_name[row["name"]]
            self.assertEqual(row["binary_sha256"], images[which])
            self.assertEqual(row["work"], item["work_" + which])
            self.assertEqual(row["managed_bytes"], item["managed_" + which])

    def assert_control_pairs(self, controls, by_name, images, experiment, names, candidate):
        samples = [r for r in controls if r["experiment"] == experiment]
        self.assertCountEqual([(r["name"], r["arm"], r["pair"]) for r in samples],
                              [(name, arm, pair) for name in names
                               for arm in ("baseline", candidate) for pair in ("1", "2")])
        for row in samples:
            arm = "A" if row["arm"] == "baseline" else "B"
            self.assertEqual(row["binary_sha256"], images[arm])
            self.assertGreaterEqual(float(row["min_coverage_pct"]), 95)
            item = by_name[row["name"]]
            self.assertEqual(row["work"], item["work_" + arm])
            self.assertEqual(row["managed_bytes"], item["managed_" + arm])

    def assert_traversal(self, read, by_name, images):
        for name, row in by_name.items():
            for field in ("work_", "managed_"):
                self.assertEqual(len({row[field + arm] for arm in "ABC"}), 1, name)
        counts = read("counts")
        self.assertCountEqual([r["name"] for r in counts], ["std", "cslib", "mathlib"])
        for row in counts:
            export = by_name[row["name"]]
            self.assertNotIn(row["binary_sha256"], images.values())
            self.assertEqual(row["work"], export["work_C"])
            self.assertEqual(row["managed_bytes"], export["managed_C"])
            for field, links in [("short_hits", "links_avoided"), ("short_misses", "links_walked")]:
                visits = int(row[field])
                self.assertGreater(visits, 0)
                self.assertLessEqual(visits, int(row[links]))
                self.assertLessEqual(int(row[links]), 7 * visits)
            self.assertGreaterEqual(int(row["paired_rows"]), int(row["nonempty_batches"]))
            self.assertEqual(int(row["paired_rows"]) == 0, row["name"] == "std")

        activation = read("activation")
        self.assertCountEqual([(r["active"], r["arm"], int(r["pair"])) for r in activation],
                              [(active, arm, pair) for active in "01" for arm in ("standard", "raw")
                               for pair in range(1, 7)])
        for active in "01":
            observations = [r for r in activation if r["active"] == active]
            self.assertEqual(len({(r["input_sha256"], r["work"], r["managed_bytes"])
                                  for r in observations}), 1)
        self.assertEqual(len({r["input_sha256"] for r in activation}), 2)
        screens = read("screens")
        for row in activation + screens:
            self.assertGreaterEqual(float(row["min_coverage_pct"]), 95)
            self.assertGreater(int(row["instructions_u"]), 0)
        release_arms = {"standard": "A", "short": "B", "batched": "C"}
        for row in screens:
            if row["build"] == "O2":
                self.assertNotIn(row["binary_sha256"], images.values())
                continue
            self.assertEqual(row["build"], "PGO")
            export = by_name[row["name"]]
            self.assertEqual(row["work"], export["work_C"])
            self.assertEqual(row["managed_bytes"], export["managed_C"])
            if row["arm"] == "batched-value-first":
                self.assertNotIn(row["binary_sha256"], images.values())
            else:
                self.assertEqual(row["binary_sha256"], images[release_arms[row["arm"]]])
        slots = [row for row in screens if row["experiment"] == "slot-release"]
        self.assertCountEqual([(row["name"], row["arm"], row["pair"]) for row in slots],
                              [(name, arm, pair) for name in ("std", "cslib")
                               for arm in ("batched", "batched-value-first") for pair in "12"])

    def assert_arena_runs(self, experiment, *, arms="AB", order=None, direct=False, pairs=4,
                          replay_cases=("std", "cslib", "mathlib")):
        def read(group):
            path = arena.PINNED_RESULTS.parent / f"arena-514-{experiment}-{group}.csv"
            with path.open(newline="") as f:
                return list(csv.DictReader(f))

        cases, refs = arena.workload(json.loads(arena.PINNED_RESULTS.read_bytes()), arena_514=True)
        exports = read("exports")
        self.assertEqual(len(exports), len(cases))
        self.assertEqual({r["name"] for r in exports}, refs.keys())
        by_name = {r["name"]: r for r in exports}
        if experiment == "lambda":
            self.assert_lambda_diagnostics(read, by_name, replay_cases)
        elif experiment in ("graph-appends", "binding-filter", "binding-filter-retrain", "dense-reader"):
            for record in exports:
                self.assertEqual(record["work_A"], record["work_B"], record["name"])
                self.assertEqual(record["managed_A"], record["managed_B"], record["name"])
        elif experiment == "typed-arguments":
            self.assert_typed_replays(read, by_name)
            counts = read("demand")
            self.assertCountEqual([r["name"] for r in counts], ("std", "cslib", "mathlib"))
            for row in counts:
                result = by_name[row["name"]]
                self.assertEqual(row["work"], result["work_B"])
                self.assertEqual(row["managed_bytes"], result["managed_B"])
                self.assertLessEqual(int(row["discarded"]), int(row["binders"]))
                self.assertLessEqual(int(row["binders"]) + int(row["surplus"]), int(row["operands"]))
                self.assertLessEqual(int(row["omitted"]) + int(row["forwarded"]), int(row["branches"]))
        elif experiment in ("fields", "supports", "traversal", "display-order", "display", "formals"):
            previous, last_arm = {
                "fields": ("maxima", "C"),
                "supports": ("fields", "C"),
                "traversal": ("supports", "B"),
                "display-order": ("traversal", "C"),
                "display": ("traversal", "C"),
                "formals": ("display", "B"),
            }[experiment]
            with (arena.PINNED_RESULTS.parent / f"arena-514-{previous}-exports.csv").open(newline="") as f:
                for old in csv.DictReader(f):
                    current = by_name[old["name"]]
                    for k in ("format_version", "exporter_version"):
                        self.assertEqual(current[k], old[k])
                    for k in ("managed_", "work_"):
                        self.assertEqual(current[k + "A"], old[k + last_arm])
        elif experiment == "maxima":
            # The exporter can write a different version of the file format.
            legacy = [r for r in exports if r["format_version"] == "3.1.0"]
            self.assertEqual(len(legacy), 9)
            self.assertEqual(sum(r["format_version"] == "3.2.0" for r in exports), 505)
            self.assertEqual(sum(r["exporter_version"] == "3.1.0" and r["format_version"] == "3.2.0"
                                 for r in exports), 36)
            for row in legacy:
                self.assertEqual(row["work_A"], row["work_B"])
                self.assertEqual(row["managed_A"], row["managed_B"])
        elif experiment == "universes":
            self.assertTrue(all(r["managed_A"] == r["managed_B"] for r in exports))
        else:
            # Independently instrumented graph attempts have to reproduce
            # the production accounting for that exact input and build.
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
                if experiment == "data-results":
                    self.assertLessEqual(int(row["shortcuts"]), int(row["probes"]))
                    self.assertEqual(int(row["shortcuts"]) > 0, row["arm"] == "B")
                if experiment in ("binder-pairs", "data-results"):
                    parts = ("applications", "lambdas", "pis", "synthetic_types", "other")
                    self.assertEqual(sum(int(row[k]) for k in parts), int(row["rows"]))
                if experiment == "binder-pairs":
                    self.assertLessEqual(int(row["pairs"]), int(row["lambda_checks"]))
                    self.assertEqual(int(row["pairs"]) > 0, row["arm"] == "B")
                if experiment.startswith("natural-"):
                    self.assertLessEqual(int(row["large_nat_stop"]), int(row["replays"]))
                    large = int(row["large_attempts"])
                    completed = int(row["completed_large"])
                    steps = int(row["large_steps"])
                    self.assertLessEqual(completed, int(row["completed"]))
                    self.assertLessEqual(completed, large)
                    self.assertLessEqual(large, int(row["attempts"]))
                    self.assertLessEqual(large, steps)
                    self.assertLessEqual(steps, 64 * large)
        runs = read("runs")
        direct_runs = read("direct") if direct else []
        order = order or arms
        self.assertCountEqual(order, arms)
        orders = (order, order[::-1], order[::-1], order)[:pairs]
        self.assertEqual([r["arm"] + r["pair"] for r in runs],
                         [arm + str(i) for i, order in enumerate(orders, 1) for arm in order])
        self.assertEqual(len(direct_runs), 4 if direct else 0)
        if experiment == "binding-filter":
            # The first run overlapped packaging. Check its receipt too.
            overlap, = read("overlap")
            direct_runs = [overlap, *direct_runs]
            self.assertEqual([r["trial"] for r in direct_runs], list("12345"))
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
        if experiment == "formals":
            overlap, = read("overlap")
            self.assertEqual(overlap["trial"], "2")
            self.assertEqual([r["trial"] for r in direct_runs], ["1", "3", "4", "5"])
            self.assertEqual(overlap["binary_sha256"], images["B"])
            self.assertEqual(int(overlap["matched"]), len(cases))
            self.assertNotIn(overlap["run_id"], [r["run_id"] for r in runs + direct_runs])
            for row, sample in zip(runs, read("resident"), strict=True):
                self.assertEqual(sample["run_id"], row["run_id"])
                parts = ("mathlib", "cslib", "cedar", "magma", "other")
                peak = int(row["peak_kib"])
                self.assertEqual(sum(int(sample[p + "_kib"]) for p in parts), peak)
                self.assertLessEqual(int(sample["other_peak_kib"]), peak)
                self.assertGreaterEqual(int(sample["other_peak_kib"]), peak - int(sample["magma_kib"]))
            self.assert_worker_overlap(read, "traversal")
            for row in exports:
                self.assertEqual(row["managed_A"], row["managed_B"])
                self.assertLessEqual(int(row["work_B"]), int(row["work_A"]))
        if experiment in ("display-order", "display"):
            for row in exports:
                self.assertEqual(row["work_A"], row["work_B"])
                self.assertEqual(row["managed_A"], row["managed_B"])
        if experiment == "display":
            self.assert_display_screens(read, runs)
            frontend = read("frontend")
            self.assertCountEqual([(r["arm"], r["pair"], r["group"]) for r in frontend],
                                  [(a, i, g) for a in "AB" for i in "1234" for g in ("SMT", "supply")])
            for row in frontend:
                self.assertEqual(row["binary_sha256"], images[row["arm"]])
                self.assertGreaterEqual(float(row["min_coverage_pct"]), 95)
                self.assertEqual(row["case"], "std")
                if row["group"] == "SMT":
                    self.assertLessEqual(int(row["single_thread_ticks"]), int(row["reference_ticks"]))
                else:
                    self.assertGreater(int(row["retired_slots"]), 0)
                    self.assertGreater(int(row["undelivered_slots"]), 0)
        if experiment == "traversal":
            self.assert_traversal(read, by_name, images)
            self.assert_worker_overlap(read, "supports")
        if experiment == "fields":
            self.assert_field_selection(read, images, by_name)
        if experiment == "supports":
            self.assert_support_rebuilds(read, runs, images, by_name)
            self.assert_worker_overlap(read, "fields")
            self.assert_support_controls(read, images, by_name)
            for r in exports:
                self.assertEqual(r["managed_A"], r["managed_B"])
                self.assertLessEqual(int(r["work_B"]), int(r["work_A"]))
        if experiment == "maxima":
            self.assert_maxima_controls(read("controls"), images)
            screens = read("screens")
            self.assert_control_pairs(screens, by_name, images, "maxima", ("std", "cslib"), "maxima")
            for row in screens:
                self.assertGreaterEqual(float(row["min_coverage_pct"]), 95)
                if row["arm"] == "baseline":
                    case = by_name[row["name"]]
                    self.assertEqual(row["work"], case["work_A"])
                    self.assertEqual(row["managed_bytes"], case["managed_A"])
        if experiment.startswith("natural-"):
            self.assert_natural_controls(experiment, read, by_name, images, runs)
        if experiment == "binder-pairs":
            controls = read("controls")
            self.assert_control_pairs(controls, by_name, images, "pairs", ("std", "cslib"), "pair")
            for study, variants in (("direct", ("recursive",)),
                                    ("lookup", ("variables", "singleton", "all")),
                                    ("binders", ("binders",))):
                panel = [r for r in controls if r["experiment"] == study]
                self.assertCountEqual([(r["name"], r["arm"], r["pair"]) for r in panel],
                                      [(name, arm, pair) for name in ("std", "cslib")
                                       for arm in ("baseline", *variants) for pair in ("1", "2")])
                for row in panel:
                    self.assertGreaterEqual(float(row["min_coverage_pct"]), 95)
                    if row["arm"] == "baseline":
                        item = by_name[row["name"]]
                        self.assertEqual(row["work"], item["work_A"])
                        self.assertEqual(row["managed_bytes"], item["managed_A"])
        if experiment == "dense-reader":
            self.assert_dense_reader_scaling(read("scaling"), images)
            peaks = read("peaks")
            self.assertCountEqual([v["run_id"] for v in peaks], [v["run_id"] for v in runs])
            for row in peaks:
                trial = next(v for v in runs if v["run_id"] == row["run_id"])
                self.assertEqual(trial["peak_kib"], row["peak_kib"])
                parts = ("mathlib", "cslib", "cedar", "magma", "other")
                self.assertEqual(sum(int(row[k + "_kib"]) for k in parts), int(row["peak_kib"]))
                magma = by_name["perf/magma-list-pair-n21"]
                self.assertEqual(magma[trial["arm"] + trial["pair"]], row["magma_user_ins"])
        if experiment in ("natural-descent", "graph-appends", "equation-retry", "binding-filter",
                          "dense-reader", "typed-arguments", "binder-pairs", "data-results", "maxima", "fields", "supports", "traversal", "formals"):
            samples = read("sampling")
            current = [r for r in runs if r["arm"] == arms[-1]]
            for row, run in zip(samples, current, strict=True):
                self.assertEqual(row["run_id"], run["run_id"])
                self.assertEqual(row["sampled_peak_kib"], run["peak_kib"])
                gap = float(row["end_s"]) - float(row["start_s"])
                self.assertAlmostEqual(gap, float(run["max_gap_s"]), delta=0.00011)
        if experiment == "binding-filter":
            self.assert_control_pairs(read("controls"), by_name, images, "filter",
                                      ("std", "cslib"), "filter")
        if experiment == "graph-appends":
            self.assert_control_pairs(read("controls"), by_name, images, "append",
                                      ("std", "cslib"), "bounds")
        if experiment == "equation-retry":
            self.assert_control_pairs(read("controls"), by_name, images, "equation",
                                      ("std", "cslib", "perf/short-circuit-and-bad",
                                       "perf/ite-taken-branch-bad"), "equation")
        if experiment == "quotient-sequences":
            controls = read("controls")
            self.assertCountEqual([(r["name"], r["arm"], r["block"]) for r in controls],
                                  [(r["name"], arm, block) for r in stress
                                   for arm in "abcd" for block in ("1", "2")])
        if experiment == "lambda":
            confirmation = read("reader-direct")
            self.assertEqual([r["arm"] + r["pair"] for r in confirmation],
                             ["B1", "A1", "A2", "B2", "A3", "B3", "B4", "A4"])
            self.assertEqual(len({r["run_id"] for r in runs + confirmation}), len(runs) + 8)
            for row in confirmation:
                self.assertEqual(row["binary_sha256"], images[row["arm"]])
                self.assertEqual(int(row["matched"]), len(cases))
                self.assertGreater(float(row["verification_s"]), 0)
        if experiment in ("proof-majors", "binding-filter-retrain"):
            rebuilds = read("rebuilds")
            self.assertEqual([row["rebuild"] for row in rebuilds], ["1", "2"])
            self.assertEqual({row["state_sha256"] for row in rebuilds},
                             {row["build_inputs_sha256"] for row in runs if row["arm"] == "B"})
            if experiment == "proof-majors":
                self.assertEqual({row["binary_sha256"] for row in rebuilds}, {images["B"]})
                self.assertEqual(rebuilds[0]["text_sha256"], rebuilds[1]["text_sha256"])
            else:
                self.assertEqual([row["binary_sha256"] for row in rebuilds], [images["A"], images["B"]])
                self.assertEqual(len({row["build_inputs_sha256"] for row in runs}), 1)
                self.assertNotEqual(rebuilds[0]["text_sha256"], rebuilds[1]["text_sha256"])
                for key in ("region_start", "region_end_exclusive", "text_bytes", "outside_sha256"):
                    self.assertEqual(rebuilds[0][key], rebuilds[1][key])
        worker_trace = experiment in ("proof-majors", "natural-window", "natural-descent",
                                      "graph-appends", "equation-retry", "binding-filter",
                                      "dense-reader", "typed-arguments", "binder-pairs", "data-results", "maxima", "fields", "supports", "traversal", "formals")
        if worker_trace or experiment == "quotient-sequences":
            traces = read("phases")
            expected = ["A", "C"] if experiment == "quotient-sequences" else [arms[-1]]
            self.assertCountEqual([r["arm"] for r in traces], expected)
            if experiment == "equation-retry":
                separate, = read("contention")
                self.assertNotEqual(traces[0]["run_id"], separate["run_id"])
                self.assertEqual(separate["binary_sha256"], images["B"])
                traces.append(separate)
            for row in traces:
                self.assertEqual(row["binary_sha256"], images[row["arm"]])
                self.assertEqual(int(row["matched"]), len(cases))
                self.assertLess(float(row["team_start_s"]), float(row["team_end_s"]))
                self.assertLessEqual(float(row["team_end_s"]), float(row["elapsed_s"]))
                if experiment in ("binding-filter", "dense-reader", "typed-arguments",
                                  "binder-pairs", "data-results", "maxima", "fields", "supports", "traversal", "formals"):
                    service = sum(float(row[f"before_{kind}_s"]) for kind in ("run", "ready", "other"))
                    self.assertLessEqual(service, float(row["team_start_s"]))
                    checker = int(row["before_check_here_samples"])
                    if experiment != "binding-filter":
                        checker += int(row["before_dense_samples"])
                    self.assertLessEqual(checker, int(row["before_cycle_samples"]))
                if worker_trace:
                    worker_count = int(row["workers"])
                    cpu = sum(float(row[f"worker_{i}_cpu_s"]) for i in range(worker_count))
                    self.assertAlmostEqual(cpu, float(row["team_cpu_s"]), places=5)
                    for i in range(worker_count):
                        self.assertGreaterEqual(float(row[f"worker_{i}_ready_s"]), 0)
                    for i in range(4):
                        self.assertLessEqual(float(row[f"core_{i}_suite_cpu_s"]), 2 * float(row["elapsed_s"]))
                for event in ("instruction", "cycle"):
                    total = int(row[f"worker_{event}_samples"])
                    self.assertLessEqual(int(row[f"eval_new_{event}_samples"]), total)
        for row in runs:
            column = row["arm"] + row["pair"]
            self.assertGreaterEqual(float(row["min_coverage_pct"]), 95)
            if worker_trace or experiment in ("lambda", "natural-count"):
                self.assertIn(row["other_last"], refs)
                self.assertNotEqual(row["other_last"], "mathlib")
                gap = float(row["mathlib_end_s"]) - float(row["other_last_s"])
                self.assertAlmostEqual(float(row["mathlib_alone_s"]), max(0, gap), delta=2e-6)
            self.assertEqual(sum(int(r[column]) for r in exports), int(row["user_ins"]))
            self.assertEqual(sum(int(r[column]) for r in stress), int(row["perf_user_ins"]))
            for name in ("mathlib", "cslib"):
                local = next(r for r in exports if r["name"] == name)
                self.assertEqual(row[name + "_user_ins"], local[column])
                self.assertEqual(row[name + "_managed_bytes"], local["managed_" + row["arm"]])
                self.assertEqual(row[name + "_work"], local["work_" + row["arm"]])
        return images


if __name__ == "__main__":
    unittest.main()
