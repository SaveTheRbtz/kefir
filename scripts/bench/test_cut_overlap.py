import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import cut_overlap as cuts


class CutOverlap(unittest.TestCase):
    def read(self, rows, first, body):
        with TemporaryDirectory() as tmp:
            path = Path(tmp) / "proof.ndjson"
            path.write_text("".join(json.dumps(r, separators=(",", ":")) + "\n" for r in rows))
            return cuts.interval(path, first, body)

    def test_interval_and_visible_edges(self):
        rows = [
            {"ie": 10}, {"ie": 1, "sort": 0}, {"in": 17},
            {"lam": {"type": 0, "body": 1}, "ie": 2},
            {"ie": 3, "letE": {"type": 1, "value": 2, "body": 0}},
            {"ie": 4, "app": {"arg": 2, "fn": 3}},
            {"ie": 5, "forallE": {"type": 1, "body": 4}},
        ]
        self.assertEqual(self.read(rows, 1, 5), {1: (), 2: (1,), 3: (), 4: (3, 2), 5: ()})

    def test_rejects_gaps_missing_bounds_and_forward_edges(self):
        for rows in ([{"ie": 1}, {"ie": 3}], [{"ie": 2}], [{"ie": 1}],
                     [{"ie": 1}, {"ie": 2, "app": {"fn": 1, "arg": 2}}]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                self.read(rows, 1, 2)

    def test_shared_rows_count_once_and_inherited_splits_do_not_add_origins(self):
        edges = {0: (), 1: (0,), 2: (1,), 3: (1,), 4: (3, 1), 5: (),
                 6: (4,), 7: (2, 6), 8: (7, 2)}
        self.assertEqual(cuts.cuts(edges, 3), ([2, 6], 8))
        row, = cuts.pairs(edges, 3)
        self.assertEqual((row["left_lane"], row["right_lane"]), (0, 2))
        self.assertEqual((row["left_rows"], row["right_rows"], row["shared"]), (3, 5, 2))
        self.assertEqual(row["candidate"], 1)
        self.assertEqual((row["original_lane_rows"], row["left_to_right"], row["right_to_left"]),
                         (8, 6, 6))

    def test_moving_a_cut_can_break_existing_sharing(self):
        # Three cuts share row 0. The first two are already together.
        edges = {0: (), 1: (0,), 2: (1,), 3: (0,), 4: (3,), 5: (4,),
                 6: (0,), 7: (6,), 8: (7,), 9: (2, 5), 10: (9, 8)}
        colocated, pair, _ = cuts.pairs(edges, 4)
        self.assertEqual((colocated["left_lane"], colocated["right_lane"]), (0, 0))
        self.assertEqual(colocated["left_to_right"], colocated["original_lane_rows"])
        self.assertEqual((pair["left"], pair["right"]), (2, 8))
        self.assertEqual((pair["original_lane_rows"], pair["left_to_right"], pair["right_to_left"]),
                         (10, 10, 9))

    def test_all_disjoint_pairs(self):
        edges = {0: (), 1: (0,), 2: (), 3: (2,), 4: (), 5: (4,), 6: (1, 3), 7: (6, 5)}
        rows = list(cuts.pairs(edges, 4))
        self.assertEqual([(r["left"], r["right"]) for r in rows], [(1, 3), (1, 5), (3, 5)])
        self.assertTrue(all(not r["shared"] and not r["candidate"] for r in rows))

    def test_already_colocated_pair_needs_no_move(self):
        edges = {0: (), 1: (0,), 2: (1,), 3: (1,), 4: (3,), 5: (4,), 6: (2, 5)}
        row, = cuts.pairs(edges, 3)
        self.assertEqual(row["shared"], 2)
        self.assertEqual(row["left_lane"], row["right_lane"])
        self.assertEqual(row["candidate"], 0)

    def test_deep_chain_keeps_only_the_first_cut(self):
        edges = {i: (i - 1,) if i else () for i in range(10_000)}
        self.assertEqual(cuts.cuts(edges, 5000), ([4999], 10_000))
        self.assertEqual(list(cuts.pairs(edges, 2)), [])
