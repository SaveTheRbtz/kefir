import unittest

from zen3_pairs import pairs, summarize


def example(name="first", block=1, seconds=(1, 2)):
    return [dict(repo="library", case=name, block=str(block), slot=str(i + 1), revision=arm,
                 image=arm * 64, input="f" * 64, outcome="accept", declarations="15",
                 seconds=str(seconds[i]), instructions=str(10**12), peak_bytes=str(2**31),
                 median_bytes=str(2**30)) for i, arm in enumerate("ab")]


def compare(rows):
    return summarize(pairs(rows, "a", "b")["library"], "a", "b")


class ZenPairs(unittest.TestCase):
    def test_use_whole_matching_passes(self):
        rows = example() + example("second", seconds=(3, 6)) + example(block=2, seconds=(5, 8))
        _, common, first = compare(rows)
        self.assertEqual(common, [1])
        self.assertEqual(first["seconds"]["candidate_mean"], 8)
        self.assertIsNone(first["seconds"]["change_percent_ci95"])
        self.assertEqual(first["instructions"]["baseline_mean"], 2)
        self.assertEqual(first["peak_bytes"]["baseline_mean"], 2)
        _, common, both = compare(rows + example("second", 2, (5, 7)))
        self.assertEqual(common, [1, 2])
        self.assertEqual(both["seconds"]["baseline_mean"], 7)
        self.assertIsNotNone(both["seconds"]["change_percent_ci95"])

    def test_mismatches_and_partial_pairs_fail(self):
        for change in (dict(image="a" * 64), dict(input="0" * 64), dict(declarations="14"),
                       dict(slot="1"), dict(seconds="nan"), dict(revision="c")):
            a, b = example()
            with self.subTest(change=change), self.assertRaises(ValueError):
                compare([a, b | change])
        for rows in (example()[:1], example() * 2, example() + example(block=2)[:1]):
            with self.assertRaises(ValueError):
                compare(rows)

    def test_missing_counter_does_not_change_the_sample(self):
        a, b = example()
        _, common, results = compare([a, b | dict(instructions="")] + example("second"))
        self.assertEqual(common, [1])
        self.assertNotIn("instructions", results)
        self.assertEqual(results["seconds"]["candidate_mean"], 4)

    def test_declines_and_timeouts_exclude_the_case_on_both_sides(self):
        for outcome in ("timeout", "decline", "reject"):
            a, b = example()
            b.update(outcome=outcome, seconds="", instructions="")
            skipped, common, results = compare([a, b])
            self.assertIn("first", skipped)
            self.assertEqual((common, results), ([], {}))
            _, common, results = compare([a, b] + example("second", seconds=(3, 6)))
            self.assertEqual(common, [1])
            self.assertEqual(results["seconds"]["candidate_mean"], 6)
