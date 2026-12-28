"""Exercise the Windows process counter layout and sampling cadence on any host."""
import ctypes as ct
from importlib.util import module_from_spec, spec_from_file_location
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch


class ProcessTrace(unittest.TestCase):
    def setUp(self):
        spec = spec_from_file_location("collect", Path(__file__).parent / "windows/collect.py")
        self.collect = module_from_spec(spec)
        with patch.object(ct, "WinDLL", create=True):
            spec.loader.exec_module(self.collect)

    def test_published_arena_uses_one_release_and_checks_the_reference_before_launch(self):
        runner = self.collect
        data = runner.read(runner.arena.PINNED_RESULTS)
        spec = dict(budget=16, revision="branch", key="key", manifest="source")
        _, refs = runner.arena.workload(data, arena_514=True)
        profile = runner.arena.STANDARD_PROFILES[21]
        row = dict(jobs=min(runner.arena.available_cpus(), 514), file_scheduling="shared",
                   matched=514, case_usage=dict.fromkeys(refs, {}), case_instructions=dict.fromkeys(refs, 1),
                   instructions=514, resource_profile=profile, trace_lost=0, buffers_lost=0, gaps=0,
                   native_reports={n: dict(json.loads(r["stdout"]), resource_profile=profile)
                                   for n, r in refs.items()},
                   case_exits={n: r["exit_code"] for n, r in refs.items()})
        with (TemporaryDirectory() as directory, patch.object(runner, "HERE", Path(directory)),
              patch.object(runner.arena, "verify_inputs") as verify, patch("builtins.print"),
              patch.object(runner, "room", return_value=64 << 30),
              patch.object(runner, "image", return_value=("current", {"sha256": "x"})),
              patch.object(runner, "measure", return_value=row) as run):
            runner.save(runner.HERE / "arena514-key-auto-0.json", {"file_scheduling": "archived"})
            runner.published_arena(spec, data)
            runner.published_arena(spec, data)
            self.assertEqual(run.call_count, 4)
            self.assertEqual(verify.call_count, 2)
            for call in run.call_args_list:
                self.assertEqual(call.args[2:], ("current", False))
                self.assertTrue(call.kwargs["published"])
                self.assertEqual(len(call.args[1]), 514)
            diagnostic = runner.HERE / "diagnostic"
            diagnostic.mkdir()
            runner.published_arena(spec, data, timeline=diagnostic)
            self.assertEqual(run.call_count, 5)
            self.assertEqual(run.call_args.kwargs["timeline"], diagnostic)
            self.assertTrue(runner.read(diagnostic / "run.json")["diagnostic"])
            self.assertFalse(runner.read(runner.HERE / "arena514-key-shared-0.json")["diagnostic"])
            runner.save(runner.HERE / "arena514-key-shared-0.json",
                        dict(runner.read(runner.HERE / "arena514-key-shared-0.json"), jobs=[2, 22]))
            with self.assertRaisesRegex(RuntimeError, "Conflicting Arena schedule"):
                runner.published_arena(spec, data)
            data["tests"][0]["sha256"] = "stale"
            with self.assertRaisesRegex(ValueError, "pinned"):
                runner.published_arena(spec, data)

    def test_schedule_preserves_exact_lifetimes_across_reused_process_ids(self):
        runner = self.collect
        counters = dict(instructions=42, trace_lost=0, buffers_lost=0, gaps=0, matched=2, switches=2)
        with TemporaryDirectory() as name:
            dest = Path(name)
            args = dest, 5, 19, [dict(name="x"), dict(name="y")], [(4, 7, 11), (4, 12, 18)]
            with self.assertRaisesRegex(RuntimeError, "Missing ETW"):
                runner.save_schedule(*args, counters)
            (dest / "switches.txt").touch()
            with self.assertRaisesRegex(RuntimeError, "Incomplete"):
                runner.save_schedule(*args, {**counters, "instructions": None})
            runner.save_schedule(*args, counters)
            self.assertEqual(runner.read(dest / "cases.json")["cases"], [
                dict(name="x", pid=4, start=7, end=11), dict(name="y", pid=4, start=12, end=18)])

    def test_export_counts_follow_lifetimes_even_when_windows_reuses_a_pid(self):
        meter = Mock(returncode=0)
        rows = "17 123 4 0 1\n17 456 7 0 2\n"
        meter.communicate.return_value = ("trace 20 20 0 0\n" + rows, None)
        targets = [(17, 10, 20), (17, 30, 60)]
        cases = [dict(name="one"), dict(name="two")]
        result = self.collect.count(meter, targets, cases)
        meter.communicate.assert_called_once_with("17 10 20\n17 30 60\n", timeout=60)
        self.assertEqual(result["case_instructions"], {"one": 123, "two": 456})
        self.assertEqual(result["instructions"], 579)
        with self.assertRaisesRegex(RuntimeError, "Duplicate export"):
            self.collect.count(meter, targets, cases[:1] * 2)
        for trace in ("trace 20 20 0 1\n" + rows, "trace 20 20 0 0\n" + rows.splitlines()[0]):
            meter.communicate.return_value = (trace, None)
            with patch("builtins.print"):
                result = self.collect.count(meter, targets, cases)
            self.assertIsNone(result["instructions"])
            self.assertNotIn("case_instructions", result)

    def test_training_inputs_follow_the_selected_build(self):
        runner = self.collect
        with (TemporaryDirectory() as tmp, patch.object(runner, "ROOT", Path(tmp)),
              patch.object(runner, "HERE", Path(tmp) / "experiment")):
            def stage(directory, data):
                directory.mkdir(parents=True, exist_ok=True)
                valid = directory / "training.ndjson"
                invalid = directory / "invalid.ndjson"
                valid.write_bytes(data)
                invalid.write_bytes(b"invalid")
                return dict(training_sha256=runner.arena.digest(valid).upper(),
                            invalid_sha256=runner.arena.digest(invalid).upper())

            shared = stage(runner.ROOT, b"control")
            runner.verify_training({}, shared)
            key = "a" * 12
            directory = runner.HERE / "training" / key
            changed = stage(directory, b"candidate")
            pins = {"training.ndjson": changed["training_sha256"].lower(),
                    "invalid.ndjson": changed["invalid_sha256"].lower()}
            spec = dict(key=key, training=pins)
            runner.verify_training(spec, changed)
            with self.assertRaisesRegex(RuntimeError, "Incomplete"):
                runner.verify_training(dict(spec, training={}), shared)
            # A stale build and its own matching inputs must still fail.
            stage(directory, b"control")
            with self.assertRaisesRegex(RuntimeError, "Unexpected training"):
                runner.verify_training(spec, shared)
            with self.assertRaisesRegex(RuntimeError, "training.ndjson"):
                runner.verify_training(spec, changed)
            stage(directory, b"candidate")
            (directory / "invalid.ndjson").unlink()
            with self.assertRaises(FileNotFoundError):
                runner.verify_training(spec, changed)

    def test_only_grh_skips_the_fork(self):
        runner = self.collect
        with self.assertRaisesRegex(RuntimeError, "GRH"):
            runner.measure("grh", [], None, True)
        builds = {name: dict(key=name, manifest=name, revision=name)
                  for name in ("original16", "current16", "current96")}

        def measure(task, cases, exe, original, *, service):
            self.assertEqual(original, exe == "original16")
            if task == "grh":
                return dict(status="timeout", limit_s=7200)
            return dict(seconds=1, instructions=1, outcomes={}, mismatches=[])

        with (TemporaryDirectory() as directory, patch.object(runner, "HERE", Path(directory)),
              patch.dict(runner.os.environ, {}, clear=True), patch("builtins.print"),
              patch.object(runner, "room", return_value=128 << 30),
              patch.object(runner, "image", side_effect=lambda spec, _: (spec["key"], {"sha256": "x"})),
              patch.object(runner, "inputs", return_value=([], "hash")),
              patch.object(runner, "measure", side_effect=measure) as run):
            runner.save(runner.HERE / "revs.json", builds)
            runner.main()
            runner.main()  # Resuming must also respect the timeout.
            pair = ["current16", "original16"]
            order = pair + pair[::-1] + pair[::-1] + pair
            self.assertEqual([(c.args[0], c.args[2]) for c in run.call_args_list],
                             [(task, name) for task in ("ns", "arena") for name in order]
                             + [("grh", "current96")])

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

    def test_every_twentieth_poll_only_when_requested(self):
        for enabled in (False, True):
            trace = []
            monitor = self.collect.Monitor(service=trace if enabled else None)
            monitor.live[1] = object()
            with (patch.object(self.collect, "resident", return_value=100),
                  patch.object(self.collect, "room", return_value=64 << 30),
                  patch.object(self.collect, "process_sample", side_effect=[None, (7, 2, 3, 100)]) as poll,
                  patch.object(monitor.stopped, "wait"),
                  patch.object(monitor.stopped, "is_set", side_effect=[False] * 41 + [True])):
                monitor.sample()
            self.assertIsNone(monitor.error)
            self.assertEqual(len(monitor.samples), 41)
            self.assertEqual(poll.call_count, 2 if enabled else 0)
            self.assertEqual(trace, [(7, 2, 3, 100)] if enabled else [])
