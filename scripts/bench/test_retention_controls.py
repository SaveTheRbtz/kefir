import csv
import hashlib
import io
import unittest
from pathlib import Path

from retention_controls import generate


class RetentionControls(unittest.TestCase):
    def test_reproduce_measured_inputs(self):
        with Path(__file__).with_name("evidence").joinpath("retention-pairs.csv").open() as data:
            rows = list(csv.DictReader(data))
        self.assertEqual({(r["kind"], r["outcome"]) for r in rows}, {
            ("global", "accept"), ("local", "accept"),
            ("global", "reject"), ("local", "reject"),
        })
        for r in rows:
            with self.subTest(kind=r["kind"], width=r["width"], repeats=r["repeats"],
                              outcome=r["outcome"]):
                stream = io.StringIO()
                generate(stream, r["kind"], int(r["width"]), int(r["repeats"]),
                         reject=r["outcome"] == "reject")
                raw = stream.getvalue().encode("ascii")
                self.assertEqual(len(raw), int(r["input_bytes"]))
                self.assertEqual(hashlib.sha256(raw).hexdigest(), r["input_sha256"])

    def test_invalid_dimensions(self):
        for args in [("other", 1, 1), ("local", 0, 1), ("global", 1, -1)]:
            with self.assertRaises(ValueError):
                generate(io.StringIO(), *args)
