"""Exercise the Windows process counter layout and sampling cadence on any host."""
import ctypes as ct
from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch


class ProcessTrace(unittest.TestCase):
    def setUp(self):
        spec = spec_from_file_location("collect", Path(__file__).parent / "windows/collect.py")
        self.collect = module_from_spec(spec)
        with patch.object(ct, "WinDLL", create=True):
            spec.loader.exec_module(self.collect)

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
