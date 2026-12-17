from contextlib import redirect_stderr
import csv
import io
import unittest

from zen3_receipts import inventory, render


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
    def test_order_comes_from_run_times(self):
        for pair in ((run("a"), run("b")), (run("b"), run("a"))):
            first, last = rows(*pair)
            self.assertEqual((first["revision"], last["revision"]), ("b", "a"))
            self.assertEqual((first["block"], first["slot"], last["slot"]), ("1", "1", "2"))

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
