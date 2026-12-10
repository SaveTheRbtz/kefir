import unittest

from variation import estimate, summarize


def run(seconds, count=100, sha="build"):
    rows = [dict(name=n, seconds=seconds / 2, counts={"instructions": count // 2},
                 outcome="accept") for n in ("first", "second")]
    return dict(checker_sha256=sha, cases=2, arena="revision", jobs=2, results=rows,
                elapsed_seconds=seconds, counts={"instructions": count},
                system_counters={"reads": dict(value=count, unit="MiB")})


class VariationTests(unittest.TestCase):
    def test_one_pair_has_no_measured_interval(self):
        summary = summarize([(run(10), run(9))])
        self.assertIsNone(summary["suite"]["elapsed_seconds"]["difference_ci95"])
        self.assertIsNone(summary["by_case"]["first"]["seconds"]["change_percent_ci95"])

    def test_whole_runs_are_paired_and_rates_use_their_own_times(self):
        pairs = [(run(100), run(100 + d)) for d in (-10, 0, 10)]
        summary = summarize(pairs)
        wall = summary["suite"]["elapsed_seconds"]
        self.assertEqual((summary["pairs"], wall["difference"], wall["candidate_sd"]), (3, 0, 10))
        # Two-sided t interval: df=2, sample SD=10, n=3.
        low, high = wall["difference_ci95"]
        self.assertAlmostEqual(low, -24.84, places=2)
        self.assertAlmostEqual(high, 24.84, places=2)
        rates = summary["suite"]["system_counters"]["reads"]["per_second"]
        self.assertAlmostEqual(rates["candidate_mean"], (100/90 + 1 + 100/110)/3)
        self.assertEqual(summary["suite"]["counts"]["instructions"]["difference_ci95"], [0, 0])

    def test_log_ratio_and_zero_counts(self):
        proportional = estimate([(10, 11), (20, 22)])
        for bound in proportional["change_percent_ci95"]:
            self.assertAlmostEqual(bound, 10)
        zero = estimate([(0, 0), (0, 0)])
        self.assertEqual(zero["difference_ci95"], [0, 0])
        self.assertNotIn("change_percent", zero)

    def test_different_corpus_or_changing_executable_rejected(self):
        different = run(9)
        different["arena"] = "other revision"
        with self.assertRaises(ValueError):
            summarize([(run(10), different)])
        with self.assertRaises(ValueError):
            summarize([(run(10), run(9)), (run(10), run(8, sha="other build"))])

    def test_reused_observation_rejected(self):
        baseline = dict(run(10), run_id="baseline")
        with self.assertRaises(ValueError):
            summarize([(baseline, run(9)), (baseline, run(11))])
