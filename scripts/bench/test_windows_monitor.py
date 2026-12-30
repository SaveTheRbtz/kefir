"""Exercise the Windows process counter layout and sampling cadence on any host."""
import ctypes as ct
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

from windows import collect


class ProcessTrace(unittest.TestCase):
    def setUp(self):
        self.collect = collect
        self.enterContext(patch.object(collect, "K32", Mock()))

    def test_arena_is_verified_and_diagnostic_output_is_separate(self):
        spec = dict(revision="branch", manifest="source")
        with (TemporaryDirectory() as directory, patch("builtins.print"),
              patch.object(collect.arena, "verify_inputs") as verify,
              patch.object(collect, "room", return_value=104 << 30),
              patch.object(collect, "measure", return_value=dict(
                  jobs=1, instructions=2)) as run):
            folder = Path(directory)
            cases, meta = collect.prepare(folder, "arena", "arena514", None)
            verify.assert_called_once_with(cases, folder)
            self.assertEqual(len(cases), 514)
            self.assertTrue(all("reference" in case for case in cases))
            args = folder, "arena", "arena514", cases, meta, spec, "current", {"sha256": "x"}
            collect.record(*args)
            collect.record(*args)
            self.assertEqual(run.call_count, 4)
            self.assertEqual(collect.read(folder / "arena514-0.json")["budget"], 96)
            diagnostic = folder / "diagnostic"
            diagnostic.mkdir()
            collect.record(*args, timeline=diagnostic)
            self.assertEqual(run.call_count, 5)
            self.assertEqual(run.call_args.kwargs["timeline"], diagnostic)
            self.assertTrue((diagnostic / "run.json").is_file())
            self.assertEqual(len(list(folder.glob("arena514-*.json"))), 4)
            spec["manifest"] = "different"
            with self.assertRaisesRegex(RuntimeError, "Conflicting receipt"):
                collect.record(*args)

    def test_single_export_requires_exact_bytes(self):
        with TemporaryDirectory() as directory:
            directory = Path(directory)
            path = directory / "ns.ndjson"
            path.write_bytes(b"first")
            pin = collect.arena.digest(path)
            cases, meta = collect.prepare(directory, "ns", "ns", pin)
            self.assertEqual(meta["input"], pin)
            self.assertEqual(cases[0]["size"], 5)
            path.write_bytes(b"second")
            with self.assertRaises(RuntimeError):
                collect.prepare(directory, "ns", "ns", pin)

    def test_schedule_preserves_the_checker_lifetime(self):
        runner = self.collect
        counters = dict(instructions=42, trace_lost=0, buffers_lost=0, gaps=0, matched=1, switches=2)
        with TemporaryDirectory() as name:
            dest = Path(name)
            args = dest, 5, 19, "arena", (4, 7, 18)
            with self.assertRaisesRegex(RuntimeError, "Missing ETW"):
                runner.save_schedule(*args, counters)
            (dest / "switches.txt").touch()
            with self.assertRaisesRegex(RuntimeError, "Incomplete"):
                runner.save_schedule(*args, {**counters, "instructions": None})
            runner.save_schedule(*args, counters)
            self.assertEqual(runner.read(dest / "cases.json")["cases"], [
                dict(name="arena", pid=4, start=7, end=18)])

    def test_project_uses_one_process_and_reports_every_input(self):
        cases = [dict(name=n, size=i, path=Path("exports", n + ".ndjson"))
                 for i, n in enumerate(["a", "b"], 1)]
        with (patch.object(collect.subprocess, "Popen") as start,
              patch.object(collect, "resident", return_value=81),
              patch.object(collect, "process_sample", return_value=(0, 2, 3, 81))):
            child = start.return_value.__enter__.return_value
            child.returncode = 1
            good = b'{"outcome":"accept","accounting":{"input_bytes":"1"}}\n'
            bad = b'{"outcome":"reject"}\n'
            child.communicate.return_value = good + bad, b""
            monitor = collect.Monitor()
            _, reports, peak = monitor.check(cases, "exe", [])
            self.assertEqual(start.call_count, 1)
            self.assertEqual(start.call_args.args[0][1:], ["--", "a.ndjson", "b.ndjson"])
            self.assertEqual([r["outcome"] for r in reports], ["accept", "reject"])
            self.assertEqual((monitor.usage, peak), (dict(cpu_s=2, read_bytes=3, process_exit=1), 81))
            for output in (good, good + bad * 2, bad + good):
                child.communicate.return_value = output, b""
                with self.assertRaises(RuntimeError):
                    monitor.check(cases, "exe", [])
            child.communicate.return_value = good + bad, b""
            child.returncode = 0
            with self.assertRaisesRegex(RuntimeError, "exit"):
                monitor.check(cases, "exe", [])

    def test_timeline_records_one_input(self):
        import timeline
        with (TemporaryDirectory() as folder, patch.object(collect.subprocess, "Popen") as start,
              patch.object(collect, "Monitor") as monitor):
            path, out = Path(folder) / "std.ndjson", Path(folder) / "trace"
            path.write_bytes(b"x")
            meter = start.return_value.__enter__.return_value
            meter.stdout.readline.return_value = "ready\n"
            meter.returncode = 0
            meter.communicate.return_value = ("trace 20 20 0 0\n17 123 4 0 1\n", None)
            report = dict(outcome="accept", resource_profile=collect.arena.ZEN3_PROFILE)
            check = monitor.return_value.check
            check.return_value = ((17, 10, 20), [report], 81)
            timeline.record_windows(out, ["--collector", str(path), "--checker", str(path),
                                          "--input", str(path), "--expected", "accept"])
            self.assertEqual(check.call_args.args[0][0]["name"], "std")
            receipt = collect.read(out / "windows.json")
            self.assertEqual((receipt["report"], receipt["instructions"]), (report, 123))

    def test_counter_receipt_covers_just_the_checker(self):
        meter = Mock(returncode=0)
        for trace, value in [("trace 20 20 0 0", 123), ("trace 20 20 0 1", None)]:
            meter.communicate.return_value = (trace + "\n17 123 4 0 1\n", None)
            with patch("builtins.print"):
                result = collect.count(meter, (17, 10, 20))
            self.assertEqual(result["instructions"], value)
            self.assertNotIn("case_instructions", result)

    def test_training_must_match_both_receipt_and_generator(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            valid, invalid = root / "training.ndjson", root / "invalid.ndjson"
            valid.write_bytes(b"positive")
            invalid.write_bytes(b"negative")
            pins = dict(training_sha256=collect.arena.digest(valid), invalid_sha256=collect.arena.digest(invalid))
            with patch.object(collect, "TRAINING", pins):
                collect.verify_training(root, pins)
                with self.assertRaisesRegex(RuntimeError, "training.ndjson"):
                    collect.verify_training(root, dict(pins, training_sha256="0"*64))
                invalid.write_bytes(b"different")
                matching = dict(pins, invalid_sha256=collect.arena.digest(invalid))
                with self.assertRaisesRegex(RuntimeError, "invalid.ndjson"):
                    collect.verify_training(root, matching)

    def test_check_workload_profile_against_build(self):
        with TemporaryDirectory() as tmp, patch.object(collect, "TRAINING", {}):
            root = Path(tmp)
            profile = root / "raw/merged.profdata"
            profile.parent.mkdir()
            profile.write_bytes(b"training")
            info = dict(workloads={}, profile_sha256=collect.arena.digest(profile))
            collect.verify_training(root, info)
            profile.write_bytes(b"different training")
            with self.assertRaisesRegex(RuntimeError, "Merged PGO profile"):
                collect.verify_training(root, info)

    def test_checker_error_keeps_diagnostic_and_trace_without_publishing(self):
        with (TemporaryDirectory() as folder, patch("builtins.print"),
              patch.object(collect, "room", return_value=104 << 30),
              patch.object(collect.subprocess, "Popen") as start,
              patch.object(collect, "measure") as measure):
            child = start.return_value.__enter__.return_value
            child.returncode = 3
            child.communicate.return_value = b'{"code":"internal.allocation"}', b""

            def fail(group, cases, exe, *, service, **kwargs):
                service.append([1, 2, 3, 4, 5])
                collect.Monitor().check(cases, exe, [])

            measure.side_effect = fail
            out = Path(folder)
            with self.assertRaisesRegex(RuntimeError, "internal.allocation"):
                collect.record(out, "grh", "grh", [dict(size=12, path="input", name="grh")], {},
                               dict(revision="rev", manifest="source"), "exe", {"sha256": "bin"})
            self.assertEqual(collect.read(out / "grh-0.service"), [[1, 2, 3, 4, 5]])
            self.assertFalse((out / "grh-0.json").exists())

    def test_timeout_is_final_on_resume(self):
        with (TemporaryDirectory() as folder, patch("builtins.print"),
              patch.object(collect, "room", return_value=104 << 30) as free,
              patch.object(collect, "measure", return_value=dict(status="timeout", limit_s=3600)) as run):
            spec = dict(manifest="source", revision="branch")
            args = Path(folder), "fermat", "flt", [dict(size=12)], dict(input="x"), spec, "exe", {"sha256": "y"}
            free.return_value -= 1
            with self.assertRaisesRegex(RuntimeError, "Insufficient"):
                collect.record(*args)
            free.return_value += 1
            collect.record(*args)
            collect.record(*args)
            run.assert_called_once()
            self.assertEqual(collect.read(Path(folder) / "flt-0.json")["limit_s"], 3600)

    def test_cumulative_cpu_and_reads(self):
        def times(handle, *fields):
            self.assertEqual(handle.value, 17)
            for ptr, value in zip(fields, [999, 0, 5000000, 30000000], strict=True):
                ct.cast(ptr, ct.POINTER(ct.c_ulonglong))[0] = value
            return 1

        def io(handle, data):
            self.assertEqual(handle.value, 17)
            ct.cast(data, ct.POINTER(ct.c_ulonglong))[3] = 61 << 30
            return 1

        kernel = self.collect.K32
        kernel.GetProcessTimes.side_effect = times
        kernel.GetProcessIoCounters.side_effect = io
        p = SimpleNamespace(_handle=17)
        sample = self.collect.process_sample
        self.assertEqual(sample(p, 20.5, 1024), (20.5, 3.5, 61 << 30, 1024))
        self.assertIsNone(sample(p, 21.5, 0))
        kernel.GetProcessIoCounters.side_effect = None
        kernel.GetProcessIoCounters.return_value = 0
        self.assertIsNone(sample(p, 22.5, 1024))

    def test_minute_update_keeps_the_checker_running(self):
        monitor = collect.Monitor()
        monitor.live = Mock()
        monitor.samples = [(0, 100)] * 1199
        with (patch.object(collect, "resident", return_value=100),
              patch.object(collect, "room", return_value=64 << 30),
              patch.object(collect.time, "monotonic", return_value=60),
              patch.object(monitor.stopped, "wait", side_effect=lambda _: monitor.stopped.set()),
              patch("builtins.print") as log):
            monitor.sample()
        self.assertIsNone(monitor.error)
        monitor.live.kill.assert_not_called()
        log.assert_called_once()

    def test_every_twentieth_poll_only_when_requested(self):
        def times(*fields):
            for ptr, value in zip(fields, (30, 40, 25), strict=True):
                ct.cast(ptr, ct.POINTER(ct.c_ulonglong))[0] = value * 10_000_000
            return 1

        for enabled in (False, True):
            self.collect.K32.GetSystemTimes = Mock(side_effect=times)
            trace = []
            monitor = self.collect.Monitor(service=trace if enabled else None)
            monitor.live = object()
            with (patch.object(self.collect, "resident", return_value=100),
                  patch.object(self.collect, "room", return_value=64 << 30),
                  patch.object(self.collect, "process_sample", side_effect=[None, (7, 2, 3, 100)]) as poll,
                  patch.object(monitor.stopped, "wait"),
                  patch.object(monitor.stopped, "is_set", side_effect=[False] * 41 + [True])):
                monitor.sample()
            self.assertIsNone(monitor.error)
            self.assertEqual(len(monitor.samples), 41)
            self.assertEqual(poll.call_count, 2 if enabled else 0)
            self.assertEqual(self.collect.K32.GetSystemTimes.call_count, int(enabled))
            self.assertEqual(trace, [(7, 2, 3, 100, 35)] if enabled else [])
