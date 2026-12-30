"""Only publish complete measurements of one checker and one input per case."""
from copy import deepcopy
import unittest

import zen3


def accepted(time, *, count=100, peak=15):
    return dict(group="math", outcomes={"accept": 1}, input="same", seconds=time,
                instructions=count, peak=peak, report_sha256="same")


class Publish(unittest.TestCase):
    def setUp(self):
        self.data = zen3.read(zen3.EVIDENCE)

    def test_table_matches_release(self):
        text = zen3.README.read_text()
        table = zen3.render(self.data)
        self.assertEqual(text, zen3.update(text, table))
        rows = [line for line in table.splitlines() if line.startswith("| ")][2:]
        self.assertIn("Arena | 514/514", rows[0])
        self.assertNotIn("Other Lean projects", table)
        self.assertEqual(table.count("Short GRH,"), 2)
        self.assertIn("Lean4Lean", table)
        times = [float(row.split("**")[1].split()[0].replace(",", ""))
                 for row in rows[1:] if "**—**" not in row and "timeout" not in row]
        self.assertEqual(times, sorted(times, reverse=True))

    def test_inventory_retains_all_repositories(self):
        self.assertEqual({k: len(v) for k, v in zen3.inventory().items() if k != "library"},
                         {"arena": 1, "math": 474, "formal": 10, "ns": 1, "grh": 1,
                          "short-grh": 2, "fermat": 1, "alpoge": 56})

    def test_pgo_covers_the_pinned_short_workloads(self):
        pins = zen3.inventory()
        workloads = {name: h for group in ("arena", "formal", "ns", "short-grh", "library")
                     for name, h in pins[group].items()}
        self.data["builds"]["96"]["workloads"] = workloads
        zen3.validate(self.data)
        workloads.pop("tensor")
        with self.assertRaisesRegex(RuntimeError, "PGO training workloads"):
            zen3.validate(self.data)
        workloads["tensor"] = "0"*64
        with self.assertRaisesRegex(RuntimeError, "PGO training workloads"):
            zen3.validate(self.data)

    def test_cannot_drop_a_project_root(self):
        for name in ("lean4lean-2", "formal-eth", "02-SharpMordellConjectureProved"):
            data = deepcopy(self.data)
            for row in data["runs"]:
                row.get("members", {}).pop(name, None)
            with self.subTest(name=name), self.assertRaisesRegex(RuntimeError, "Incomplete project"):
                zen3.render(data)

    def test_sum_same_accepted_inputs_once_per_complete_pass(self):
        checks = {"a": {0: accepted(1), 1: accepted(2), 2: accepted(5)},
                  "b": {0: accepted(10, peak=22), 1: accepted(20, count=None)},
                  "c": {0: dict(accepted(999), outcomes={"decline": 1})}}
        self.assertEqual(zen3.totals(checks), (2, [(11, 200, 22), (22, None, 15)]))
        del checks["b"][0]
        del checks["a"][1]
        with self.assertRaises(RuntimeError):
            zen3.totals(checks)

    def test_timeout_and_decline_cannot_contribute_a_time(self):
        self.assertEqual(zen3.totals({"a": {0: dict(status="timeout", input="same")}}), (0, []))
        self.assertEqual(zen3.totals({"a": {0: dict(accepted(40), outcomes={"decline": 1})}}), (0, []))
        self.assertEqual(zen3.estimate([3.5]), "3.5")
        self.assertEqual(zen3.estimate([3.50, 3.51, 3.52, 3.51]), "3.51 ± 0.01")
        self.assertEqual(zen3.estimate([900, None]), "—")
        for row in self.data["runs"]:
            if row["group"] == "ns":
                row.update(outcomes={"decline": 1}, process_exit=2)
                row["report"].update(outcome="decline", code="resource.concurrent")
        self.assertIn("| Navier–Stokes | 0/1 (decline) | **—** | — | — |", zen3.render(self.data))

    def test_cost_variation_preserves_only_the_judgment_digest(self):
        report = next(r["report"] for r in self.data["runs"] if r["group"] == "ns")
        changed = deepcopy(report)
        changed["accounting"]["peak_live_capacity_bytes"] = "100"
        changed["accounting"]["work_charged"] = "200"
        self.assertNotEqual(zen3.digest(report), zen3.digest(changed))
        self.assertEqual(zen3.judgment(report), zen3.judgment(changed))
        changed["accounting"]["records"] = "0"
        self.assertNotEqual(zen3.judgment(report), zen3.judgment(changed))

    def test_changed_inputs_or_outcomes_do_not_count_as_repeats(self):
        for key in ("input", "report_sha256"):
            with self.assertRaisesRegex(RuntimeError, "Inconsistent"):
                zen3.totals({"a": {0: accepted(1), 1: dict(accepted(2), **{key: "changed"})}})

    def test_reject_mismatched_release_or_measurement(self):
        for field, value in (("budget", 16), ("input", "0"*64), ("proof_threads", 8),
                             ("revision", "0"*40), ("binary", "wrong"), ("trace_lost", 10),
                             ("resource_profile", zen3.arena.ZEN3_PROFILES[28]),
                             ("jobs", 2), ("logical_cpus", 8), ("gaps", 1), ("seconds", float("nan"))):
            data = deepcopy(self.data)
            row = next(r for r in data["runs"] if r["group"] == "ns")
            row[field] = value
            with self.subTest(field=field), self.assertRaises(RuntimeError):
                zen3.render(data)
        self.data["runs"].append(self.data["runs"][0])
        with self.assertRaisesRegex(RuntimeError, "Duplicate"):
            zen3.render(self.data)

    def test_one_release_and_one_runtime_budget_for_all_current_exports(self):
        build = self.data["builds"]["96"]
        del build["arithmetic_sha256"]
        with self.assertRaisesRegex(RuntimeError, "training inputs"):
            zen3.validate(self.data)
        build["arithmetic_sha256"] = zen3.TRAINING["arithmetic_sha256"]
        zen3.validate(self.data)
        build["allocator"] = "Windows system"
        with self.assertRaises(RuntimeError):
            zen3.validate(self.data)
        build["allocator"] = zen3.ALLOCATOR
        row = next(r for r in self.data["runs"] if r["group"] == "arena")
        row["options"].remove("--memory=98304")
        with self.assertRaises(RuntimeError):
            zen3.validate(self.data)

    def test_reject_mixed_and_instrumented_profiles(self):
        for field, value in (("features", ["cache-stats"]), ("lto", "off"),
                             ("mode", "generate"), ("opt_level", 1), ("training_sha256", "a"*64),
                             ("profile_sha256", "")):
            data = deepcopy(self.data)
            data["builds"]["96"][field] = value
            with self.subTest(field=field), self.assertRaises(RuntimeError):
                zen3.validate(data)

    def test_arena_case_instruction_sum_and_oracle_are_checked(self):
        row = next(r for r in self.data["runs"] if r["group"] == "arena")
        # Older releases ran a separate process for each input.
        _, refs = zen3.arena.workload(zen3.read(zen3.arena.PINNED_RESULTS), arena_514=True)
        row.update(file_scheduling="shared", jobs=24, matched=len(refs),
                   case_instructions=dict.fromkeys(refs, 1), instructions=len(refs))
        zen3.validate(self.data)
        row["case_instructions"]["mathlib"] += 1
        with self.assertRaises(RuntimeError):
            zen3.render(self.data)
        row["instructions"] += 1
        row["oracle_sha256"] = "wrong"
        with self.assertRaises(RuntimeError):
            zen3.render(self.data)

    def test_single_process_arena_has_one_exit_and_counter(self):
        row = next(r for r in self.data["runs"] if r["group"] == "arena")
        self.assertEqual(row["file_scheduling"], "single-process")
        self.assertNotIn("case_instructions", row)
        zen3.validate(self.data)
        row["process_exit"] = 3
        with self.assertRaises(RuntimeError):
            zen3.validate(self.data)

    def test_project_time_requires_all_reports_and_full_acceptance(self):
        row = next(r for r in self.data["runs"] if r["task"] == "lean4lean-1")
        reports = row["report"]
        self.data["runs"] = [row]
        zen3.validate(self.data)
        tasks = {row["task"]: {0: row}}
        self.assertEqual(zen3.totals(tasks), (3, [(row["seconds"], row["instructions"], row["peak"])]))
        reports["lean4lean-2"].update(outcome="decline", code="resource.concurrent")
        row.update(process_exit=2, outcomes={"accept": 2, "decline": 1})
        zen3.validate(self.data)
        self.assertEqual(zen3.totals(tasks), (2, []))
        del reports["lean4lean-2"]
        with self.assertRaises(RuntimeError):
            zen3.validate(self.data)


if __name__ == "__main__":
    unittest.main()
