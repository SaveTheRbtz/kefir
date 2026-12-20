import unittest

from retrospective import (PROOFS, at_control_rate, balance, build_transfer, complete_review, deadline,
                           experiments, followup_pairs, followups, matches, review, transfer)


class RetrospectiveTests(unittest.TestCase):
    def test_proof_subset_is_excluded_from_the_prediction_target(self):
        # Selecting 80 of 100 instructions hides an increase in the other 20.
        a = dict(ins=100, proofs={"std": 20, "cslib": 60})
        b = dict(ins=94, proofs={"std": 12, "cslib": 60})
        c = dict(ins=104, proofs={"std": 20, "cslib": 60})
        blocks = [(a, b), (a, c)]
        selected, rest, error = transfer(blocks, ["std", "cslib"])
        self.assertEqual((selected["mean"], rest["mean"]), (-5, 15))
        # Both pairs differ by 20 pp. Subtracting confidence limits would miss this.
        self.assertEqual(error["mean_ci95"], [-20, -20])
        for names in ([], ["std", "std"]):
            with self.assertRaises(ValueError):
                transfer(blocks, names)
        with self.assertRaisesRegex(ValueError, "subtotal"):
            transfer([(a, dict(b, ins=72))], ["std", "cslib"])
        for pairs in followups()[1].values():
            self.assertEqual(len(transfer(pairs, PROOFS)), 3)

    def test_mixed_reader_saves_instructions_on_two_proofs_but_loses_on_the_rest(self):
        proofs = ["std", "cslib"]
        selected, rest, error = transfer(followups()[1]["1542B"], proofs)
        self.assertLess(selected["mean_ci95"][1], 0)
        self.assertGreater(rest["mean_ci95"][0], 0)
        self.assertAlmostEqual(error["mean"], -0.500, places=3)

    def test_shorter_checks_can_observe_less_other_work_at_the_same_load(self):
        a = dict(wall=10, cpu=60, other=10)
        b = dict(wall=8, cpu=52, other=8)
        parts = balance([(a, b), (a, b)])
        self.assertEqual(parts["wall"]["mean"], -2)
        self.assertEqual(parts["checker"]["mean"], -1)
        self.assertEqual(parts["other"]["mean"], -0.25)
        self.assertEqual(parts["remaining"]["mean"], -0.75)
        self.assertEqual(parts["other_cpus"]["mean_ci95"], [0, 0])
        with self.assertRaisesRegex(ValueError, "host measurement"):
            balance([(a, dict(b, other=None))])

    def test_unused_capacity_is_computed_within_each_run(self):
        a = dict(wall=10, cpu=60, other=10)
        parts = balance([(a, dict(a, cpu=64, other=6)), (a, dict(a, cpu=56, other=14))])
        self.assertGreater(parts["checker"]["mean_ci95"][1], 0)
        self.assertEqual(parts["remaining"]["mean_ci95"], [0, 0])
        for blocks in complete_review()[1].values():
            result = balance(blocks)
            self.assertAlmostEqual(result["wall"]["mean"], sum(
                result[k]["mean"] for k in ("checker", "other", "remaining")))

    def test_speeding_up_the_last_phase_relaxes_both_bounds_once(self):
        # Removing 160 CPU-s leaves 20 CPU-s to find elsewhere. At second
        # 48 there also isn't time to run the remaining 160 CPU-s on 8 CPUs.
        self.assertEqual(deadline(660, 48, 320, 2), (20, 8, 68))
        self.assertEqual(deadline(660, 32, 320, 2), (20, -8, 62.5))
        self.assertEqual(deadline(660, 48, 320, 1), (180, 28, 88))
        for factor in (0, float("inf"), float("nan")):
            with self.assertRaises(ValueError):
                deadline(660, 48, 320, factor)

    def test_build_transfer_requires_the_same_proof_sources_and_report(self):
        def trial(group, recipe, value):
            return [dict(group=group, recipe=recipe, contrast="AB", order=order, block=i,
                         case="std", proof="proof", base_source="old", source="new",
                         base_image=recipe + "1", image=recipe + "2", base_report="x",
                         report="y", base_ins=100, ins=value) for i, order in enumerate(("AB", "BA"))]

        quick = trial("first", "O2", 95)
        optimized = trial("release", "PGO", 104)
        rows = quick + optimized
        self.assertEqual(build_transfer(rows + trial("repeat", "O2", 95), "ins"),
                         {("lower", "higher"): 1})
        self.assertEqual(build_transfer(rows + trial("repeat", "O2", 101), "ins"),
                         {("uncertain", "higher"): 1})
        for key in ("proof", "source", "base_source"):
            with self.assertRaisesRegex(ValueError, "unmatched"):
                build_transfer(quick + [dict(r, **{key: "other"}) for r in optimized], "ins")
        for key in ("base_report", "report", "base_image", "image", "order"):
            with self.assertRaises(ValueError):
                build_transfer(rows[:-1] + [dict(rows[-1], **{key: "changed"})], "ins")
        with self.assertRaisesRegex(ValueError, "reverse order"):
            build_transfer(rows[:-1], "ins")
        with self.assertRaisesRegex(ValueError, "duplicate"):
            build_transfer(rows + quick, "ins")

    def test_search_keeps_the_control_and_proof(self):
        rows = list(matches(["1446", "std"]))
        self.assertEqual({(row[1], row[3].split()[-1]) for row in rows},
                         {("layout", "A→B"), ("primitive", "C→B")})
        self.assertEqual(len(list(matches(["1446", "scalar"]))), 1)
        rows = list(matches(["1195", "application"]))
        self.assertEqual({row[3].split()[0] for row in rows if row[0] == "1195"}, {"std", "cslib"})
        self.assertEqual([(r[0], r[4]) for r in matches(["arena", "1487E"])], [("1487E", 4)])
        # Comparing the same executable with its extended compiler isolates
        # code generation. Comparing with the control also changes the algorithm.
        self.assertEqual({(r[1], r[3].split()[-1]) for r in matches(["1531", "cslib"])},
                         {("combined", "1489→1531"), ("codegen", "1523→1531")})
        self.assertEqual(list(matches(["unknown probe"])), [])

    def test_early_screens_follow_images_instead_of_arm_letters(self):
        self.assertEqual([r[3] for r in matches(["122B", "init"])], ["init screen 126C"])
        shared = list(matches(["903", "screen"]))
        self.assertEqual(shared, list(matches(["857", "screen"])))
        self.assertEqual(len(shared), 2)
        self.assertIn("invalid accounting", next(matches(["1210B", "Arena"]))[2])

    def test_followups_need_complete_blocks_and_matching_images(self):
        rows = [dict(group="set", block=str(i), order=order, arm=arm, build=arm,
                     wall_s=100, cpu_s=700, ins=1, peak_kib=2, experiment="123")
                for i, order in enumerate(("AB", "BA")) for arm in order]
        self.assertEqual(len(followup_pairs(rows)["123B"]), 2)
        with self.assertRaisesRegex(ValueError, "duplicate"):
            followup_pairs(rows + [rows[0]])
        with self.assertRaisesRegex(ValueError, "incomplete"):
            followup_pairs(rows[:-1])
        with self.assertRaisesRegex(ValueError, "mixed executable"):
            followup_pairs(rows[:-1] + [dict(rows[-1], build="C")])

    def test_followups_are_separate_from_the_original_review(self):
        axes, pairs = followups()
        keys = [x["key"] for blocks in pairs.values() for pair in blocks for x in pair]
        self.assertEqual((len(pairs), len(keys), len(set(keys))), (16, 72, 66))
        self.assertEqual(len(pairs["1487E"]), 4)
        self.assertTrue(set(experiments()[1]).isdisjoint(pairs))
        results = {row["name"]: row for row in review(axes, pairs)}
        self.assertEqual(results["1487E"]["fixed"][0.1], "short")
        self.assertEqual(results["1487E"]["cpu_margin"], "clear")
        all_axes, all_pairs = complete_review()
        self.assertEqual(len(all_axes), len(all_pairs))
        runs = {x["key"] for blocks in all_pairs.values() for pair in blocks for x in pair}
        self.assertEqual(len(runs), 500 + len(set(keys)))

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
