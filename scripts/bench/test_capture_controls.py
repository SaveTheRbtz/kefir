import csv
import hashlib
import io
import unittest
from pathlib import Path

from capture_controls import generate


class CaptureControls(unittest.TestCase):
    def test_reproduce_measured_inputs(self):
        with (Path(__file__).parent / "evidence" / "bindings-share.csv").open() as data:
            inputs = {(int(r["width"]), int(r["n"]), r["sha256"]) for r in csv.DictReader(data)}
        self.assertTrue(inputs)
        for width, count, digest in sorted(inputs):
            with self.subTest(width=width, count=count):
                output = io.StringIO()
                generate(output, width, count)
                self.assertEqual(hashlib.sha256(output.getvalue().encode()).hexdigest(), digest)

    def test_invalid_dimensions(self):
        for args in [(1, 2), (32, 2), (2, 0), (8, 1), (2, 3)]:
            with self.subTest(args=args), self.assertRaises(ValueError):
                generate(io.StringIO(), *args)
