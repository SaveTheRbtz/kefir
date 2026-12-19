#!/usr/bin/env python3
"""Measure fresh Kefir checks against a Lean Kernel Arena results.json."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, nullcontext
from copy import copy
import csv
import hashlib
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


# The standard profiles differ only in charging_revision. Keep all limits
# pinned, including the 16 GiB cap, even in an accounting comparison.
STANDARD_PROFILES = {
    17: "sha256:071e4734f38fcfc62fa4b35684892a3b7f0289453ea88a149c481f8409a05ecc",
    18: "sha256:64521728e3dbb9cb9f6495653568bedeccb3248e0de8c04bcbe47a4549bdd9bf",
}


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
    counts = {}
    coverage = {}
    stream.seek(0)
    data = stream.read()
    for row in csv.reader(data.splitlines(), delimiter=";"):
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
    if counts.keys() != set(events) or min(coverage.values()) <= 0:
        raise ValueError(f"missing perf counters for {events}: {data}")
    return counts, coverage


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


def closure_report(stderr):
    """Add complete per-thread records. Serial checks have no worker rows."""
    base = ("attempts", "completed", "infer", "check", "infer_fallback",
            "compare", "convert_fallback", "apply", "bind", "materialize")
    heads = ("type_heads", "term_heads", "fixed_pairs", "single_delta",
             "shared_delta", "definitions")
    total = Counter(dict.fromkeys(base, 0))
    fields = None
    for line in stderr.splitlines():
        if not line.startswith(b"MACHINE "):
            continue
        pairs = [item.partition("=") for item in line.decode("ascii").split()[1:]]
        if fields is None:
            # Accept the previous worker format, but never mix versions
            # or silently fill in missing counters on just one thread.
            fields = base if len(pairs) == len(base) else base + heads
        if (len(pairs) != len(fields) or {k for k, _, _ in pairs} != set(fields)
                or not all(value.isdecimal() for _, _, value in pairs)):
            raise ValueError("malformed closure machine counters")
        row = {k: int(v) for k, _, v in pairs}
        if (row["completed"] > row["attempts"] or row["convert_fallback"] > row["compare"]
                or row["materialize"] > row["bind"]):
            raise ValueError("inconsistent closure machine counters")
        if "type_heads" in row and (
                row["fixed_pairs"] + row["shared_delta"] > row["type_heads"] + row["term_heads"]
                or row["definitions"] > row["bind"]):
            raise ValueError("inconsistent conversion counters")
        total.update(row)
    return total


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


def check(case, reference, args, events, pool_start, background=False):
    name = case["name"]
    command = [str(args.checker), "--axiom-policy=allow-all-declared-axioms"]
    if getattr(args, "cache_stats", False):
        command.append("--cache-stats")
    if args.single_pass:
        command.append("--single-pass")
    if args.proof_threads is not None:
        command.append(f"--proof-threads={args.proof_threads}")
    env = {**os.environ, **dict(getattr(args, "allocator_env", ())),
           "IN": str(args.exports / (name + ".ndjson")), "LC_ALL": "C"}
    if getattr(args, "closure_stats", False):
        env["KEFIR_MACHINE_STATS"] = "1"
    with (tempfile.TemporaryFile(mode="w+") if events else nullcontext()) as stat:
        perf_fds = ()
        if events:
            perf_fds = (stat.fileno(),)
            command = ["perf", "stat", "--no-big-num", "-x", ";", "--log-fd", str(stat.fileno()),
                       "-e", ",".join(events), "--", *command]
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
        if env.get("LD_PRELOAD") and b"cannot be preloaded" in run.stderr:
            raise ValueError(f"{name}: {run.stderr.decode(errors='replace').strip()}")
        if run.returncode != reference["exit_code"]:
            command_name = "perf stat" if events else "checker"
            raise ValueError(f"{name}: {command_name} exit {run.returncode}, "
                             f"expected {reference['exit_code']}, {exit_report(run.stdout)}, "
                             f"stderr={run.stderr.decode(errors='replace')!r}")
        actual = json.loads(run.stdout)
        expected = json.loads(reference["stdout"])
        for field in ("build", "specification"):
            actual.pop(field)
            expected.pop(field)
        profile = actual["resource_profile"]
        if (args.allow_accounting_changes and profile == STANDARD_PROFILES[18]
                and expected["resource_profile"] == STANDARD_PROFILES[17]):
            expected["resource_profile"] = profile
        accounting_changes = {}
        for field in ("work_charged", "peak_live_capacity_bytes"):
            previous = expected["accounting"][field]
            current = actual["accounting"][field]
            if current != previous:
                accounting_changes[field] = [previous, current]
                if args.allow_accounting_changes:
                    expected["accounting"][field] = current
        if actual != expected:
            raise ValueError(f"{name}: report differs from Arena\nexpected {expected}\nactual {actual}")
        counts, coverage = counters(stat, events) if events else ({}, {})
    row = dict(name=name, outcome=actual["outcome"], resource_profile=profile,
                start_seconds=start - pool_start, seconds=seconds, counts=counts,
                coverage_percent=coverage, accounting_changes=accounting_changes)
    if getattr(args, "trace_pids", False):
        row.update(pid=child.pid, background=background)
        if "KEFIR_PROOF_SPANS" in env:
            row["attempts"] = [line.decode("utf-8") for line in run.stderr.splitlines()
                               if line.startswith(b"PROOF_SPAN ")]
    if getattr(args, "cache_stats", False):
        row["cache_stats"] = cache_report(run.stderr)
    if getattr(args, "closure_stats", False):
        row["closure_stats"] = closure_report(run.stderr)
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
    if cpu_start is not None:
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
    if getattr(args, "closure_stats", False):
        totals = Counter()
        for row in results:
            totals.update(row["closure_stats"])
        summary["closure_stats"] = totals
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


def compare(args, cases, refs, events, arena):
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
            trial[arm] = measure(options, cases, refs, events, hashes[options.checker], arena)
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exports", type=Path, required=True, help="directory of <case name>.ndjson files")
    parser.add_argument("--results", type=Path, required=True, help="published Arena results.json")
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
    parser.add_argument("--system-events", default="",
                        help="comma-separated system-wide perf events over the checker interval")
    parser.add_argument("--proof-threads", type=int, metavar="N",
                        help="number of proof workers per checker process")
    parser.add_argument("--single-pass", action="store_true", help="pass --single-pass to the checker")
    parser.add_argument("--trace-pids", action="store_true",
                        help="include checker PIDs and monotonic timestamps for timeline.py")
    parser.add_argument("--closure-stats", action="store_true",
                        help="collect per-export and total worker counts from a closure-machine-stats build")
    parser.add_argument("--cache-stats", action="store_true",
                        help="include per-export cache counts and suite totals from a cache-stats build")
    parser.add_argument("--allow-accounting-changes", action="store_true",
                        help="record work and peak changes, including standard charging revision 17 to 18")
    parser.add_argument("--output", type=Path, help="write the summary and per-case counts as JSON")
    args = parser.parse_args()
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
    inputs = {case["name"]: case for case in arena["tests"]}
    refs = {r["test"]: r for r in arena["results"] if r["checker"] == "kefir"}
    if len(inputs) != len(arena["tests"]) or inputs.keys() != refs.keys():
        parser.error("Arena must contain a Kefir reference for each distinct input")
    names = args.case if args.case is not None else list(inputs)
    if not names:
        parser.error("Arena must contain at least one selected export")
    if len(set(names)) != len(names) or set(names) - inputs.keys():
        parser.error("unknown or duplicate case")
    cases = sorted((inputs[n] for n in names), key=lambda case: -case["size"])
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
