import unittest

from retrospective import at_control_rate, experiments, review


class RetrospectiveTests(unittest.TestCase):
    def test_price_instructions_within_each_pair(self):
        # Both runs save 100 CPU-s at their own control rate, even
        # though the two controls use different rates and count units.
        blocks = [({"cpu": 800, "ins": "8"}, {"cpu": 730, "ins": "7"}),
                  ({"cpu": 600, "ins": "1200000000"}, {"cpu": 530, "ins": "1000000000"})]
        priced, residual = at_control_rate(blocks)
        self.assertEqual(priced, [(800, 700), (600, 500)])
        self.assertEqual(residual, {"mean": 30, "mean_ci95": [30, 30]})
        blocks[0][1]["ins"] = ""
        self.assertIsNone(at_control_rate(blocks))

    def test_share_duration_without_dividing_the_effect(self):
        def run(key, wall, cpu):
            return dict(key=key, wall=wall, cpu=cpu, ins=None, peak=None)

        # Each control belongs to two comparisons in the same block.
        a = [run(k, 100, 800) for k in ("a1", "a2")]
        b = [run(k, 95, 700) for k in ("b1", "b2")]
        c = [run(k, 110, 850) for k in ("c1", "c2")]
        first, second = review({"b": "reuse", "c": "layout"},
                               {"b": list(zip(a, b)), "c": list(zip(a, c))})
        self.assertEqual(first["seconds"], 290)
        self.assertEqual(second["seconds"], 320)
        self.assertEqual(first["wall_margin"], "clear")
        self.assertEqual(first["cpu_margin"], "clear")
        self.assertEqual(second["wall"], "higher")
        self.assertIsNone(first["ins"])
        self.assertIsNone(second["peak"])

    def test_first_two_days_and_followups(self):
        axes, pairs = experiments()
        keys = [x["key"] for blocks in pairs.values() for pair in blocks for x in pair]
        self.assertEqual((len(pairs), len(keys), len(set(keys))), (80, 556, 500))
        rows = list(review(axes, pairs))
        self.assertAlmostEqual(sum(x["seconds"] for x in rows) / 60, 1042.30, places=2)
        self.assertEqual({x["name"] for x in rows if x["cpu_margin"] == "clear"},
                         {"1041B", "1350B"})
        self.assertEqual({x["name"] for x in rows if x["wall_margin"] == "clear"},
                         {"1350B"})
        cuts = [x for x in rows if x["ins"] == "lower"]
        self.assertEqual(len(cuts), 47)
        short = [x for x in cuts if x["fixed"][0.05] == "short"]
        self.assertEqual(len(short), 43)
        self.assertAlmostEqual(sum(x["seconds"] for x in short) / 60, 590.16, places=2)
        self.assertEqual({x["name"] for x in cuts if x["residual"] == "higher"},
                         {"120B", "405B", "857B"})
