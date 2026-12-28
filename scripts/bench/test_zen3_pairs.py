import csv
import unittest

from zen3_pairs import (
    CANDIDATE, CURRENT, PARENT, coverage, inventory, load_pairs, math_progress,
    pairs, project_totals, readmes, replace_section, summarize, verdict_changes,
)


def example(name="first", block=1, seconds=(1, 2)):
    return [dict(repo="library", case=name, block=str(block), slot=str(i + 1), revision=arm,
                 image=arm * 64, input="f" * 64, outcome="accept", declarations="15",
                 seconds=str(seconds[i]), instructions=str(10**12), peak_bytes=str(2**31),
                 median_bytes=str(2**30)) for i, arm in enumerate("ab")]


def compare(rows):
    return summarize(pairs(rows, "a", "b")["library"], "a", "b")


class ZenPairs(unittest.TestCase):
    def test_complete_formal_passes(self):
        groups, a, b = load_pairs(CURRENT.parent / "zen3-formal.csv", "f052539", "1b9a59a")
        repo = "anthropics/formal-math"
        self.assertEqual(set(groups), {repo})
        self.assertEqual(groups[repo].keys(), inventory()[repo].keys())
        excluded, blocks, results = summarize(groups[repo], a, b)
        self.assertFalse(excluded)
        self.assertEqual(blocks, [1, 2, 3, 4])
        self.assertAlmostEqual(results["seconds"]["candidate_mean"], 64.019, places=3)
        self.assertIn("instructions", results)

    def test_published_readmes_match_verified_pairs(self):
        groups, a, b = load_pairs(CURRENT, PARENT, CANDIDATE)
        self.assertNotIn("grh", groups)
        table = coverage(groups, a, b, measured_only=True)
        self.assertNotIn("| GRH |", table)
        self.assertIn("| Arena | 1/1 | 1 | 4 |", table)
        self.assertIn("| Navier–Stokes | 1/1 | 1 | 4 |", table)
        for path, expected in readmes(groups, a, b).items():
            self.assertEqual(path.read_text(), expected, f"refresh {path.name} with zen3_pairs.py --write")
        with self.assertRaisesRegex(ValueError, "README revisions"):
            readmes(groups, b, a)

    def test_arena_counters_cover_both_revisions_of_each_pass(self):
        folder = CURRENT.parent
        groups, a, b = load_pairs(folder / "zen3-refresh.csv", "83add0d", "f052539")
        with (folder / "zen3-arena-members.csv").open(newline="") as fp:
            rows = list(csv.DictReader(fp))
        self.assertEqual(len(rows), 278)
        self.assertEqual(len({row["case"] for row in rows}), 278)
        passes = groups["arena"]["arena"]
        self.assertEqual(set(passes), {1, 2, 3, 4})
        for block, pair in passes.items():
            for label, rev in (("A", a), ("B", b)):
                key = f"{label}{block}_instructions"
                total = sum(int(row[key]) for row in rows)
                self.assertEqual(total, int(pair[rev]["instructions"]))

    def test_progress_counts_declines_but_sums_only_common_successes(self):
        source = next(k for k, v in inventory()["openai/math"].items() if not v)
        rows = example("Schanuel") + example("Schanuel", 2, (50, 60)) + example(source, 1, (4, 6))
        rows += example("ClassicalABC")
        rows[-1].update(outcome="timeout", seconds="", instructions="")
        progress = math_progress(pairs(rows, "a", "b")["library"], "a", "b")
        self.assertIn("2 published, 1 built from source", progress)
        self.assertIn("**2 of 3**", progress)
        self.assertIn("**5.00 → 8.00 s** (one pass)", progress)
        self.assertNotIn("including ERH", progress)
        empty = math_progress(pairs(rows[-2:], "a", "b")["library"], "a", "b")
        self.assertNotIn("Total time", empty)
        self.assertIn("No paired results", math_progress({}, "a", "b"))

    def test_changed_outcomes_are_visible_outside_the_timed_subset(self):
        rows = example("first") + example("first", 2) + example("second") + example("same")
        rows[0].update(outcome="decline")
        rows[3].update(outcome="decline")
        rows[4].update(outcome="timeout")
        rows[6].update(outcome="decline")
        rows[7].update(outcome="decline")
        self.assertEqual(verdict_changes(pairs(rows, "a", "b"), "a", "b"), [
            "library / first (accept → decline)",
            "library / first (decline → accept)",
            "library / second (timeout → accept)",
        ])

    def test_refresh_is_scoped_and_requires_unambiguous_markers(self):
        start, end = "<!-- paired:start -->", "<!-- paired:end -->"
        text = f"before\n{start}\nold\n{end}\nafter"
        self.assertEqual(replace_section(text, "paired", "new"), text.replace("old", "new"))
        for invalid in [start, end + start, text + text]:
            with self.assertRaises(ValueError):
                replace_section(invalid, "paired", "new")

    def test_full_denominators_even_before_first_check(self):
        inputs = inventory()
        self.assertEqual({name: len(v) for name, v in inputs.items()}, {
            "arena": 1, "grh": 1, "ns": 1, "openai/math": 456, "anthropics/formal-math": 10,
            "anthropics/fermats-last-theorem": 1, "lsernau/grh-lean": 2,
            "AndrewVSutherland/alpoge-anon-claude": 56,
        })
        self.assertEqual(sum(bool(d) for d in inputs["openai/math"].values()), 27)
        formal = "anthropics/formal-math"
        name = next(iter(inputs[formal]))
        rows = [r | dict(repo=formal) for r in example(name)]
        table = coverage(pairs(rows, "a", "b"), "a", "b")
        self.assertIn(f"| {formal} | 1/10 | 1 | 1 | 1.00 → 2.00 | — |", table)
        self.assertIn("| openai/math | 0/456 | 0 | 0 | — | — |", table)

    def test_pool_projects_over_complete_passes_only(self):
        rows = example("first", seconds=(10, 12)) + example("first", 2, (90, 60))
        rows += [r | dict(repo="another", peak_bytes=str(5 << 30))
                 for r in example("second", seconds=(15, 18))]
        rows += [r | dict(repo="openai/math") for r in example("separate")]
        rows += [r | dict(repo="arena", outcome="matched") for r in example("arena")]
        rows += example("failed")
        rows[-1].update(outcome="decline")
        rows[0].update(outcome="decline")
        groups = pairs(rows, "a", "b")
        count, runs = project_totals([groups["library"], groups["another"]], "b")
        self.assertEqual(count, "2/3")
        self.assertEqual(runs, [dict(seconds=30, instructions=2 * 10**12, peak=5 << 30)])
        self.assertEqual(project_totals([groups["openai/math"]], "b"),
                         ("1/1", [dict(seconds=2, instructions=10**12, peak=2 << 30)]))
        groups["another"]["second"][1]["b"]["instructions"] = ""
        _, runs = project_totals([groups["library"], groups["another"]], "b")
        self.assertEqual(runs, [dict(seconds=30, instructions=None, peak=5 << 30)])

    def test_matching_each_other_is_insufficient_for_published_files(self):
        for repo, name in (("library", "flt"), ("openai/math", "flt"),
                           ("anthropics/fermats-last-theorem", "flt"),
                           ("openai/math", "ExtendedRiemannHypothesis")):
            rows = [r | dict(repo=repo) for r in example(name)]
            with self.subTest(repo=repo, name=name), self.assertRaises(ValueError):
                coverage(pairs(rows, "a", "b"), "a", "b")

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

    def test_peak_is_the_mean_of_complete_pass_maxima(self):
        rows = example() + example("second") + example(block=2) + example("second", 2)
        for row, gib in zip(rows, [1, 4, 6, 1, 2, 3, 1, 2], strict=True):
            row["peak_bytes"] = str(gib << 30)
        _, _, results = compare(rows)
        self.assertEqual(results["peak_bytes"]["baseline_mean"], 4)
        self.assertEqual(results["peak_bytes"]["candidate_mean"], 3.5)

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
