"""Known rankings and measurement failures for the fast evaluator check."""
import csv
import json
import math
from pathlib import Path
import unittest

from fidelity import chi_square_05, evaluate, replay, track


def experiment(scores, seconds=None, repetitions=2):
    full = dict(context="intel", runs=[])
    fast = dict(context="intel", target="memo", yardstick="replay-1", scores=[])
    for i, score in enumerate(scores):
        state = f"{i:064x}"
        fast["scores"].append(dict(state=state, score=score, seconds=1, correct=True))
        for k in range(repetitions):
            full["runs"].append(dict(state=state, run_id=f"{i}-{k}", correct=True,
                                     seconds=seconds[i] if seconds else 10 + i))
    return full, fast


class Fidelity(unittest.TestCase):
    def test_observation_order_matches_direct_execution_within_blocks(self):
        evidence = Path(__file__).with_name("evidence")
        full = json.loads((evidence / "discovery-full.json").read_bytes())
        proxy = json.loads((evidence / "discovery-proxy.json").read_bytes())
        with (evidence / "discovery-arena.csv").open(newline="") as f:
            direct = [r for r in csv.DictReader(f) if r["mode"] == "direct"]
        direct.sort(key=lambda r: (int(r["block"]), r["order"].index(r["arm"])))
        events = track(full, proxy)["history"]
        self.assertEqual([e["run_id"] for e in events], [r["run_id"] for r in direct])
        self.assertAlmostEqual(events[2]["separation"], .04471626)
        self.assertTrue(all(e["status"] == "untested" for e in events))

    def test_verified_receipts_match_binaries_even_when_the_arm_was_renamed(self):
        evidence = Path(__file__).with_name("evidence")
        full = evidence / "timeline-tip-arena.csv"
        local = evidence / "timeline-tip-local.csv"
        # The local D became B in the full study. B and C never ran there.
        result = replay(full, local, "std", "user_instructions")
        self.assertEqual((result["matched"], result["awaiting_full"]), (2, 2))
        self.assertAlmostEqual(result["separation"], .04137334)
        self.assertEqual(result["resolved_pairs"], 0)
        self.assertEqual(result["status"], "untested")
        with self.assertRaises(ValueError):
            replay(full, local, "std", "elapsed_s")

    def test_upper_noise_bound(self):
        # NIST lower-tail chi-square quantiles, and exact df=2.
        with self.assertRaises(ValueError):
            chi_square_05(0)
        self.assertAlmostEqual(chi_square_05(1), .00393214, places=7)
        self.assertAlmostEqual(chi_square_05(30), 18.49266, places=4)
        self.assertAlmostEqual(chi_square_05(2), -2 * math.log(.95))
        full, proxy = experiment([4, 3])
        full["runs"][0]["seconds"] *= math.exp(.2)
        data = evaluate(full, proxy)
        self.assertAlmostEqual(data["noise_upper95"], math.sqrt(.02 / chi_square_05(2)))
        self.assertEqual(data["resolved_pairs"], 0)

    def test_distinct_repeated_states_and_ties(self):
        for n, repeats in ((8, 1), (3, 6)):
            self.assertEqual(evaluate(*experiment(range(n, 0, -1), repetitions=repeats))["status"],
                             "untested")
        data = evaluate(*experiment([5, 4, 4, 3], [100, 100.8, 120, 130]))
        self.assertEqual(data["separation"], .01)
        self.assertEqual((data["resolved_pairs"], data["votes"], data["tau"]), (5, 4, 1))
        self.assertEqual(evaluate(*experiment([1] * 9))["status"], "untested")

    def test_exact_permutations_in_both_directions_and_drift(self):
        full, proxy = experiment([6, 5, 4, 3, 2, 1])
        data = evaluate(full, proxy)
        self.assertEqual(data["status"], "validated")
        self.assertEqual(data["cost_ratio"], 12.5)
        self.assertEqual(data["p"]["positive"], 1 / 720)
        # Add a state ranked first by the proxy that came last on Arena.
        later, same = experiment([6, 5, 4, 3, 2, 1, 7])
        self.assertEqual(evaluate(later, same)["status"], "invalid")
        reverse = evaluate(*experiment(range(4)))
        self.assertEqual(reverse["status"], "reverse")
        self.assertEqual(reverse["p"]["negative"], 1 / 24)

    def test_insufficient_significance_and_reproducible_large_sample(self):
        result = evaluate(*experiment([4, 5, 6, 3, 2, 1]))
        self.assertGreater(result["tau"], .5)
        self.assertGreater(result["p"]["positive"], .05)
        self.assertEqual(result["status"], "untested")
        experiment9 = experiment(range(9, 0, -1))
        result = evaluate(*experiment9)
        self.assertEqual(result["p"]["permutations"], 10000)
        self.assertEqual(result, evaluate(*experiment9))

    def test_history_retires_drifted_version_even_if_last_snapshot_recovers(self):
        full, proxy = experiment([6, 5, 4, 3, 2, 1, 7, 0])
        report = track(full, proxy)
        self.assertEqual(report["history"][11]["status"], "validated")
        self.assertEqual(report["stop"], dict(run_id="6-0", reason="invalid"))
        self.assertEqual(report["latest"], evaluate(full, proxy))
        self.assertEqual(report["latest"]["status"], "validated")
        self.assertEqual(report["action"], "stop")

    def test_history_preserves_arrival_order_and_reports_failures_after_stop(self):
        full, proxy = experiment(range(4))
        runs = full["runs"]
        last = runs.pop(0)
        last.update(correct=False, run_id="a")
        runs.append(last)
        report = track(full, proxy)
        self.assertEqual([e["run_id"] for e in report["history"]], [r["run_id"] for r in runs])
        self.assertEqual(report["stop"], dict(run_id="3-0", reason="reverse"))
        self.assertEqual(report["latest"]["status"], "unsafe")
        self.assertEqual(report["action"], "stop")
        pending = track(dict(full, runs=[]), proxy)
        self.assertEqual(pending["action"], "untested")
        self.assertIsNone(pending["stop"])

    def test_reject_invalid_trials_and_quarantine_failed_snapshots(self):
        full, proxy = experiment([6, 5, 4, 3, 2, 1])
        full["runs"][0]["correct"] = False
        proxy["scores"][1]["correct"] = False
        data = evaluate(full, proxy)
        self.assertEqual(data["matched"], 4)
        self.assertEqual(len(data["failures"]), 2)
        self.assertEqual(data["missed_failures"], [full["runs"][0]["state"]])
        self.assertEqual(data["status"], "unsafe")
        with self.assertRaises(ValueError):
            evaluate(full, dict(proxy, context="other"))
        with self.assertRaises(ValueError):
            evaluate(full, dict(proxy, scores=proxy["scores"] * 2))
        with self.assertRaises(ValueError):
            evaluate(dict(full, runs=full["runs"] * 2), proxy)
        full["runs"][-1]["seconds"] = float("nan")
        with self.assertRaises(ValueError):
            evaluate(full, proxy)

    def test_updates_on_arrival_and_rejects_a_false_pass_even_after_validation(self):
        full, proxy = experiment(range(7, 0, -1))
        last = full["runs"][-2:]
        del full["runs"][-2:]
        data = evaluate(full, proxy)
        self.assertEqual(data["awaiting_full"], 1)
        self.assertEqual(data["status"], "validated")
        full["runs"].append(dict(last[0], correct=False))
        self.assertEqual(evaluate(full, proxy)["status"], "unsafe")
        full["runs"].append(last[1])
        self.assertEqual(evaluate(full, proxy)["status"], "unsafe")
        proxy["scores"][-1]["correct"] = False
        self.assertEqual(evaluate(full, proxy)["status"], "validated")
