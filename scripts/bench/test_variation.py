from io import BytesIO, StringIO
import json
from threading import Barrier
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch

import arena
import variation
from variation import estimate, summarize


def run(seconds, count=100, sha="build"):
    rows = [dict(name=n, seconds=seconds / 2, counts={"instructions": count // 2},
                 outcome="accept") for n in ("first", "second")]
    return dict(checker_sha256=sha, cases=2, arena="revision", jobs=2, results=rows,
                elapsed_seconds=seconds, counts={"instructions": count},
                system_counters={"reads": dict(value=count, unit="MiB")})


class VariationTests(unittest.TestCase):
    def test_old_intel_control_requires_an_explicit_accounting_comparison(self):
        def measure(*profiles, allow=True):
            args = SimpleNamespace(jobs=1, proof_threads=None, allocator_env=[], system_events="",
                                   allow_accounting_changes=allow)
            rows = [dict(outcome="accept", counts={}, accounting_changes={}, resource_profile=p)
                    for p in profiles]
            with patch.object(arena, "run_files", return_value=(rows, 1)):
                return arena.measure(args, [], {}, [], "build", {"meta": {"git_revision": "r"}})

        old = arena.STANDARD_PROFILES[28]
        self.assertEqual(measure(old)["resource_profile"], old)
        with self.assertRaises(ValueError):
            measure(old, allow=False)
        with self.assertRaises(ValueError):
            measure(old, arena.INTEL_PROFILE)
        with self.assertRaises(ValueError):
            measure(arena.ZEN3_PROFILE)

    def test_fresh_measurement_sums_work_across_overlapping_checks(self):
        args = SimpleNamespace(jobs=2, proof_threads=None,
                               allocator_env=[], system_events="")
        rows = [dict(outcome="accept", resource_profile=arena.INTEL_PROFILE, accounting_changes={},
                     counts={"instructions": n}, coverage_percent={"instructions": 100})
                for n in (6_000_000_000, 12_000_000_000)]
        with (patch.object(arena, "run_files", return_value=(rows, 2)),
              patch.object(arena, "monotonic", side_effect=(10, 12))):
            result = arena.measure(args, [], {}, ["instructions"], "build", {"meta": {"git_revision": "r"}})
        self.assertEqual(result["elapsed_seconds"], 2)
        self.assertEqual(result["virtual_cpu_seconds"], {"instructions": 3})
        self.assertEqual([r["virtual_cpu_seconds"]["instructions"] for r in result["results"]], [1, 2])

    def test_arena_virtual_time_tracks_work_independently_of_elapsed_and_task_time(self):
        def observed(wall, virtual):
            report = run(wall, virtual * 6_000_000_000)
            for row in [report, *report["results"]]:
                counts = row["counts"]
                counts["instructions:u"] = counts["instructions"] // 2
                counts["task-clock"] = wall * 1000 if row is report else wall * 500
            return report

        blocks = [(observed(4, 8), observed(5, 6)), (observed(6, 12), observed(7, 10))]
        result = summarize(blocks, selected_cases=["first"])
        suite = result["suite"]
        self.assertEqual(suite["elapsed_seconds"]["difference"], 1)
        self.assertEqual(suite["task_clock_seconds"]["difference"], 1)
        times = suite["virtual_cpu_seconds"]
        self.assertEqual(times["instructions"]["difference_ci95"], [-2, -2])
        self.assertEqual(times["instructions:u"]["difference_ci95"], [-1, -1])
        case = result["by_case"]["first"]["virtual_cpu_seconds"]
        self.assertEqual(case, result["selected_cases"]["virtual_cpu_seconds"])
        self.assertEqual(case["instructions"]["candidate_mean"], 4)

    def test_virtual_time_never_substitutes_a_different_clock(self):
        rows = [[{"counts": {"task-clock": 1000, "instructions": 0, "instructions:u": 6_000_000_000}}]]
        times = variation.counter_times(rows, variation.absolute_estimate)
        self.assertEqual(set(times["virtual_cpu_seconds"]), {"instructions:u"})
        self.assertEqual(times["virtual_cpu_seconds"]["instructions:u"]["mean"], 1)
        self.assertNotIn("virtual_cpu_seconds", variation.counter_times(
            [[{"counts": {"task-clock": 1000}}]], variation.absolute_estimate))

    def test_clock_table_preserves_paired_changes_with_opposing_clocks(self):
        # The two builds have variable totals but the differences are constant.
        blocks = [(run(4, 48_000_000_000), run(5, 36_000_000_000)),
                  (run(6, 72_000_000_000), run(7, 60_000_000_000))]
        table = variation.clock_table(summarize(blocks, selected_cases=["second"]))
        lines = [" ".join(line.split()) for line in table.splitlines()]
        self.assertIn("95% CI (n = 2)", lines[0])
        self.assertTrue(lines[2].startswith("Suite Elapsed ") and lines[2].endswith(" 1.000 ± 0.000"))
        self.assertTrue(lines[3].startswith("Suite Virtual ") and lines[3].endswith(" -2.000 ± 0.000"))
        self.assertTrue(lines[5].startswith("second Virtual ") and lines[5].endswith(" -1.000 ± 0.000"))
        self.assertNotIn("first", table)

    def test_clock_table_keeps_submillisecond_variation_and_changes(self):
        baseline = run(6, 6_000_000_000)
        variant = run(6, 6_000_120_000)
        repeated = summarize([[baseline], [variant]], repeated=True)
        self.assertIn("1.00001 ± 0.00013", variation.clock_table(repeated))
        paired = summarize([[variant, baseline]])
        self.assertIn("-0.000020", variation.clock_table(paired))

    def test_clock_cli_defaults_to_mathlib_and_preserves_full_json(self):
        report = run(8, 12_000_000_000)
        report["results"][0]["name"] = "mathlib"
        for row in [report, *report["results"]]:
            row["counts"] = {"instructions:u": row["counts"]["instructions"], "task-clock": 4000}
        with TemporaryDirectory() as tmp:
            path, out = Path(tmp) / "run.json", Path(tmp) / "summary.json"
            path.write_text(json.dumps(report))
            args = ["variation.py", "--run", str(path), "--clocks", "--output", str(out)]
            with patch("sys.argv", args), patch("sys.stdout", new_callable=StringIO) as stdout:
                variation.main()
            table = stdout.getvalue()
            self.assertIn("n = 1, no interval", table)
            self.assertIn("mathlib Virtual (user) 1.000", " ".join(table.split()))
            self.assertIn("Task CPU", table)
            self.assertEqual(table.count("Virtual"), 2)
            self.assertNotIn("second", table)
            self.assertIn("second", json.loads(out.read_text())["by_case"])

    def test_target_margin_keeps_the_baseline_in_its_block(self):
        # Each pair beats the halfway point by 2 s despite variable load.
        blocks = [[dict(run(t), cpus="0,2", child_cpu_seconds=2 * (t - 5)) for t in times]
                  for times in [(100, 78), (120, 88), (110, 83)]]
        margin = summarize(blocks, target=(60, .5))["suite"]["target_margin"]
        self.assertEqual(margin["elapsed_seconds"]["mean_ci95"], [2, 2])
        self.assertEqual(margin["cpu_service_floor_seconds"]["mean_ci95"], [4.5, 4.5])
        # Different CPU grants have no common service floor.
        for a, b in blocks:
            b["cpus"] = "0,1,2"
        margin = summarize(blocks, target=(60, 1))["suite"]["target_margin"]
        self.assertNotIn("cpu_service_floor_seconds", margin)
        self.assertEqual(margin["elapsed_seconds"]["mean"], -23)

    def test_target_margin_needs_valid_inputs_and_repeats_for_an_interval(self):
        blocks = [[run(50), run(60)]]
        self.assertNotIn("target_margin", summarize(blocks)["suite"])
        margin = summarize(blocks, target=(60, .5))["suite"]["target_margin"]
        self.assertEqual(margin["elapsed_seconds"]["mean"], -5)
        self.assertIsNone(margin["elapsed_seconds"]["mean_ci95"])
        self.assertNotIn("cpu_service_floor_seconds", margin)
        for target in [(0, .5), (float("inf"), .5), (60, 0), (60, 2), (60, float("nan"))]:
            with self.subTest(target=target), self.assertRaisesRegex(ValueError, "positive finite"):
                summarize(blocks, target=target)
        with self.assertRaisesRegex(ValueError, "paired"):
            summarize([[run(50)]], repeated=True, target=(60, 1))
        with self.assertRaisesRegex(ValueError, "paired"):
            summarize([blocks[0] * 2], crossed=True, target=(60, 1))

    def test_crossed_changes_keep_the_block_covariance(self):
        # The isolated effect varies by 18 s, the interaction is constant.
        blocks = [[run(t, 100 + 2*t, k) for k, t in zip("abcd", times)]
                  for times in [(12, 10, 6, 5), (24, 4, 23, 4)]]
        for a, b, c, d in blocks:
            b["cache_stats"] = {"new": {"hits": 3, "misses": 2}}
            d["cache_stats"] = {"new": {"hits": 1, "misses": 4}}
            for report in (a, b, c, d):
                report["results"][1]["start_seconds"] = 0
        report = summarize(blocks, crossed=True, selected_cases=["second"])
        self.assertEqual(report["arms"]["both"]["checker_sha256"], "d")
        suite = report["suite"]
        elapsed = suite["elapsed_seconds"]
        self.assertEqual(elapsed["without_second"]["mean"], -11)
        self.assertEqual(elapsed["with_second"]["mean"], -10)
        self.assertEqual(elapsed["interaction"], {"mean": 1, "mean_ci95": [1, 1]})
        self.assertTrue(variation.clock_table(report).splitlines()[2].endswith("1.000 ± 0.000"))
        self.assertEqual(suite["counts"]["instructions"]["interaction"]["mean"], 2)
        self.assertEqual(report["selected_cases"]["counts"]["instructions"]["interaction"]["mean"], 1)
        parts = report["selected_cases"]["timeline_seconds"]
        self.assertEqual(parts["after_last_finish"]["interaction"]["mean_ci95"], [.5, .5])
        self.assertNotIn("elapsed_change_seconds", suite)
        hits = suite["cache_efficiency"]["new"]["hit_percent"]
        self.assertEqual((hits["first_mean"], hits["both_mean"]), (60, 20))
        self.assertNotIn("interaction", hits)

    def test_crossed_reports_need_four_independent_runs_in_each_block(self):
        block = [run(t) for t in (4, 5, 6, 7)]
        elapsed = summarize([block], crossed=True)["suite"]["elapsed_seconds"]
        self.assertIsNone(elapsed["interaction"]["mean_ci95"])
        with self.assertRaisesRegex(ValueError, "4 run"):
            summarize([block[:3]], crossed=True)
        with self.assertRaisesRegex(ValueError, "appears more than once"):
            summarize([[dict(r, run_id="same") for r in block]], crossed=True)
        with self.assertRaisesRegex(ValueError, "changed within"):
            summarize([block, [*block[:3], run(8, sha="other")]], crossed=True)

    def test_crossed_cli_selects_treatments_by_name_and_preserves_logical_order(self):
        with TemporaryDirectory() as tmp:
            path = Path(tmp)
            # Different execution orders, same interaction (6 - 9) - (7 - 8).
            trial = {name: run(t, sha=name) for name, t in zip("DCBA", [6, 9, 7, 8])}
            (path / "batch").write_text(json.dumps({"trials": [trial]}))
            for name, row in trial.items():
                (path / name).write_text(json.dumps(dict(row, elapsed_seconds=row["elapsed_seconds"] + 1)))
            args = ["variation.py", "--batch", str(path / "batch"), "--cross-arms", *"ABCD",
                    "--cross", *(str(path / k) for k in "ABCD"), "--output", str(path / "out")]
            with patch("sys.argv", args), patch("builtins.print"):
                variation.main()
            report = json.loads((path / "out").read_text())
        self.assertEqual(report["blocks"], 2)
        self.assertEqual(report["suite"]["elapsed_seconds"]["interaction"]["mean_ci95"], [-2, -2])

    def test_interval_summary_is_not_an_extra_observation(self):
        data = ("0.25;9007199254740993;;instructions;200;100.00;;\n"
                "0.25;200.00;msec;task-clock;200;100.00;;\n"
                "0.29;6;;instructions;32;98.00;;\n"
                "0.29;32.01;msec;task-clock;32;100.00;;\n"
                "summary;9007199254740999;;instructions;232;99.70;;\n"
                "summary;232.00;msec;task-clock;232;100.00;;\n")
        events = ["instructions", "task-clock"]
        counts, coverage, samples = arena.interval_counts(StringIO(data), events)
        self.assertEqual(counts, {"instructions": 9007199254740999, "task-clock": 232.0})
        self.assertEqual(coverage["instructions"], 99.7)
        self.assertEqual([row["end_seconds"] for row in samples], [0.25, 0.29])
        self.assertEqual(samples[1]["coverage_percent"]["instructions"], 98)
        for bad in (data.split("summary")[0], data[data.index("summary"):],
                    data.replace("0999", "0998"), data.replace("32.01", "32.99"),
                    data.replace("0.29;", "0.24;"), data.replace("0.29;", "nan;"),
                    data.replace("98.00", "nan"), data.replace("0.25;", "0.29;"),
                    data.split("\n", 1)[1], data + data):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                arena.interval_counts(StringIO(bad), events)

    def test_intervals_keep_the_measured_clock_and_omit_unreliable_child_time(self):
        args = SimpleNamespace(jobs=1, proof_threads=None,
                               allocator_env=[], system_events="", interval_ms=250)
        counts = {"instructions": 6_000_000_000, "task-clock": 1200}
        row = dict(outcome="accept", resource_profile=arena.INTEL_PROFILE, accounting_changes={}, counts=counts,
                   coverage_percent=dict.fromkeys(counts, 100), intervals=[{"counts": counts}])
        with (patch.object(arena, "run_files", return_value=([row], 1)),
              patch.object(arena, "child_cpu_seconds", side_effect=(0, 0.01))):
            report = arena.measure(args, [], {}, list(counts), "build", {"meta": {"git_revision": "r"}})
        self.assertEqual(report["interval_ms"], 250)
        self.assertNotIn("child_cpu_seconds", report)
        self.assertEqual(report["task_clock_seconds"], 1.2)
        self.assertEqual(row["intervals"][0]["virtual_cpu_seconds"], {"instructions": 1})
        self.assertEqual(row["intervals"][0]["task_clock_seconds"], 1.2)
        for other in (run(1), dict(run(1), interval_ms=500)):
            with self.assertRaisesRegex(ValueError, "interval settings"):
                summarize([(other, dict(run(2), interval_ms=250))])

    def test_interval_report_requires_the_checker_status_even_when_perf_exits_zero(self):
        for perf, checker in ((0, 0), (0, 1), (1, 1), (0, 2), (0, 139)):
            stderr = b"diagnostic\n" + f"\nKEFIR_EXIT={checker}\n".encode()
            result = arena.interval_exit(CompletedProcess([], perf, b"report", stderr))
            self.assertEqual((result.returncode, result.stdout, result.stderr),
                             (checker, b"report", b"diagnostic\n"))
        for code, stderr in [(0, b""), (0, b"\nKEFIR_EXIT=1"), (0, b"\nKEFIR_EXIT=256\n"),
                             (1, b"\nKEFIR_EXIT=0\n"), (-9, b"\nKEFIR_EXIT=1\n")]:
            with self.assertRaises(ValueError):
                arena.interval_exit(CompletedProcess([], code, b"report", stderr))

    def test_idle_interval_needs_zero_runtime_on_every_event(self):
        active = ("0.25;4;;instructions;200;100.00;;\n"
                  "0.25;0.20;msec;task-clock;200;100.00;;\n")
        idle = ("0.50;<not counted>;;instructions;0;100.00;;\n"
                "0.50;<not counted>;msec;task-clock;0;100.00;;\n")
        total = active.replace("0.25;", "summary;")
        events = ["instructions", "task-clock"]
        _, _, samples = arena.interval_counts(StringIO(active + idle + total), events)
        self.assertFalse(samples[0]["idle"])
        self.assertTrue(samples[1]["idle"])
        self.assertEqual(samples[1]["counts"], dict.fromkeys(events, 0))
        for bad in (idle.replace(";0;", ";1;", 1), idle.replace("<not counted>", "7", 1),
                    idle.replace("task-clock", "instructions"), idle.replace("100.00", "0.00")):
            with self.assertRaises(ValueError):
                arena.interval_counts(StringIO(active + bad + total), events)
        with self.assertRaises(ValueError):
            arena.interval_counts(StringIO(active + idle + total), ["instructions"])

    def test_perf_task_clock_preserves_hardware_count_precision(self):
        data = ("0.55;msec;task-clock;546345;100.00;;\n"
                "9007199254740993;;instructions:u;546345;99.50;;\n")
        counts, coverage = arena.counters(StringIO(data), ["task-clock", "instructions:u"])
        self.assertEqual(counts, {"task-clock": 0.55, "instructions:u": 2**53 + 1})
        self.assertEqual(coverage, {"task-clock": 100, "instructions:u": 99.5})
        for bad in ("1;sec", "-1;msec", "nan;msec", "inf;msec"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                arena.counters(StringIO(f"{bad};task-clock;123;100.00;;"), ["task-clock"])

    def test_selected_and_other_cpu_work_keep_each_block_together(self):
        # Different slowdowns on the selected export. Every pair saves
        # exactly one CPU second elsewhere, even though the suite varies.
        def timed(a, b):
            report = run(5)
            for row, ms in zip(report["results"], (a, b)):
                row["counts"]["task-clock"] = ms
            report["counts"]["task-clock"] = a + b
            return report

        pairs = [(timed(1000, 3000), timed(1500, 2000)),
                 (timed(2000, 5000), timed(3500, 4000))]
        report = summarize(pairs, selected_cases=["first"])
        self.assertEqual(report["selected_cases"]["task_clock_seconds"]["difference"], 1)
        self.assertEqual(report["other_cases"]["cases"], 1)
        self.assertEqual(report["other_cases"]["task_clock_seconds"]["difference_ci95"], [-1, -1])
        self.assertEqual(report["by_case"]["second"]["task_clock_seconds"]["candidate_mean"], 3)
        self.assertEqual(report["suite"]["task_clock_seconds"]["difference"], 0)
        self.assertEqual(report["suite"]["case_reversals"]["task-clock"], [])
        self.assertNotIn("other_cases", summarize(pairs, selected_cases=["first", "second"]))
        self.assertNotIn("task_clock_seconds", summarize([[run(5)]], repeated=True)["suite"])

    def test_case_reversals_use_disjoint_totals_and_ignore_ties(self):
        a, b = run(5), run(5, 110)
        for report, times in ((a, (0.1, 0.2)), (b, (0.3, 0.2))):
            for row, ms in zip(report["results"], times):
                row["counts"]["task-clock"] = ms
            report["counts"]["task-clock"] = sum(times)
        b["results"][0]["counts"]["instructions"] = 70
        b["results"][1]["counts"]["instructions"] = 40
        b["results"].reverse()
        for pair in ((a, b), (b, a)):
            flags = summarize([pair])["suite"]["case_reversals"]
            self.assertEqual(flags, {"instructions": ["first"], "task-clock": []})
        b["counts"]["instructions"] += 1
        self.assertNotIn("instructions", summarize([(a, b)])["suite"]["case_reversals"])

    def test_host_time_counts_execution_once(self):
        def read(line, ticks=250):
            with (patch.object(arena.sys, "platform", "linux"),
                  patch("builtins.open", return_value=BytesIO(line)),
                  patch.object(arena.os, "sysconf", return_value=ticks, create=True)):
                return arena.host_busy_seconds()

        # Idle, iowait, steal, guest and guest_nice must not be added.
        self.assertEqual(read(b"cpu 100 10 95 110 320 40 5 1 30 2\ncpu0 1 2\n"), 1.0)
        for data in [b"", b"cpu0 1 2 3 4 5 6 7", b"cpu 1", b"cpu 1 2 x 4 5 6 7"]:
            self.assertIsNone(read(data))
        self.assertIsNone(read(b"cpu 1 2 3 4 5 6 7", ticks=-1))
        with patch.object(arena.sys, "platform", "linux"), patch("builtins.open", side_effect=OSError):
            self.assertIsNone(arena.host_busy_seconds())

    def test_host_measurement_survives_missing_or_reset_counters(self):
        args = SimpleNamespace(jobs=1, proof_threads=None,
                               allocator_env=[], system_events="")
        row = dict(outcome="accept", counts={}, resource_profile=arena.INTEL_PROFILE, accounting_changes={})
        for host, expected in [((10, 13), 3), ((None, 13), None), ((10, None), None), ((10, 8), None)]:
            with (patch.object(arena, "run_files", return_value=([row], 1)),
                  patch.object(arena, "host_busy_seconds", side_effect=host),
                  patch.object(arena, "child_cpu_seconds", side_effect=[9, 11])):
                measured = arena.measure(args, [], {}, [], "build", {"meta": {"git_revision": "rev"}})
            self.assertEqual(measured.get("host_busy_cpu_seconds"), expected)
            self.assertEqual(measured["child_cpu_seconds"], 2)

    def test_host_load_uses_paired_residuals_and_each_runs_own_duration(self):
        blocks = [[run(10), run(5)], [run(20), run(10)]]
        for (a, b), service in zip(blocks, [11, 23]):
            a.update(child_cpu_seconds=service, host_busy_cpu_seconds=service + 4)
            b.update(child_cpu_seconds=service, host_busy_cpu_seconds=service + 2)
        pool = summarize(blocks)["suite"]["process_pool"]
        self.assertEqual(pool["other_cpu_seconds"]["difference_ci95"], [-2, -2])
        self.assertEqual(pool["mean_other_busy_cpus"]["difference_ci95"], [0, 0])
        blocks[0][0]["host_busy_cpu_seconds"] = 10.99
        self.assertAlmostEqual(variation.process_pool(blocks[0][0])["other_cpu_seconds"], -0.01)
        del blocks[1][1]["host_busy_cpu_seconds"]
        legacy = summarize(blocks)["suite"]["process_pool"]
        self.assertNotIn("other_cpu_seconds", legacy)
        self.assertNotIn("mean_other_busy_cpus", legacy)

    def test_unexpected_exit_preserves_the_checker_verdict_and_fails_the_trial(self):
        args = SimpleNamespace(exports=Path("."), checker="kefir",
                               proof_threads=None, allow_accounting_changes=True)
        for events, stdout, detail in [
            (["instructions:u"], b'{"outcome":"reject","code":"checking.failed"}',
             "perf stat exit 0, expected 1, checker outcome='reject' code='checking.failed'"),
            ([], b"", "checker exit 0, expected 1, empty checker output"),
            ([], b"\xff", "checker exit 0, expected 1, invalid checker JSON"),
            ([], b"null", "checker exit 0, expected 1, missing checker report"),
        ]:
            child = SimpleNamespace(returncode=0, stdout=stdout, stderr=b"warning")
            with self.subTest(stdout=stdout), patch.object(arena.subprocess, "run", return_value=child):
                with self.assertRaises(ValueError) as error:
                    arena.check(dict(name="one"), dict(exit_code=1), args, events, 0)
                self.assertIn(detail, str(error.exception))
                self.assertIn("warning", str(error.exception))

    def test_accounting_comparison_still_checks_limits_and_verdicts(self):
        args = SimpleNamespace(exports=Path("."), checker="kefir",
                               proof_threads=None, allow_accounting_changes=False)
        report = dict(build="b", specification="s", outcome="accept",
                      resource_profile=arena.STANDARD_PROFILES[17],
                      accounting=dict(work_charged="10", peak_live_capacity_bytes="20"))
        ref = dict(exit_code=0, stdout=json.dumps(report))

        def check(profile, outcome="accept"):
            actual = dict(report, resource_profile=profile, outcome=outcome)
            child = SimpleNamespace(returncode=0, stdout=json.dumps(actual), stderr=b"")
            with patch.object(arena.subprocess, "run", return_value=child):
                return arena.check(dict(name="one"), ref, args, [], 0)

        current = arena.STANDARD_PROFILES[18]
        with self.assertRaisesRegex(ValueError, "report differs"):
            check(current)
        args.allow_accounting_changes = True
        self.assertEqual(check(current)["resource_profile"], current)
        with self.assertRaisesRegex(ValueError, "report differs"):
            check("sha256:" + "0" * 64)
        with self.assertRaisesRegex(ValueError, "report differs"):
            check(current, "decline")

    def test_published_graph_comparison_requires_known_profile_and_exact_diagnostic(self):
        report = dict(build="b", specification="s", resource_profile=arena.PROFILE_514,
                      outcome="reject", code="type", location={"declaration": 3},
                      accounting=dict(work_charged="10", peak_live_capacity_bytes="20"))
        ref = dict(exit_code=1, stdout=json.dumps(report))

        def compare(profile, declaration=3):
            actual = dict(report, resource_profile=profile, location={"declaration": declaration})
            return arena.compare_report("one", actual, ref, published=True, allow_accounting_changes=True)

        for revision in (21, 22, 23, 24, 25, 26):
            self.assertEqual(compare(arena.STANDARD_PROFILES[revision]), {})
        with self.assertRaisesRegex(ValueError, "report differs"):
            compare(arena.STANDARD_PROFILES[26], 4)
        with self.assertRaisesRegex(ValueError, "report differs"):
            compare(arena.STANDARD_PROFILES[18])

    def test_cpu_service_uses_concurrent_elapsed_time_and_allows_old_reports(self):
        a, b = run(10), run(8)
        a["child_cpu_seconds"] = 40
        b["child_cpu_seconds"] = 36
        a["cpus"] = b["cpus"] = "0,2,4,6,8,10,12,14"
        pool = summarize([(a, b)])["suite"]["process_pool"]
        self.assertEqual(pool["child_cpu_seconds"]["difference"], -4)
        self.assertEqual(pool["mean_busy_cpus"]["difference"], 0.5)
        self.assertEqual(pool["cpu_service_floor_seconds"]["candidate_mean"], 4.5)
        self.assertEqual(pool["elapsed_minus_cpu_floor_seconds"]["difference"], -1.5)
        del b["cpus"]
        self.assertNotIn("cpu_service_floor_seconds", summarize([(a, b)])["suite"]["process_pool"])
        del b["child_cpu_seconds"]
        older = summarize([(a, b)])["suite"]["process_pool"]
        self.assertNotIn("mean_busy_cpus", older)
        self.assertNotIn("child_cpu_seconds", older)

    def test_elapsed_components_add_up_with_different_work_and_service_rates(self):
        def report(seconds, instructions, cpu):
            return dict(run(seconds, instructions), cpus="3,5", child_cpu_seconds=cpu)
        blocks = [(report(10, 100, 8), report(8, 60, 6)),
                  (report(9, 200, 16), report(8, 100, 8))]
        suite = summarize(blocks)["suite"]
        parts = suite["elapsed_change_seconds"]
        self.assertEqual(parts["event"], "instructions")
        reverse = summarize([(b, a) for a, b in blocks])["suite"]["elapsed_change_seconds"]
        expected = dict(instruction_count=-2.9, cpu_time_per_instruction=0.4,
                        elapsed_minus_cpu_floor=1.0)
        for key, value in expected.items():
            self.assertAlmostEqual(parts[key]["mean"], value)
            self.assertAlmostEqual(reverse[key]["mean"], -value)
        self.assertAlmostEqual(sum(parts[k]["mean"] for k in expected),
                               suite["elapsed_seconds"]["difference"])
        self.assertEqual(parts["elapsed_minus_cpu_floor"]["mean_ci95"],
                         variation.sample([-1, 3])[2])

    def test_elapsed_components_require_a_common_clock_and_instruction_count(self):
        a, b = run(10), run(8)
        for r in (a, b):
            r.update(cpus="0,1", child_cpu_seconds=10, counts={"instructions:u": 100})
        parts = summarize([(a, b)])["suite"]["elapsed_change_seconds"]
        self.assertEqual(parts["event"], "instructions:u")
        self.assertIsNone(parts["instruction_count"]["mean_ci95"])
        self.assertNotIn("elapsed_change_seconds", summarize([[a]], repeated=True)["suite"])
        for change in (dict(cpus="1,2"), dict(cpus=None), dict(counts={"instructions:u": 0})):
            self.assertNotIn("elapsed_change_seconds", summarize([(a, dict(b, **change))])["suite"])
        del b["child_cpu_seconds"]
        self.assertNotIn("elapsed_change_seconds", summarize([(a, b)])["suite"])
        for r in (a, b):
            r.update(child_cpu_seconds=10, counts={"cycles": 100})
        self.assertNotIn("elapsed_change_seconds", summarize([(a, b)])["suite"])

    def test_event_changes_distinguish_a_shift_between_proofs_from_a_rate_change(self):
        def report(work, rates):
            data = run(10)
            for row, n, rate in zip(data["results"], work, rates):
                row["counts"] = {"instructions:u": n, "cycles:u": rate * n, "task-clock": rate * n / 10}
            data["counts"] = {k: sum(row["counts"][k] for row in data["results"])
                              for k in data["results"][0]["counts"]}
            return data

        a = report([30, 10], [1, 3])
        b = report([10, 30], [1, 3])
        b["results"].reverse()
        parts = summarize([(a, b)])["suite"]["event_changes"]
        cycles = parts["cycles:u"]
        self.assertEqual(cycles["instruction_count"]["mean"], 0)
        self.assertEqual(cycles["instruction_mix"]["mean"], 40)
        self.assertEqual(cycles["within_case_rate"]["mean"], 0)
        self.assertIsNone(cycles["instruction_mix"]["mean_ci95"])
        self.assertEqual(parts["task-clock"]["counter"], "instructions:u")
        self.assertAlmostEqual(parts["task-clock"]["instruction_mix"]["mean"], 4)

        c = report([20, 60], [2, 4])
        blocks = [(a, b), (a, c)]
        suite = summarize(blocks)["suite"]
        forward = suite["event_changes"]["cycles:u"]
        reverse = summarize([(y, x) for x, y in blocks])["suite"]["event_changes"]["cycles:u"]
        keys = ("instruction_count", "instruction_mix", "within_case_rate")
        for key in keys:
            self.assertAlmostEqual(forward[key]["mean"], -reverse[key]["mean"])
        self.assertAlmostEqual(sum(forward[k]["mean"] for k in keys), suite["counts"]["cycles:u"]["difference"])
        self.assertEqual(forward["instruction_mix"]["mean_ci95"], variation.sample([40, 60])[2])
        self.assertEqual(forward["pooled_rate"]["mean_ci95"], variation.sample([40, 120])[2])

        # In block one all of the increase comes from a change in mix.
        # For the first proof alone the cycle changes are -20 and +10.
        # Re-normalizing each group would erase its mix contribution.
        split = summarize(blocks, selected_cases=["first"])["suite"]["event_changes"]["cycles:u"]
        first, rest = split["selected_cases"], split["other_cases"]
        self.assertAlmostEqual(sum(first[k]["mean"] for k in keys), -5)
        self.assertAlmostEqual(sum(rest[k]["mean"] for k in keys), (60 + 210) / 2)
        for key in (*keys, "pooled_rate"):
            self.assertEqual(split[key], forward[key])
            self.assertAlmostEqual(first[key]["mean"] + rest[key]["mean"], forward[key]["mean"])
        self.assertEqual(first["within_case_rate"]["mean_ci95"], variation.sample([0, 30])[2])
        self.assertEqual(rest["within_case_rate"]["mean_ci95"], variation.sample([0, 30])[2])
        swapped = summarize(blocks, selected_cases=["second"])["suite"]["event_changes"]["cycles:u"]
        self.assertEqual(swapped["other_cases"], first)
        self.assertEqual(swapped["selected_cases"], rest)

        b["counts"]["cycles:u"] += 1
        self.assertEqual(set(summarize([(a, b)])["suite"]["event_changes"]), {"task-clock"})
        self.assertNotIn("event_changes", summarize([(a, report([0, 20], [1, 3]))])["suite"])
        self.assertNotIn("event_changes", summarize([[a]], repeated=True)["suite"])

    def test_cpu_slack_uses_matching_clocks_in_each_run(self):
        a, b = run(10), run(12)
        a.update(cpus="3,5", child_cpu_seconds=8)
        b.update(cpus="3,5", child_cpu_seconds=12)
        pool = summarize([[a], [b]], repeated=True)["suite"]["process_pool"]
        self.assertEqual(pool["elapsed_minus_cpu_floor_seconds"]["mean_ci95"], [6, 6])
        b["child_cpu_seconds"] = 25
        self.assertEqual(variation.process_pool(b)["elapsed_minus_cpu_floor_seconds"], -0.5)
        b["cpus"] = "unrecorded"
        self.assertNotIn("cpu_service_floor_seconds", variation.process_pool(b))

    def test_cache_counters_sum_events_and_take_capacity_peaks(self):
        from arena import aggregate_caches, cache_report
        def parse(hits, misses, slots):
            report = {"cache_stats_version": 1, "caches": {
                "table": {"hits": hits, "misses": misses, "peak_slots": slots}}}
            return {"cache_stats": cache_report(json.dumps(report,separators=(",", ":")).encode())}
        a, b = parse(2, 6, 8), parse(4, 2, 4)
        self.assertEqual(aggregate_caches([a,b]), {"table":{"hits":6,"misses":8,"peak_slots":8}})
        with self.assertRaises(ValueError):
            cache_report(b"")
        with self.assertRaises(ValueError):
            parse(-1, 2, 4)
        with self.assertRaises(ValueError):
            aggregate_caches([a, {"cache_stats":{"other":{}}}])

    def test_scheduler_observations_stay_with_the_export(self):
        caches = {"table": {"hits": 2, "misses": 3}}
        report = dict(cache_stats_version=1, caches=caches)
        for extra in ({}, {"scheduler": {"snapshots": 5, "consumed": 2}}):
            row = {}
            data = json.dumps({**report, **extra}, separators=(",", ":")).encode()
            self.assertEqual(arena.cache_report(data, row), caches)
            self.assertEqual(row, extra)

    def test_only_memory_profiles_request_private_allocation_ranges(self):
        import timeline
        for available, flags, enabled in [
                (True, [], False),
                (False, ["--cache-stats"], False),
                (True, ["--cache-stats", "--l3-miss-period", "256"], False),
                (True, ["--cache-stats"], True)]:
            with (self.subTest(available=available, flags=flags),
                  TemporaryDirectory() as root,
                  patch.dict("os.environ", KEFIR_PROOF_RANGES="1"),
                  patch.object(Path, "is_file", return_value=available),
                  patch.object(Path, "read_text", return_value="2"),
                  patch.object(timeline, "topology", return_value=[]),
                  patch.object(timeline.subprocess, "run") as run):
                timeline.record(Path(root) / "recording", flags)
                cmd = run.call_args.args[0]
                self.assertIn("--user-callchains", cmd)
                self.assertEqual(any("cpu/mem-loads" in arg for arg in cmd), enabled)
                self.assertEqual("KEFIR_PROOF_RANGES" in run.call_args.kwargs["env"], enabled)

    def test_cache_efficiency_weights_each_lookup_and_omits_unobserved_rates(self):
        first, second = run(10), run(9)
        for r in (first, second):
            r["cache_stats_enabled"] = True
            for row, (hits, misses) in zip(r["results"], [(99, 1), (0, 1)]):
                row["cache_stats"] = {"active": {"hits": hits, "misses": misses},
                                      "unused": {"hits": 0, "misses": 0}}
            r["cache_stats"] = arena.aggregate_caches(r["results"])
        summary = summarize([[first], [second]], repeated=True)["suite"]["cache_efficiency"]
        self.assertAlmostEqual(summary["active"]["hit_percent"]["mean"], 100 * 99 / 101)
        self.assertEqual(summary["active"]["hits"]["mean_ci95"], [99, 99])
        self.assertEqual(summary["active"]["hits_plus_misses"]["mean_ci95"], [101, 101])
        self.assertEqual(summary["unused"]["hits_plus_misses"]["mean"], 0)
        self.assertNotIn("hit_percent", summary["unused"])
        del second["cache_stats"]["unused"]
        with self.assertRaises(ValueError):
            summarize([[first], [second]], repeated=True)

    def test_hit_rate_and_request_count_can_rise_together(self):
        def observed(hits, misses):
            return dict(run(10), cache_stats={"table": dict(hits=hits, misses=misses)})
        pairs = [(observed(4, 6), observed(8, 4)), (observed(7, 3), observed(10, 2))]
        table = summarize(pairs)["suite"]["cache_efficiency"]["table"]
        self.assertGreater(table["hit_percent"]["difference"], 0)
        self.assertLess(table["misses"]["difference"], 0)
        self.assertEqual(table["hits_plus_misses"]["difference_ci95"], [2, 2])

    def test_comparing_a_new_cache_does_not_invent_old_probes(self):
        old, new = run(10), run(9)
        old["cache_stats"] = {"stable": {"hits": 2, "misses": 0}}
        new["cache_stats"] = {"stable": {"hits": 3, "misses": 1},
                              "added": {"hits": 1, "misses": 2}}
        metrics = summarize([(old, new)])["suite"]["cache_efficiency"]
        self.assertEqual(metrics["stable"]["hit_percent"]["difference"], -25)
        self.assertNotIn("baseline_mean", metrics["added"]["hits"])
        self.assertNotIn("baseline_mean", metrics["added"]["hits_plus_misses"])
        self.assertEqual(metrics["added"]["hits_plus_misses"]["candidate_mean"], 3)
        self.assertEqual(metrics["added"]["hits"]["candidate_mean"], 1)
        del old["cache_stats"]
        metrics = summarize([(old, new)])["suite"]["cache_efficiency"]
        self.assertEqual(metrics["stable"]["misses"]["candidate_mean"], 1)

    def test_verify_inputs_rechecks_size_and_contents_in_input_order(self):
        with TemporaryDirectory() as tmp:
            exports = Path(tmp)
            cases = []
            for name in ("first", "second"):
                path = exports / (name + ".ndjson")
                path.write_bytes(b"proof")
                cases.append(dict(name=name, size=5, sha256=arena.digest(path)))

            self.assertGreaterEqual(arena.verify_inputs(cases, exports), 0)
            (exports / "second.ndjson").write_bytes(b"wrong")
            with self.assertRaisesRegex(ValueError, r"second\.ndjson"):
                arena.verify_inputs(cases, exports)
            (exports / "first.ndjson").write_bytes(b"shorter")
            with self.assertRaisesRegex(ValueError, r"first\.ndjson"):
                arena.verify_inputs(cases, exports)

    def test_free_slots_can_all_take_large_exports(self):
        cases = [dict(size=1 << 30, i=i) for i in range(4)] + [dict(size=1, i=4)]
        ready = Barrier(4, timeout=5)

        def check(case):
            if case["i"] < 4:
                ready.wait()
            return case["i"]

        with patch.object(arena, "available_cpus", return_value=4):
            self.assertEqual(arena.run_files(cases, None, check), (list(range(5)), 4))

    def test_file_pool_is_bounded_by_cases_and_respects_explicit_jobs(self):
        with patch.object(arena, "available_cpus", return_value=24):
            self.assertEqual(arena.run_files([2, 1], None, str), (["2", "1"], 2))
            self.assertEqual(arena.run_files([2, 1], 1, str), (["2", "1"], 1))
        self.assertEqual(arena.run_files([], None, None), ([], 0))

    def test_different_file_admission_cannot_be_pooled_as_repeats(self):
        fixed, auto = run(10), run(11)
        auto["file_scheduling"] = {"foreground_jobs": 1, "background_jobs": 1}
        with self.assertRaises(ValueError):
            summarize([[fixed], [auto]], repeated=True)

    def test_timeline_and_direct_measurements_cannot_be_pooled(self):
        direct, traced = run(10), run(11)
        traced["trace_pids"] = True
        with self.assertRaises(ValueError):
            summarize([[direct], [traced]], repeated=True)

    def test_one_pair_has_no_measured_interval(self):
        summary = summarize([(run(10), run(9))])
        wall = summary["suite"]["elapsed_seconds"]
        for field in ("baseline_mean_ci95", "candidate_mean_ci95", "difference_ci95"):
            self.assertIsNone(wall[field])
        self.assertIsNone(summary["by_case"]["first"]["seconds"]["change_percent_ci95"])

    def test_absolute_means_retain_variation_shared_by_the_pair(self):
        wall = estimate([(59, 58), (61, 60), (63, 62)])
        self.assertEqual(wall["candidate_mean"], 60)
        self.assertEqual(wall["difference_ci95"], [-1, -1])
        for mean, key in [(61, "baseline_mean_ci95"), (60, "candidate_mean_ci95")]:
            lo, hi = wall[key]
            self.assertAlmostEqual(mean - lo, 4.969, places=3)
            self.assertAlmostEqual(hi - mean, 4.969, places=3)

    def test_whole_runs_are_paired_and_rates_use_their_own_times(self):
        pairs = [(run(100), run(100 + d)) for d in (-10, 0, 10)]
        summary = summarize(pairs)
        wall = summary["suite"]["elapsed_seconds"]
        self.assertEqual((summary["pairs"], wall["difference"], wall["candidate_sd"]), (3, 0, 10))
        # Two-sided t interval: df=2, sample SD=10, n=3.
        low, high = wall["difference_ci95"]
        self.assertAlmostEqual(low, -24.84, places=2)
        self.assertAlmostEqual(high, 24.84, places=2)
        rates = summary["suite"]["system_counters"]["reads"]["per_second"]
        self.assertAlmostEqual(rates["candidate_mean"], (100/90 + 1 + 100/110)/3)
        self.assertEqual(summary["suite"]["counts"]["instructions"]["difference_ci95"], [0, 0])

    def test_log_ratio_and_zero_counts(self):
        proportional = estimate([(10, 11), (20, 22)])
        for bound in proportional["change_percent_ci95"]:
            self.assertAlmostEqual(bound, 10)
        zero = estimate([(0, 0), (0, 0)])
        self.assertEqual(zero["difference_ci95"], [0, 0])
        self.assertNotIn("change_percent", zero)

    def test_instruction_rates_pair_totals_at_each_scope(self):
        blocks = []
        for instructions, locks in [(100, 2), (1000, 80)]:
            pair = []
            for count in (locks, locks // 2):
                r = run(5)
                r["counts"] = {"instructions:u": instructions, "locked:u": count, "locked:k": 7,
                               "cpu_core/instructions/u": instructions * 2, "cpu_core/misses/u": 2}
                for i, row in enumerate(r["results"]):
                    row["counts"] = {key: (value if i == 0 else 0) for key, value in r["counts"].items()}
                pair.append(r)
            blocks.append(pair)
        summary = summarize(blocks, selected_cases=["first", "second"])
        key = "counts_per_1000_instructions"
        for scope in (summary["suite"], summary["by_case"]["first"], summary["selected_cases"]):
            self.assertEqual(set(scope[key]), {"locked:u", "cpu_core/misses/u"})
            self.assertEqual(scope[key]["locked:u"]["baseline_mean"], 50)
            self.assertEqual(scope[key]["locked:u"]["candidate_mean"], 25)
            for bound in scope[key]["locked:u"]["change_percent_ci95"]:
                self.assertAlmostEqual(bound, -50)
            self.assertAlmostEqual(scope[key]["cpu_core/misses/u"]["baseline_mean"], 5.5)
        self.assertNotIn(key, summary["by_case"]["second"])
        repeats = summarize([[a] for a, _ in blocks], repeated=True)
        self.assertEqual(repeats["suite"][key]["locked:u"]["mean"], 50)

    def test_group_cases_before_estimating_uncertainty(self):
        pairs = []
        for left, total in [(10, 100), (30, 80), (20, 50)]:
            block = []
            for gain in (0, 2):
                report = run(8, total)
                report["cases"] = 3
                report["results"].append(dict(report["results"][0], name="third"))
                for row, count in zip(report["results"], (left, 40 - left + gain, total - 40 - gain)):
                    row["counts"] = {"instructions": count, "zero": 0}
                    row["seconds"] = 6 if row["name"] != "third" else 1
                report["counts"]["zero"] = 0
                block.append(report)
            pairs.append(block)
        names = ["second", "first"]
        selected = summarize(pairs, selected_cases=names)["selected_cases"]
        counts = selected["counts"]["instructions"]
        self.assertEqual(counts["difference_ci95"], [2, 2])
        self.assertEqual(counts["candidate_mean_ci95"], [42, 42])
        self.assertEqual(selected["summed_checker_seconds"]["candidate_mean"], 12)
        shares = selected["suite_count_share_percent"]
        self.assertNotIn("zero", shares)
        self.assertAlmostEqual(shares["instructions"]["baseline_mean"], (40 + 50 + 80) / 3)
        repeats = summarize([[a] for a, _ in pairs], repeated=True, selected_cases=names)
        self.assertEqual(repeats["selected_cases"]["counts"]["instructions"]["mean_ci95"], [40, 40])
        for invalid in (["missing"], ["first", "first"]):
            with self.assertRaisesRegex(ValueError, "unknown or duplicate"):
                summarize(pairs, selected_cases=invalid)

    def test_selected_timeline_counts_overlapping_checks_once(self):
        report = run(20)
        spans = [(12, 16), (3, 6), (2, 8), (7, 9), (16, 17)]
        report["cases"] = len(spans)
        report["results"] = [
            dict(name=str(i), start_seconds=a, seconds=b - a, counts={}, outcome="accept")
            for i, (a, b) in enumerate(spans)
        ]
        report["counts"] = {}
        names = ["4", "3", "2", "1", "0"]
        group = summarize([[report]], repeated=True, selected_cases=names)["selected_cases"]
        self.assertEqual(group["summed_checker_seconds"]["mean"], 16)
        parts = group["timeline_seconds"]
        self.assertEqual({k: v["mean"] for k, v in parts.items()},
                         dict(before_first_start=2, in_flight=12, between_checks=3, after_last_finish=3))
        self.assertIsNone(parts["in_flight"]["mean_ci95"])

    def test_selected_timeline_estimates_tail_inside_each_pair(self):
        def trial(start, duration, tail):
            report = run(start + duration + tail)
            report["results"][0].update(start_seconds=start, seconds=duration)
            report["results"][1].update(start_seconds=0)
            return report

        blocks = [(trial(2, 6, 2), trial(2, 4, 4)), (trial(3, 9, 5), trial(3, 7, 7))]
        report = summarize(blocks, selected_cases=["first"])
        parts = report["selected_cases"]["timeline_seconds"]
        self.assertEqual(parts["in_flight"]["difference_ci95"], [-2, -2])
        self.assertEqual(parts["after_last_finish"]["difference_ci95"], [2, 2])
        self.assertEqual(sum(v["difference"] for v in parts.values()),
                         report["suite"]["elapsed_seconds"]["difference"])
        del blocks[1][0]["results"][0]["start_seconds"]
        mixed = summarize(blocks, selected_cases=["first"])
        self.assertNotIn("timeline_seconds", mixed["selected_cases"])
        self.assertIn("timeline_seconds", mixed["other_cases"])

    def test_selected_timeline_rejects_invalid_intervals(self):
        for start, seconds in [(-1, 2), (8, 3), (2, -1), (float("nan"), 1)]:
            with self.subTest(start=start, seconds=seconds), self.assertRaisesRegex(ValueError, "interval"):
                variation.checker_timeline([dict(start_seconds=start, seconds=seconds)], 10)

    def test_pool_overlap_and_final_checker_tail(self):
        base, candidate = run(10), run(10)
        for row, start in zip(base["results"], (0, 2)):
            row["start_seconds"], row["seconds"] = start, 8
        for row, start in zip(candidate["results"], (1, 7)):
            row["start_seconds"], row["seconds"] = start, 2
        pool = summarize([(base, candidate)])["suite"]["process_pool"]
        self.assertEqual(pool["mean_active_checkers"]["baseline_mean"], 1.6)
        self.assertEqual(pool["unoccupied_slot_seconds"]["candidate_mean"], 16)
        self.assertEqual(pool["last_checker_alone_seconds"]["difference"], 0)
        self.assertEqual(pool["seconds_from_last_finisher_start"]["baseline_mean"], 8)
        self.assertEqual(pool["seconds_from_last_finisher_start"]["candidate_mean"], 3)
        candidate["results"][1]["start_seconds"] = 1
        self.assertEqual(variation.process_pool(candidate)["last_checker_alone_seconds"], 0)
        del candidate["results"][1]["start_seconds"]
        mixed = summarize([(base, candidate)])["suite"]["process_pool"]
        self.assertNotIn("last_checker_alone_seconds", mixed)
        self.assertNotIn("seconds_from_last_finisher_start", mixed)

    def test_different_corpus_or_changing_executable_rejected(self):
        different = run(9)
        different["arena"] = "other revision"
        with self.assertRaises(ValueError):
            summarize([(run(10), different)])
        with self.assertRaises(ValueError):
            summarize([(run(10), run(9)), (run(10), run(8, sha="other build"))])

    def test_reused_observation_rejected(self):
        baseline = dict(run(10), run_id="baseline")
        with self.assertRaises(ValueError):
            summarize([(baseline, run(9)), (baseline, run(11))])

    def test_absolute_repeats_pool_the_same_binary_across_batches(self):
        with TemporaryDirectory() as tmp:
            first, second, single, out = [Path(tmp) / n for n in ("first", "second", "single", "out")]
            first.write_text(json.dumps({"trials": [{"candidate": run(9)}, {"candidate": run(11)}]}))
            second.write_text(json.dumps({"trials": [{"baseline": run(10)}]}))
            single.write_text(json.dumps(run(12)))
            args = ["variation.py", "--repeat-arm", "candidate", str(first),
                    "--repeat-arm", "baseline", str(second), "--run", str(single), "--output", str(out)]
            with patch("sys.argv", args), patch("builtins.print"):
                variation.main()
            summary = json.loads(out.read_text())
            # A copied report keeps the identity of an earlier measurement even without a run_id.
            single.write_text(json.dumps(run(9)))
            with patch("sys.argv", args), self.assertRaisesRegex(ValueError, "more than once"):
                variation.main()
        self.assertEqual(summary["runs"], 4)
        self.assertIn("environment", summary["unrecorded_settings"])
        self.assertEqual(summary["suite"]["elapsed_seconds"]["mean"], 10.5)
        self.assertAlmostEqual(summary["by_case"]["first"]["seconds"]["mean_ci95"][0],
                               (10.5 - 3.183 * (5 / 3) ** 0.5 / 2) / 2)
        rate = summary["suite"]["system_counters"]["reads"]["per_second"]["mean"]
        self.assertAlmostEqual(rate, sum(100 / x for x in (9, 11, 10, 12)) / 4)

    def test_a_copy_without_its_run_id_is_still_one_observation(self):
        with TemporaryDirectory() as tmp:
            paths = [Path(tmp) / name for name in ("old", "first", "second")]
            args = ["variation.py"]
            for path, observation in zip(paths, (run(11), dict(run(9), run_id="first"),
                                                 dict(run(9), run_id="second"))):
                path.write_text(json.dumps(observation))
                args.extend(["--run", str(path)])
            with patch("sys.argv", args), patch("builtins.print"):
                variation.main()
            paths[0].write_text(json.dumps(run(9)))
            for a, b in ((paths[0], paths[1]), (paths[1], paths[0])):
                with patch("sys.argv", ["variation.py", "--run", str(a), "--run", str(b)]), \
                        self.assertRaisesRegex(ValueError, "more than once"):
                    variation.main()

    def test_absolute_repeats_require_matching_build_and_schedule(self):
        first = run(10)
        for other in (run(9, sha="other"), dict(run(9), proof_threads=2),
                      dict(run(9), proof_threads=None),
                      dict(run(9), results=list(reversed(first["results"])))):
            with self.assertRaises(ValueError):
                summarize([[first], [other]], repeated=True)
        with self.assertRaises(ValueError):
            summarize([[dict(first, checker_sha256=None)]], repeated=True)
        self.assertIsNone(summarize([[first]], repeated=True)["suite"]["elapsed_seconds"]["mean_ci95"])

    def test_compare_two_named_builds_from_the_same_blocks(self):
        with TemporaryDirectory() as tmp:
            batch = Path(tmp) / "batch.json"
            output = Path(tmp) / "comparison.json"
            trials = [dict(finite=run(40, sha="first"), lto=run(38, sha="second")),
                      dict(finite=run(20, sha="first"), lto=run(19, sha="second"))]
            batch.write_text(json.dumps({"trials": trials}))
            args = ["variation.py", "--batch", str(batch), "--reference-arm", "finite",
                    "--arm", "lto", "--case", "first", "--output", str(output)]
            with patch("sys.argv", args), patch("builtins.print"):
                variation.main()
            measured = json.loads(output.read_text())
        self.assertEqual(measured["pairs"], 2)
        self.assertEqual(measured["baseline"]["checker_sha256"], "first")
        self.assertEqual(measured["selected_cases"]["names"], ["first"])
        elapsed = measured["suite"]["elapsed_seconds"]
        self.assertEqual((elapsed["baseline_mean"], elapsed["candidate_mean"]), (30, 28.5))
        for limit in elapsed["change_percent_ci95"]:
            self.assertAlmostEqual(limit, -5)

    def test_extra_candidates_share_one_fresh_control_per_block(self):
        with TemporaryDirectory() as tmp:
            base = Path(tmp) / "checker"
            base.touch()
            cases = [dict(name=n) for n in ("first", "second")]
            for case in cases:
                (Path(tmp) / (case["name"] + ".ndjson")).touch()
            args = SimpleNamespace(checker=base, baseline=base, exports=Path(tmp), pairs=2,
                                   allocator_env=[], baseline_allocator_env=[], candidate_first=False,
                                   jobs=2, proof_threads=8, concurrency=[["jemalloc", "4", "24"]],
                                   also=[["jemalloc", str(base), "MALLOC_CONF=dirty_decay_ms:30000"]])
            observed = []

            def measure(options, *_):
                observed.append((dict(options.allocator_env), options.jobs, options.proof_threads))
                return dict(run(len(observed)), run_id=str(len(observed)), jobs=options.jobs,
                            proof_threads=options.proof_threads)

            with (patch.object(arena, "measure", side_effect=measure),
                  patch.object(arena, "verify_inputs", return_value=0) as verify):
                report, _ = arena.compare(args, cases, {}, [], {})
        verify.assert_called_once()
        self.assertEqual([t["order"] for t in report["trials"]],
                         [["baseline", "candidate", "jemalloc"], ["jemalloc", "candidate", "baseline"]])
        control = ({}, 2, 8)
        extra = ({"MALLOC_CONF": "dirty_decay_ms:30000"}, 4, 24)
        self.assertEqual(observed, [control, control, extra, extra, control, control])
        self.assertEqual(report["additional_comparisons"]["jemalloc"]["candidate"]["jobs"], 4)
        first = report["comparison"]["suite"]["elapsed_seconds"]
        second = report["additional_comparisons"]["jemalloc"]["suite"]["elapsed_seconds"]
        self.assertEqual((first["baseline_mean"], second["baseline_mean"]), (3.5, 3.5))
        self.assertNotEqual(first["difference_ci95"], second["difference_ci95"])
