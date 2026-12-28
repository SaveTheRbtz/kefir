from contextlib import redirect_stderr
import csv
import io
import unittest

from zen3_receipts import FORMAL, FORMAL_REVISION, exported, formal_inputs, image_budgets, inventory, render


def run(arm, block=0, **changes):
    row = dict(task="ns", revision=arm, binary=arm * 64, block=block,
               utc=f"2026-12-01T00:00:0{1 if arm == 'b' else 2}+00:00",
               input=inventory()["ns"]["ns"], resource_profile="same",
               report=dict(outcome="accept", checked_declarations=123),
               seconds=8, instructions=1000, peak=200, median=150)
    return "ns", row | changes


def rows(*records):
    return list(csv.DictReader(io.StringIO(render(records, ("a", "b")))))


class Receipts(unittest.TestCase):
    def test_main_grh_images_are_optional_only_as_a_pair(self):
        standard = dict(before16={}, after16={})
        both = dict(standard, before96={}, after96={})
        self.assertEqual(image_budgets(standard, standard), (16,))
        self.assertEqual(image_budgets(both, both), (16, 96))
        for broken in ({}, dict(before16={}), dict(standard, before96={}), dict(both, after32={})):
            with self.subTest(broken=broken), self.assertRaises(ValueError):
                image_budgets(broken, broken)
        with self.assertRaises(ValueError):
            image_budgets(standard, both)

    def test_equal_root_counts_cannot_hide_different_proofs(self):
        source = dict(repo=FORMAL, commit=FORMAL_REVISION, project="example", tree="1" * 40,
                      lean="2" * 40, mathlib="3" * 40, manifest_sha256="4" * 64,
                      targets=["Solution.a", "Solution.b"], config="comparator.json",
                      config_sha256="5" * 64, solution_module="Solution", lean_version="4.33.1",
                      lean4export="6" * 40, sha256="7" * 64, size=123)
        pinned = {"example": dict(source, inputs_sha256=formal_inputs(source), roots="2")}
        row = dict(corpus=FORMAL_REVISION, task="example", config=source["config"],
                   input=source["sha256"], size=123, export=source)
        exported(row, FORMAL, {}, pinned)
        for change in (dict(targets=["Solution.b", "Solution.a"]),
                       dict(targets=["Solution.a", "Solution.c"]), dict(lean="8" * 40),
                       dict(mathlib="9" * 40), dict(manifest_sha256="a" * 64)):
            with self.subTest(change=change), self.assertRaises(ValueError):
                exported(row | dict(export=source | change), FORMAL, {}, pinned)

    def test_order_comes_from_run_times(self):
        for pair in ((run("a"), run("b")), (run("b"), run("a"))):
            first, last = rows(*pair)
            self.assertEqual((first["revision"], last["revision"]), ("b", "a"))
            self.assertEqual((first["block"], first["slot"], last["slot"]), ("1", "1", "2"))

    def test_same_declaration_count_cannot_hide_changed_axioms(self):
        a = dict(outcome="accept", checked_declarations=123, assumed_axioms=["A", "B"],
                 accounting=dict(records=456, work_charged=7), build="a")
        b = dict(a, accounting=dict(records=456, work_charged=9), build="b")
        self.assertEqual(len(rows(run("a", report=a), run("b", report=b))), 2)
        for change in (dict(assumed_axioms=["B", "A"]), dict(accounting=dict(records=450))):
            with self.subTest(change=change), self.assertRaisesRegex(ValueError, "accepted reports differ"):
                rows(run("a", report=a), run("b", report=b | change))

    def test_pending_runs_never_complete_a_different_block(self):
        with redirect_stderr(io.StringIO()) as err:
            self.assertEqual(rows(run("a", 0), run("b", 1)), [])
        self.assertEqual(err.getvalue(), "Pending ns/ns block 1\nPending ns/ns block 2\n")

    def test_ambiguous_records_fail(self):
        for bad in (run("a"), run("c"), run("b", resource_profile="other"),
                    run("b", input="0" * 64), run("b", utc="2026-12-01T00:00:02Z"),
                    run("b", utc="2026-12-01T00:00:01")):
            with self.subTest(record=bad), self.assertRaises(ValueError):
                rows(run("a"), bad)

    def test_timeout_cannot_contribute_partial_measurements(self):
        stop, _ = rows(run("a"), run("b", utc=None, started="2026-12-01T00:00:00+00:00",
                                     status="timeout"))
        self.assertEqual(stop["outcome"], "timeout")
        for key in ("seconds", "instructions", "peak_bytes", "median_bytes", "declarations"):
            self.assertEqual(stop[key], "")
