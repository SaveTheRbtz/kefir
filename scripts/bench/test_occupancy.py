"""Synthetic Windows dispatch recordings, also runnable on Linux."""

import unittest

from windows.occupancy import analyze


class Occupancy(unittest.TestCase):
    def setUp(self):
        # An absolute QPC converted to float would erase every interval here.
        t = 1 << 60
        self.info = dict(start=t, end=t+10, trace_lost=0, buffers_lost=0, gaps=0,
                         switches=3, matched=2, cpu_count=4, cases=[
            dict(name="left", pid=1, start=t+1, end=t+7, switches=2),
            dict(name="right", pid=2, start=t+2, end=t+9, switches=1),
        ])
        self.rows = f"""QPC 10
C 0 2
C 1 3
P 2 {t+2} {t+9}
R {t+2} 12 1 0 0
I {t+3} 12 2 0 0
O {t+8} 12 2 4 0
P 1 {t+1} {t+7}
I {t+1} 11 0 0 0
O {t+5} 11 0 5 5
R {t+5} 11 3 0 0
I {t+5} 11 1 0 0
O {t+7} 11 1 4 0
complete
"""

    def test_overlapping_cases_migration_smt_and_unoccupied_tail(self):
        r = analyze(self.info, self.rows.splitlines())
        self.assertEqual(r["wall_s"], 1)
        self.assertEqual(r["scheduled_s"], 1.1)
        self.assertEqual(r["case_cpu_s"], {"left": .6, "right": .5})
        self.assertEqual(r["logical"], dict(count=4, mean_busy=1.1, occupancy_pct=27.5,
                                            capacity_gap_s=2.9))
        self.assertEqual(r["physical"], dict(count=2, mean_busy=.9, occupancy_pct=45,
                                             capacity_gap_s=1.1))
        self.assertEqual(r["time_at_concurrency_s"], {0: .3, 1: .3, 2: .4})
        self.assertEqual(r["time_at_active_cores_s"], {0: .3, 1: .5, 2: .2})
        self.assertEqual([c["busy_s"] for c in r["by_cpu"].values()], [.4, .2, .5, 0])
        self.assertEqual(r["by_core"][0], dict(cpus=[0, 2], busy_s=.7, occupancy_pct=70, capacity_gap_s=.3,
                                               time_at_concurrency_s={0: .3, 1: .5, 2: .2}))

    def test_pid_reuse_and_exact_switch_at_process_boundary(self):
        info = dict(start=0, end=2, trace_lost=0, buffers_lost=0, gaps=0, cases=[
            dict(name=str(i), pid=7, start=i, end=i+1) for i in range(2)])
        rows = ["QPC 1", "C 0"]
        for i in (1, 0):
            rows.extend([f"P 7 {i} {i+1}", f"I {i} 10 0 0 0", f"O {i+1} 10 0 4 0"])
        r = analyze(info, rows + ["complete"])
        self.assertEqual(r["time_at_concurrency_s"], {1: 2})
        self.assertEqual(r["case_cpu_s"], {"0": 1, "1": 1})

    def test_rejects_missing_coverage_or_inconsistent_metadata(self):
        for key, value in dict(trace_lost=1, buffers_lost=None, gaps=1, matched=1,
                               cpu_count=5, switches=4, cases=[None], start=2.5, end=0).items():
            with self.subTest(key=key), self.assertRaises(ValueError):
                analyze({**self.info, key: value}, self.rows.splitlines())
        for update in [dict(name="right"), dict(pid=3), dict(switches=1)]:
            left, right = self.info["cases"]
            with self.subTest(update=update), self.assertRaises(ValueError):
                analyze(dict(self.info, cases=[{**left, **update}, right]), self.rows.splitlines())

    def test_rejects_topology_corruption_invalid_switches_and_truncation(self):
        t = self.info["start"]
        for old, new in [
            ("QPC 10", "QPC 0"), ("C 1 3", "C 1 2"), ("C 0 2\n", ""),
            ("12 2", "12 0"), (" 12 ", " 11 "),  # simultaneous CPU or thread reuse
            ("12 2 4", "12 3 4"), ("12 2 4", "13 2 4"), ("O ", "I "),
            (f"I {t+3}", f"I {t+1}"), (f"O {t+8}", f"O {t+2}"),
            (f"O {t+7} 11 1 4 0\n", ""), ("complete", ""), ("complete", "complete\nC 4"),
        ]:
            with self.subTest(old=old, new=new), self.assertRaises(ValueError):
                analyze(self.info, self.rows.replace(old, new).splitlines())


if __name__ == "__main__":
    unittest.main()
