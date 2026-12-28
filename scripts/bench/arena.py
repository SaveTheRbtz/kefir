#!/usr/bin/env python3
"""Measure fresh Kefir checks against a Lean Kernel Arena results.json."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, nullcontext
from copy import copy
import csv
import hashlib
from itertools import groupby
import json
from math import isfinite
import os
from pathlib import Path
import platform
import queue
import signal
import socket
import subprocess
import sys
import tempfile
from time import monotonic
from uuid import uuid4

try:
    import resource
except ImportError:
    resource = None


# All three profiles have a 16 GiB cap. Revision 21 also raises the context
# and expression depth limits from 65,536 to 98,304.
STANDARD_PROFILES = {
    17: "sha256:071e4734f38fcfc62fa4b35684892a3b7f0289453ea88a149c481f8409a05ecc",
    18: "sha256:64521728e3dbb9cb9f6495653568bedeccb3248e0de8c04bcbe47a4549bdd9bf",
    21: "sha256:6587a855f8b838ce336247b19ba136cc224f0ce83d404759ffcbfb82ad31b328",
}

# Published native Kefir hashes its execution policy into profile 21.
# Pin that oracle separately from this branch's numeric profile.
ARENA_514 = "e8b02c1f3f76e789d8c0d0f0fde427a822c5d1a7"
PINNED_RESULTS = Path(__file__).parent / "evidence/arena-514.json"
KEFIR_514 = "c6872b9d46423ae1b7c4e3d22aab07bb970e36c0"
PROFILE_514 = "sha256:1867a8106fb96df97012fcc306cc49b5fd5c90f4c016c6b6f5f47fa7de0f5ada"
ORACLE_514 = "ed3ccaee828de4aee45ddd81e68629013ec3f3a30ba2bbf4d5e127b391a3119b"

# Both generations used the same inputs, profiles and judgments. Keep
# the exact native reports (including accounting) tied to each publication.
_DEC27 = (
    "b1c5c6f914f63ece694f7fd2178b4175ad4130a6",
    "427931638078ccb4cab30fd6a281d182b2cd67217007a2a14defc73cad38d0f3",
)
PUBLICATIONS_514 = {
    ARENA_514: (KEFIR_514, ORACLE_514),
    "2c1a9450204a53fb49a15d32725f036e224f717c": _DEC27,
    "c062d9265a171b14e0503dbc524d0a7874f70dab": _DEC27,
    "0f1680bcad10a23170495b412e58374c0470fdc4": _DEC27,
    "0c37df23febf9602028bf5be22fa23fa67ec452b": _DEC27,
    "adb6c8a60368338cd1d504b712803cb010c30feb": _DEC27,
    "fbf9880c0f0548da8b88c4e699aa30db9246af17": _DEC27,
    "8701363daf6ca24f796b85b1892dfa4da3a4c3ee": _DEC27,
    "a159e694f30351fd951c10bf65782698e3edbd1c": _DEC27,
}


def verify_514(arena, inputs, refs):
    # Pin both the corpus and Kefir reports, including the exact choice
    # for each 'either' case. Reordering rows, refreshing web metadata or
    # updating another checker must not require downloading exports again.
    native = [c["rev"] for c in arena["checkers"] if c["name"] == "kefir"]
    rows = [(name, case["sha256"], case["size"], case["outcome"],
             refs[name]["exit_code"], refs[name]["stdout"])
            for name, case in sorted(inputs.items())]
    digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
    if len(native) != 1 or PUBLICATIONS_514.get(arena["meta"]["git_revision"]) != (native[0], digest):
        raise ValueError("expected the pinned 514-export Arena and native Kefir reference")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def allocator_key(key):
    return key in ("LD_PRELOAD", "MALLOC_CONF", "GLIBC_TUNABLES") or key.startswith("MIMALLOC_")


def allocator_setting(option):
    key, separator, value = option.partition("=")
    if not separator or not allocator_key(key):
        raise argparse.ArgumentTypeError("expected an allocator setting such as LD_PRELOAD=path")
    return key, value


def counters(stream, events):
    stream.seek(0)
    return parse_counts(csv.reader(stream, delimiter=";"), events)


def parse_counts(rows, events):
    counts, coverage = {}, {}
    for row in rows:
        if len(row) < 5 or row[2] not in events:
            continue
        # perf stat prints task-clock in fractional milliseconds. Keep
        # hardware counts as integers, including values above 2**53.
        if row[2] == "task-clock":
            ms = float(row[0])
            if row[1] != "msec" or not isfinite(ms) or ms < 0:
                raise ValueError(f"invalid task-clock measurement: {row}")
            counts[row[2]] = ms
        else:
            counts[row[2]] = int(row[0])
        coverage[row[2]] = float(row[4])
    if counts.keys() != set(events) or not all(0 < p <= 100 for p in coverage.values()):
        raise ValueError(f"missing perf counters for {events}: {coverage}")
    return counts, coverage


def interval_counts(stream, events):
    """Read perf stat -I --summary. Never count the final summary as an interval."""
    stream.seek(0)
    rows = (row for row in csv.reader(stream, delimiter=";") if len(row) >= 6 and row[3] in events)
    samples = []
    totals = None
    previous = 0.0
    for stamp, group in groupby(rows, lambda row: row[0]):
        if totals is not None:
            raise ValueError("more counters after perf summary")
        values = [row[1:] for row in group]
        if len(values) != len(events):
            raise ValueError(f"incomplete or duplicate perf events at {stamp}")
        if stamp == "summary":
            totals = parse_counts(values, events)
            continue
        end = float(stamp)
        if not isfinite(end) or not previous < end:
            raise ValueError(f"invalid perf interval end {stamp}")
        # A process can sleep for the entire interval. Require task-clock
        # and every requested event to report zero running time. A single
        # missing PMU counter on a running task is still an error.
        idle = "task-clock" in events and all(r[0] == "<not counted>" and r[3] == "0" for r in values)
        if idle:
            for row in values:
                row[0] = "0"
        counts, coverage = parse_counts(values, events)
        samples.append(dict(end_seconds=end, counts=counts, coverage_percent=coverage, idle=idle))
        previous = end
    if not samples or totals is None:
        raise ValueError("expected perf intervals and a final summary")
    for event in events:
        # perf prints task-clock to hundredths of a millisecond. Integer
        # counts must reconcile exactly, including the final partial bin.
        error = abs(sum(r["counts"][event] for r in samples) - totals[0][event])
        tolerance = 0.005 * (len(samples) + 1) + 1e-8 if event == "task-clock" else 0
        if error > tolerance:
            raise ValueError(f"{event} intervals do not sum to perf summary")
    return *totals, samples


@contextmanager
def system_counters(events):
    totals = {}
    if not events:
        yield totals
        return

    # perf acknowledges each command. The measured interval covers the
    # checker pool, including the gaps between processes, on the whole host.
    control, peer = socket.socketpair()
    with control, peer, control.makefile("rb") as replies, tempfile.TemporaryFile(mode="w+") as stat:
        fd = peer.fileno()
        command = ["perf", "stat", "-a", "--delay=-1", "--control", f"fd:{fd},{fd}",
                   "--no-big-num", "-x", ";", "--log-fd", str(stat.fileno()), "-e", ",".join(events)]
        control.settimeout(10)

        def switch(action):
            control.sendall(action + b"\n")
            # perf versions may include a trailing NUL after the newline.
            if replies.readline().strip(b"\0\r\n") != b"ack":
                raise OSError("perf did not acknowledge the system counter command")

        with subprocess.Popen(command, pass_fds=(fd, stat.fileno()), stderr=subprocess.PIPE,
                              env={**os.environ, "LC_ALL": "C"}) as perf:
            peer.close()
            try:
                switch(b"enable")
                yield totals
                switch(b"disable")
            finally:
                if perf.poll() is None:
                    perf.send_signal(signal.SIGINT)
                try:
                    _, errors = perf.communicate(timeout=10)
                except subprocess.TimeoutExpired:
                    perf.kill()
                    perf.communicate()
                    raise OSError("perf did not stop its system counters") from None
                if perf.returncode not in (0, -signal.SIGINT, 128 + signal.SIGINT):
                    raise OSError(f"system perf failed: {errors.decode(errors='replace').strip()}")

        stat.seek(0)
        data = stat.read()
        for row in csv.reader(data.splitlines(), delimiter=";"):
            if len(row) < 5 or row[2] not in events:
                continue
            event = row[2]
            if event in totals:
                raise ValueError(f"duplicate system counter {event}")
            value = int(row[0]) if row[0].isdigit() else float(row[0])
            totals[event] = dict(value=value, unit=row[1],
                                 coverage_percent=float(row[4]))
        if totals.keys() != set(events) or any(v["coverage_percent"] <= 0 for v in totals.values()):
            raise ValueError(f"missing system counters for {events}: {data}")


def cache_report(stderr):
    prefix = b'{"cache_stats_version":'
    lines = [line for line in stderr.splitlines() if line.startswith(prefix)]
    if len(lines) != 1:
        raise ValueError("expected one checker cache report on stderr")
    report = json.loads(lines[0])
    caches = report.get("caches")
    if report.get("cache_stats_version") != 1 or not isinstance(caches, dict) or not caches:
        raise ValueError("unrecognized checker cache report")
    for row in caches.values():
        if (not isinstance(row, dict) or not {"hits", "misses"} <= row.keys()
                or any(type(count) is not int or count < 0 for count in row.values())):
            raise ValueError("invalid checker cache counters")
    return caches


def aggregate_caches(results):
    first = results[0]["cache_stats"]
    totals = {name: dict.fromkeys(row, 0) for name, row in first.items()}
    for result in results:
        caches = result["cache_stats"]
        if caches.keys() != first.keys():
            raise ValueError("cache names differ across checker reports")
        for name, row in caches.items():
            if row.keys() != totals[name].keys():
                raise ValueError(f"cache fields differ for {name}")
            sums = totals[name]
            for key, value in row.items():
                sums[key] = max(sums[key], value) if key.startswith("peak_") else sums[key] + value
    return totals


def exit_report(stdout):
    """Keep the checker's verdict when a wrapper returns an unexpected status."""
    if not stdout:
        return "empty checker output"
    try:
        report = json.loads(stdout)
    except (ValueError, RecursionError):
        return f"invalid checker JSON ({len(stdout)} bytes)"
    if not isinstance(report, dict):
        return "missing checker report"
    return f"checker outcome={report.get('outcome')!r} code={report.get('code')!r}"


def interval_exit(run):
    """Recover the status even on versions of perf stat -I that always return zero."""
    stderr, marker, status = run.stderr.rpartition(b"\nKEFIR_EXIT=")
    if not marker or not status.endswith(b"\n") or not status[:-1].isdigit():
        raise ValueError("missing checker exit status in interval mode")
    code = int(status)
    if code > 255 or run.returncode not in (0, code):
        raise ValueError(f"perf interval wrapper exit {run.returncode}, checker exit {code}")
    return subprocess.CompletedProcess(run.args, code, run.stdout, stderr)


def compare_report(name, actual, reference, *, published, allow_accounting_changes):
    """Compare the complete report, retaining the native receipt for audit."""
    actual = actual.copy()
    expected = json.loads(reference["stdout"])
    for field in ("build", "specification"):
        actual.pop(field)
        expected.pop(field)
    profile = actual["resource_profile"]
    reference_profile = PROFILE_514 if published else STANDARD_PROFILES[17]
    allowed = (21,) if published else (18, 21)
    if (allow_accounting_changes and expected["resource_profile"] == reference_profile
            and any(profile == STANDARD_PROFILES[n] for n in allowed)):
        expected["resource_profile"] = profile
    accounting_changes = {}
    for field in ("work_charged", "peak_live_capacity_bytes"):
        previous = expected["accounting"][field]
        current = actual["accounting"][field]
        if current != previous:
            accounting_changes[field] = [previous, current]
            if allow_accounting_changes:
                expected["accounting"][field] = current
    if actual != expected:
        raise ValueError(f"{name}: report differs from Arena\nexpected {expected}\nactual {actual}")
    return accounting_changes


def check(case, reference, args, events, pool_start, background=False):
    name = case["name"]
    interval = getattr(args, "interval_ms", None)
    command = [str(args.checker), "--axiom-policy=allow-all-declared-axioms"]
    published = getattr(args, "arena_514", False)
    if published:
        command.append("--reject-malformed-literals")
    if getattr(args, "cache_stats", False):
        command.append("--cache-stats")
    if args.single_pass:
        command.append("--single-pass")
    if args.proof_threads is not None:
        command.append(f"--proof-threads={args.proof_threads}")
    env = {**os.environ, **dict(getattr(args, "allocator_env", ())),
           "IN": str(args.exports / (name + ".ndjson")), "LC_ALL": "C"}
    with (tempfile.TemporaryFile(mode="w+") if events else nullcontext()) as stat:
        perf_fds = ()
        if events:
            perf_fds = (stat.fileno(),)
            if interval:
                # Arguments stay separate even when a path contains shell syntax.
                script = r'"$@"; rc=$?; printf "\nKEFIR_EXIT=%d\n" "$rc" >&2; exit "$rc"'
                command = ["sh", "-c", script, "sh", *command]
            command = ["perf", "stat", "--no-big-num", "-x", ";", "--log-fd", str(stat.fileno()),
                       "-e", ",".join(events), "--", *command]
            if interval:
                command[2:2] = ["-I", str(interval), "--summary"]
        start = monotonic()
        flags = getattr(subprocess, "IDLE_PRIORITY_CLASS", 0) if background else 0
        if getattr(args, "trace_pids", False):
            # A timeline needs the actual checker PID, even when several
            # exports start concurrently. Keep the ordinary timer unchanged.
            with subprocess.Popen(command, env=env, stdout=-1, stderr=-1, creationflags=flags) as child:
                out, err = child.communicate()
                run = subprocess.CompletedProcess(command, child.returncode, out, err)
        else:
            run = subprocess.run(command, env=env, capture_output=True, creationflags=flags, pass_fds=perf_fds)
        seconds = monotonic() - start
        if interval:
            run = interval_exit(run)
        if env.get("LD_PRELOAD") and b"cannot be preloaded" in run.stderr:
            raise ValueError(f"{name}: {run.stderr.decode(errors='replace').strip()}")
        if run.returncode != reference["exit_code"]:
            command_name = "perf stat" if events and not interval else "checker"
            raise ValueError(f"{name}: {command_name} exit {run.returncode}, "
                             f"expected {reference['exit_code']}, {exit_report(run.stdout)}, "
                             f"stderr={run.stderr.decode(errors='replace')!r}")
        actual = json.loads(run.stdout)
        profile = actual["resource_profile"]
        accounting_changes = compare_report(name, actual, reference, published=published,
                                            allow_accounting_changes=args.allow_accounting_changes)
        if interval:
            counts, coverage, samples = interval_counts(stat, events)
        else:
            counts, coverage = counters(stat, events) if events else ({}, {})
    row = dict(name=name, outcome=actual["outcome"], resource_profile=profile,
                start_seconds=start - pool_start, seconds=seconds, counts=counts,
                coverage_percent=coverage, accounting_changes=accounting_changes)
    if published:
        # Sixteen input_error reports have a verified malformed-literal
        # exit of 1. Never relabel the JSON outcome or allow exit 3.
        row.update(exit_code=run.returncode, expected=case["outcome"])
    if interval:
        row["intervals"] = samples
    if getattr(args, "trace_pids", False):
        row.update(pid=child.pid, background=background)
        if "KEFIR_PROOF_SPANS" in env:
            row["attempts"] = [line.decode("utf-8") for line in run.stderr.splitlines()
                               if line.startswith(b"PROOF_SPAN ")]
    if getattr(args, "cache_stats", False):
        row["cache_stats"] = cache_report(run.stderr)
    return row


def available_cpus():
    if hasattr(os, "process_cpu_count"):
        return os.process_cpu_count() or 1
    if hasattr(os, "sched_getaffinity"):
        return len(os.sched_getaffinity(0)) or 1
    return os.cpu_count() or 1


def child_cpu_seconds():
    """Cumulative CPU service of reaped children, including per-file profiler wrappers."""
    if resource is None:
        return None
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def host_busy_seconds():
    """Cumulative execution time across the entire Linux host."""
    if sys.platform != "linux":
        return None
    try:
        with open("/proc/stat", "rb") as stats:
            label, *fields = stats.readline().split()
        if label != b"cpu":
            return None
        # Guest execution is already included in user and nice.
        user, nice, system, idle, iowait, irq, softirq = map(int, fields[:7])
        ticks = os.sysconf("SC_CLK_TCK")
        if ticks > 0 and min(user, nice, system, irq, softirq) >= 0:
            return (user + nice + system + irq + softirq) / ticks
    except (OSError, ValueError):
        pass
    return None


def idle_file_worker():
    # Linux scheduler policy is per thread and inherited by its child checker.
    if hasattr(os, "SCHED_IDLE") and hasattr(os, "sched_setscheduler"):
        try:
            os.sched_setscheduler(0, os.SCHED_IDLE, os.sched_param(0))
        except PermissionError:
            pass


def run_files(cases, jobs, check_one, *, foreground_jobs=None):
    if not cases:
        return [], 0, 0
    if jobs is None:
        cpus = min(available_cpus(), len(cases))
        # A large checker can use every CPU after its serial input phase.
        # Limit concurrent readers. Smaller exports stay eligible on idle CPUs.
        large = sum(case["size"] >= 8 << 20 for case in cases)
        limit = 2 if foreground_jobs is None else foreground_jobs
        normal_jobs = min(limit, cpus, large) if large else cpus
        idle_jobs = min(cpus - normal_jobs, len(cases) - large)
    else:
        normal_jobs, idle_jobs = jobs, 0
    if not idle_jobs:
        with ThreadPoolExecutor(max_workers=normal_jobs) as pool:
            return list(pool.map(check_one, cases)), normal_jobs, 0

    large_files, small_files = queue.SimpleQueue(), queue.SimpleQueue()
    results = [None] * len(cases)
    for index, case in enumerate(cases):
        pending = large_files if case["size"] >= 8 << 20 else small_files
        pending.put((index, case))

    def drain(pending, idle=False):
        for work in pending:
            while True:
                try:
                    index, case = work.get_nowait()
                except queue.Empty:
                    break
                results[index] = check_one(case, idle)

    with ThreadPoolExecutor(normal_jobs) as normal, ThreadPoolExecutor(
        idle_jobs, initializer=idle_file_worker
    ) as idle:
        work = [normal.submit(drain, (large_files, small_files)) for _ in range(normal_jobs)]
        work.extend(idle.submit(drain, (small_files,), True) for _ in range(idle_jobs))
        for future in work:
            future.result()
    return results, normal_jobs, idle_jobs


def measure(args, cases, refs, events, binary_hash, arena):
    with system_counters(args.system_events.split(",") if args.system_events else []) as system:
        host_start = host_busy_seconds()
        cpu_start = child_cpu_seconds()
        start = monotonic()

        def check_one(case, background=False):
            return check(case, refs[case["name"]], args, events, start, background)

        results, normal, idle = run_files(cases, args.jobs, check_one,
                                          foreground_jobs=getattr(args, "foreground_jobs", None))
        elapsed = monotonic() - start
        cpu_end = child_cpu_seconds()
        host_end = host_busy_seconds()
    counts = Counter()
    for row in results:
        counts.update(row["counts"])
    profiles = {row["resource_profile"] for row in results}
    if len(profiles) != 1:
        raise ValueError("resource profile changed across exports")
    summary = dict(run_id=uuid4().hex, arena=arena["meta"]["git_revision"], checker_sha256=binary_hash,
                   resource_profile=profiles.pop(),
                   cases=len(results), jobs=normal + idle, single_pass=args.single_pass, proof_threads=args.proof_threads,
                   elapsed_seconds=elapsed, outcomes=Counter(r["outcome"] for r in results),
                   counts=counts, accounting_changed=sum(bool(r["accounting_changes"]) for r in results),
                   minimum_coverage_percent={e: min(r["coverage_percent"][e] for r in results) for e in events})
    if getattr(args, "arena_514", False):
        revision, oracle = PUBLICATIONS_514[summary["arena"]]
        summary["reference"] = dict(revision=revision, oracle_sha256=oracle,
                                    resource_profile=PROFILE_514, reject_malformed_literals=True)
        summary["arena_verdicts"] = Counter(("accept", "reject")[r["exit_code"]] for r in results)
    if getattr(args, "interval_ms", None):
        # With perf stat -I, RUSAGE_CHILDREN can include just perf itself.
        # Keep task-clock separate and suppress misleading occupancy estimates.
        summary["interval_ms"] = args.interval_ms
    elif cpu_start is not None:
        summary["child_cpu_seconds"] = cpu_end - cpu_start
    if host_start is not None and host_end is not None and host_end >= host_start:
        summary["host_busy_cpu_seconds"] = host_end - host_start
    if getattr(args, "trace_pids", False):
        summary["trace_pids"] = True
        summary["monotonic_start"] = start
        summary["checker_path"] = str(args.checker)
    if args.jobs is None:
        summary["file_scheduling"] = dict(foreground_jobs=normal, background_jobs=idle)
    if hasattr(os, "sched_getaffinity"):
        summary["cpus"] = ",".join(map(str, sorted(os.sched_getaffinity(0))))
    allocator = {k: v for k, v in os.environ.items() if allocator_key(k)}
    allocator.update(args.allocator_env)
    summary["environment"] = dict(host=platform.node(), arch=platform.machine(),
                                  kernel=platform.release(), allocator=allocator)
    if system:
        summary["system_counters"] = system
    if getattr(args, "cache_stats", False):
        summary["cache_stats_enabled"] = True
        summary["cache_stats"] = aggregate_caches(results)
    if events:
        from variation import counter_times

        # Do all conversions after stopping the pool timer.
        for row in [summary, *results]:
            row.update(counter_times([[row]], lambda values: values[0][0]))
            for sample in row.get("intervals", ()):
                sample.update(counter_times([[sample]], lambda values: values[0][0]))
    return {**summary, "results": results}


def verify_inputs(cases, exports):
    # Verify corpus identity after timing so the runner itself never warms inputs.
    verify = monotonic()

    def verify_one(case):
        path = exports / (case["name"] + ".ndjson")
        if path.stat().st_size != case["size"] or digest(path) != case["sha256"]:
            raise ValueError(f"{path}: export differs from Arena")

    # A digest is sequential within a file. Different exports can be
    # hashed independently. Consume map in input order to surface the
    # same first failure even when smaller exports finish earlier.
    with ThreadPoolExecutor(max_workers=available_cpus()) as pool:
        list(pool.map(verify_one, cases))
    return monotonic() - verify


def compare(args, cases, refs, events, arena, *, run_one=None):
    from variation import summarize

    baseline = copy(args)
    baseline.checker = args.baseline.resolve(strict=True)
    baseline.allocator_env = args.baseline_allocator_env
    if getattr(args, "baseline_foreground_jobs", None) is not None:
        baseline.foreground_jobs = args.baseline_foreground_jobs
    arms = {"baseline": baseline, "candidate": copy(args)}
    for spec in args.also:
        if len(spec) < 2:
            raise ValueError("--also needs a name and a checker path")
        name, executable, *settings = spec
        if not name or name in arms or name == "order":
            raise ValueError(f"reserved or duplicate comparison name: {name!r}")
        extra = copy(args)
        extra.checker = Path(executable).resolve(strict=True)
        try:
            extra.allocator_env = [allocator_setting(s) for s in settings]
        except argparse.ArgumentTypeError as error:
            raise ValueError(f"{name}: {error}") from error
        arms[name] = extra
    configured = set()
    for name, jobs, workers in args.concurrency:
        if name not in arms or name in configured:
            raise ValueError(f"unknown or repeated --concurrency arm: {name!r}")
        if getattr(arms[name], "foreground_jobs", None) is not None:
            raise ValueError(f"cannot combine a foreground limit with --concurrency for {name!r}")
        jobs, workers = int(jobs), int(workers)
        if jobs < 1 or workers < 1:
            raise ValueError("--concurrency requires positive job and proof-worker counts")
        arms[name].jobs = jobs
        arms[name].proof_threads = workers
        configured.add(name)
    # Check for replacement or mutation between trials. Read the fixed
    # corpus to verify its hashes once, after both arms finish.
    executables = set(arm.checker for arm in arms.values())
    paths = [*executables, *(args.exports / (c["name"] + ".ndjson") for c in cases)]

    def identity():
        stats = (path.stat() for path in paths)
        return [(s.st_dev, s.st_ino, s.st_size, s.st_mtime_ns, s.st_ctime_ns) for s in stats]

    initial = identity()
    hashes = {path: digest(path) for path in executables}
    trials = []
    for block in range(args.pairs):
        order = list(arms)
        if len(order) > 2:
            # Every pair of blocks mirrors the same order. Rotate later pairs
            # so a third arm need not always occupy the middle position.
            offset = (block // 2) % len(order)
            order = order[offset:] + order[:offset]
        if (block + int(args.candidate_first)) % 2:
            order.reverse()
        trial = {"order": order}
        for arm in order:
            options = arms[arm]
            trial[arm] = (run_one or measure)(options, cases, refs, events, hashes[options.checker], arena)
            seconds = trial[arm]["elapsed_seconds"]
            print(f"pair {block + 1}/{args.pairs} {arm} {seconds:.3f}s", file=sys.stderr, flush=True)
            if identity() != initial:
                raise ValueError("a checker or export changed during the comparison")
        trials.append(trial)
    verification = verify_inputs(cases, args.exports)
    if identity() != initial:
        raise ValueError("a checker or export changed during hash verification")
    comparison = summarize([(t["baseline"], t["candidate"]) for t in trials])
    report = dict(comparison=comparison, trials=trials, verification_seconds=verification)
    summary = {k: v for k, v in comparison.items() if k != "by_case"}
    if len(arms) > 2:
        report["additional_comparisons"] = {}
        summary["additional_comparisons"] = {}
        for name in list(arms)[2:]:
            result = summarize([(t["baseline"], t[name]) for t in trials])
            report["additional_comparisons"][name] = result
            summary["additional_comparisons"][name] = {k: v for k, v in result.items() if k != "by_case"}
    return report, summary


def workload(arena, selected=None, *, arena_514=False):
    inputs = {case["name"]: case for case in arena["tests"]}
    native = [r for r in arena["results"] if r["checker"] == "kefir"]
    refs = {r["test"]: r for r in native}
    if len(inputs) != len(arena["tests"]) or len(native) != len(refs) or inputs.keys() != refs.keys():
        raise ValueError("Arena must contain a Kefir reference for each distinct input")
    if arena_514:
        verify_514(arena, inputs, refs)
    elif arena.get("meta", {}).get("git_revision") in PUBLICATIONS_514:
        raise ValueError("the 514-export publication requires --arena-514")
    names = selected if selected is not None else list(inputs)
    if not names:
        raise ValueError("Arena must contain at least one selected export")
    if len(set(names)) != len(names) or set(names) - inputs.keys():
        raise ValueError("unknown or duplicate case")
    return sorted((inputs[n] for n in names), key=lambda case: -case["size"]), refs


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exports", type=Path, required=True, help="directory of <case name>.ndjson files")
    parser.add_argument("--results", type=Path, default=PINNED_RESULTS,
                        help="published results.json (defaults to the 514-export reference)")
    parser.add_argument("--arena-514", action="store_true",
                        help="require the 514-export reference and enable the Arena literal policy")
    parser.add_argument("--checker", type=Path, required=True)
    parser.add_argument("--baseline", type=Path, help="checker to pair with --checker")
    parser.add_argument("--also", nargs="+", action="append", default=[], metavar="ARG",
                        help="compare NAME CHECKER [KEY=VALUE ...] against the same fresh baseline per block")
    parser.add_argument("--concurrency", nargs=3, action="append", default=[],
                        metavar=("ARM", "JOBS", "WORKERS"),
                        help="set the process count and proof workers per process for one comparison arm")
    parser.add_argument("--allocator-env", type=allocator_setting, action="append", default=[],
                        metavar="KEY=VALUE", help="override an allocator setting for --checker")
    parser.add_argument("--baseline-allocator-env", type=allocator_setting, action="append", default=[],
                        metavar="KEY=VALUE", help="override an allocator setting for --baseline")
    parser.add_argument("--pairs", type=int, default=1, help="number of fresh comparison pairs")
    parser.add_argument("--candidate-first", action="store_true", help="reverse the first pair's order")
    parser.add_argument("--case", action="append", help="select a named case (default: full Arena)")
    parser.add_argument("--jobs", type=int,
                        help="fixed number of checker processes (default: use available CPUs)")
    parser.add_argument("--foreground-jobs", type=int, metavar="N",
                        help="limit simultaneous large files in the automatic schedule (default: 2)")
    parser.add_argument("--baseline-foreground-jobs", type=int, metavar="N",
                        help="override --foreground-jobs for the baseline only")
    parser.add_argument("--events", default="", help="comma-separated perf hardware events or task-clock")
    parser.add_argument("--interval-ms", type=int,
                        help="record per-check perf intervals, defaulting to both instruction clocks and task-clock")
    parser.add_argument("--system-events", default="",
                        help="comma-separated system-wide perf events over the checker interval")
    parser.add_argument("--proof-threads", type=int, metavar="N",
                        help="number of proof workers per checker process")
    parser.add_argument("--single-pass", action="store_true", help="pass --single-pass to the checker")
    parser.add_argument("--trace-pids", action="store_true",
                        help="include checker PIDs and monotonic timestamps for timeline.py")
    parser.add_argument("--cache-stats", action="store_true",
                        help="include per-export cache counts and suite totals from a cache-stats build")
    parser.add_argument("--allow-accounting-changes", action="store_true",
                        help="record work and capacity changes and allow pinned profile transitions "
                             "(17 to 18 or 21, or published 21 to local 21 for --arena-514)")
    parser.add_argument("--output", type=Path, help="write the summary and per-case counts as JSON")
    args = parser.parse_args()
    if args.interval_ms is not None:
        if args.interval_ms <= 0:
            parser.error("--interval-ms must be positive")
        if not args.events:
            args.events = "instructions,instructions:u,task-clock"
    if args.trace_pids and (args.baseline or args.events or args.system_events):
        parser.error("--trace-pids requires a single run without counter wrappers")
    if args.proof_threads is not None and args.proof_threads < 1:
        parser.error("--proof-threads must be positive")
    if args.jobs is not None and args.jobs < 1:
        parser.error("--jobs must be positive")
    if args.baseline_foreground_jobs is not None and args.baseline is None:
        parser.error("--baseline-foreground-jobs requires --baseline")
    for limit in (args.foreground_jobs, args.baseline_foreground_jobs):
        if limit is not None and (limit < 1 or args.jobs is not None):
            parser.error("foreground limits must be positive and cannot be combined with --jobs")
    args.checker = args.checker.resolve(strict=True)
    events = args.events.split(",") if args.events else []
    arena = json.loads(args.results.read_bytes())
    if args.results == PINNED_RESULTS or arena.get("meta", {}).get("git_revision") in PUBLICATIONS_514:
        args.arena_514 = True
    cases, refs = workload(arena, args.case, arena_514=args.arena_514)
    if args.baseline is not None:
        if args.pairs < 1:
            parser.error("--pairs must be positive")
        report, summary = compare(args, cases, refs, events, arena)
    else:
        if args.pairs != 1 or args.candidate_first or args.baseline_allocator_env or args.also or args.concurrency:
            parser.error("--pairs, --candidate-first, --baseline-allocator-env, --also and --concurrency require --baseline")
        report = measure(args, cases, refs, events, digest(args.checker), arena)
        report["verification_seconds"] = verify_inputs(cases, args.exports)
        summary = {k: v for k, v in report.items() if k != "results"}
    if args.output:
        args.output.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(str(error))
