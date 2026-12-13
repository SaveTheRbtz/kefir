from copy import deepcopy
import unittest

import zen3


def fixture(task="arena"):
    image = dict(source="test", revision=zen3.FORK, budget=16, mode="pgo", lto="fat",
                 opt_level=3, cpu="znver3", profile_sha256="a" * 64, features=[],
                 codegen_units=1, overflow_checks=True, target="x86_64-pc-windows-msvc",
                 allocator="Windows system")
    trial = dict(task=task, source="test", revision=zen3.FORK, block=0, binary="A",
                 budget=16, input="hash", jobs=[2, 22] if task == "arena" else [1, 0],
                 options=["--axiom-policy=allow-all-declared-axioms"], period=0.05, seconds=120, instructions=10**12,
                 peak=4 << 30, median=1 << 30, samples=2400, trace_lost=0, buffers_lost=0,
                 gaps=0, matched=278, resource_profile="standard", mismatches=[],
                 outcomes={"accept": 162, "reject": 116})
    return dict(original=zen3.FORK, current="a" * 40, inputs={task: "hash"},
                images={"A": image}, trials=[trial])


class ZenComparison(unittest.TestCase):
    def test_run_is_observation(self):
        data = fixture()
        self.assertIn("278/278 | 1 | 120.0 | 1.000 | 4.00 | 1.00 |", zen3.render(data))
        second = dict(data["trials"][0], block=1, seconds=122, samples=2440, median=3 << 30)
        data["trials"].append(second)
        line = next(s for s in zen3.render(data).splitlines() if "278/278" in s)
        self.assertIn("2 | 121.0 ± 12.7", line)
        self.assertIn("2.00 ± 12.71", line)

    def test_bad_coverage_or_different_protocol(self):
        for field, value in (("input", "other"), ("matched", 277), ("trace_lost", 1),
                             ("gaps", 3), ("period", 0.1), ("budget", 96),
                             ("mismatches", ["init"]), ("outcomes", {"accept": 278})):
            with self.subTest(field=field), self.assertRaises(ValueError):
                data = fixture()
                data["trials"][0][field] = value
                zen3.render(data)
        for field, value in (("mode", "generate"), ("features", ["cache-stats"]), ("lto", "off"),
                             ("overflow_checks", False), ("profile_sha256", "unchecked")):
            with self.subTest(field=field), self.assertRaises(ValueError):
                data = fixture()
                data["images"]["A"][field] = value
                zen3.render(data)

    def test_no_reuse_or_mixed_binary(self):
        data = fixture()
        data["trials"].append(deepcopy(data["trials"][0]))
        with self.assertRaises(ValueError):
            zen3.render(data)
        data["trials"][1].update(binary="B", block=1)
        data["images"]["B"] = data["images"]["A"]
        with self.assertRaises(ValueError):
            zen3.render(data)

    def test_decline_and_missing_counter(self):
        data = fixture("grh")
        data["images"]["A"]["budget"] = 96
        data["trials"][0].update(budget=96, matched=1, gaps=2, instructions=None,
                                 report={"outcome": "decline", "code": "storage"},
                                 outcomes={"decline": 1})
        self.assertIn("GRH | 1f97d53 | decline | 1 | 120.0 | — |", zen3.render(data))

    def test_standalone_proof_must_read_every_byte(self):
        data = fixture("ns")
        data["bytes"] = {"ns": 123}
        row = data["trials"][0]
        row.update(matched=1, outcomes={"accept": 1}, report={
            "outcome": "accept", "code": "checked", "accounting": {"input_bytes": "122"}
        })
        with self.assertRaises(ValueError):
            zen3.render(data)
        row["report"]["accounting"]["input_bytes"] = "123"
        self.assertIn("NS | 1f97d53 | accept", zen3.render(data))

    def test_no_edits_outside_section(self):
        current = f"title\n{zen3.START}\nold\n{zen3.END}\nbody\n"
        section = zen3.render(fixture())
        updated = zen3.update(current, section)
        self.assertEqual(updated, f"title\n{section}\nbody\n")
        self.assertEqual(zen3.update(updated, section), updated)
        for text in (current + current, current.replace(zen3.END, ""), zen3.END + zen3.START):
            with self.assertRaises(ValueError):
                zen3.update(text, section)
