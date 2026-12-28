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

    def test_prepared_solutions(self):
        pinned = json.loads((self.directory / "published.json").read_bytes())
        self.assertEqual(len(pinned), 27)
        self.assertEqual(len({p["sha256"] for p in pinned.values()}), len(pinned))
        self.assertTrue(pinned.keys() <= self.jobs.keys())
        for name, spec in pinned.items():
            with self.subTest(name=name):
                self.assertRegex(spec["sha256"], r"^[0-9a-f]{64}$")
                self.assertGreater(spec["compressed_bytes"], 0)
                self.assertTrue(spec["url"].startswith("https://math.mit.edu/~drew/"))
                self.assertTrue(spec["url"].endswith("/" + name + ".solution.ndjson.zst"))


if __name__ == "__main__":
    unittest.main()
