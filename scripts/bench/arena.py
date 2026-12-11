#!/usr/bin/env python3
"""Measure fresh Kefir checks against a Lean Kernel Arena results.json."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from copy import copy
import csv
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import socket
import subprocess
import sys
import tempfile
from time import monotonic
from uuid import uuid4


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


def counters(path, events):
    counts = {}
    coverage = {}
    with path.open() as stream:
        for row in csv.reader(stream, delimiter=";"):
            if len(row) < 5 or row[2] not in events:
                continue
            counts[row[2]] = int(row[0])
            coverage[row[2]] = float(row[4])
    if counts.keys() != set(events) or min(coverage.values()) <= 0:
        raise ValueError(f"missing perf counters for {events}: {path.read_text()}")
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
    with control, peer, control.makefile("rb") as replies, tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "system.stat"
        fd = peer.fileno()
        command = ["perf", "stat", "-a", "--delay=-1", "--control", f"fd:{fd},{fd}",
                   "--no-big-num", "-x", ";", "-o", str(path), "-e", ",".join(events)]
        control.settimeout(10)

        def switch(action):
            control.sendall(action + b"\n")
            # perf versions may include a trailing NUL after the newline.
            if replies.readline().strip(b"\0\r\n") != b"ack":
                raise OSError("perf did not acknowledge the system counter command")

        with subprocess.Popen(command, pass_fds=(fd,), stderr=subprocess.PIPE,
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

        with path.open() as stream:
            for row in csv.reader(stream, delimiter=";"):
                if len(row) < 5 or row[2] not in events:
                    continue
                event = row[2]
                if event in totals:
                    raise ValueError(f"duplicate system counter {event}")
                value = int(row[0]) if row[0].isdigit() else float(row[0])
                totals[event] = dict(value=value, unit=row[1],
                                     coverage_percent=float(row[4]))
        if totals.keys() != set(events) or any(v["coverage_percent"] <= 0 for v in totals.values()):
            raise ValueError(f"missing system counters for {events}: {path.read_text()}")


def check(case, reference, args, events, pool_start):
    name = case["name"]
    command = [str(args.checker), "--axiom-policy=allow-all-declared-axioms"]
    if args.single_pass:
        command.append("--single-pass")
    if args.proof_threads is not None:
        command.append(f"--proof-threads={args.proof_threads}")
    env = {**os.environ, **dict(getattr(args, "allocator_env", ())),
           "IN": str(args.exports / (name + ".ndjson")), "LC_ALL": "C"}
    with tempfile.TemporaryDirectory() as directory:
        stat = Path(directory) / "stat"
        if events:
            command = ["perf", "stat", "--no-big-num", "-x", ";", "-o", str(stat),
                       "-e", ",".join(events), "--", *command]
        start = monotonic()
        run = subprocess.run(command, env=env, capture_output=True)
        seconds = monotonic() - start
        if env.get("LD_PRELOAD") and b"cannot be preloaded" in run.stderr:
            raise ValueError(f"{name}: {run.stderr.decode(errors='replace').strip()}")
        if run.returncode != reference["exit_code"]:
            raise ValueError(f"{name}: exit {run.returncode}, expected {reference['exit_code']}: "
                             f"{run.stderr.decode(errors='replace')}")
        actual = json.loads(run.stdout)
        expected = json.loads(reference["stdout"])
        for field in ("build", "specification"):
            actual.pop(field)
            expected.pop(field)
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
    return dict(name=name, outcome=actual["outcome"], start_seconds=start - pool_start, seconds=seconds, counts=counts,
                coverage_percent=coverage, accounting_changes=accounting_changes)


def measure(args, cases, refs, events, binary_hash, arena):
    with system_counters(args.system_events.split(",") if args.system_events else []) as system:
        start = monotonic()
        with ThreadPoolExecutor(max_workers=args.jobs) as pool:
            results = list(pool.map(lambda c: check(c, refs[c["name"]], args, events, start), cases))
        elapsed = monotonic() - start
    counts = Counter()
    for row in results:
        counts.update(row["counts"])
    summary = dict(run_id=uuid4().hex, arena=arena["meta"]["git_revision"], checker_sha256=binary_hash,
                   cases=len(results), jobs=args.jobs, single_pass=args.single_pass, proof_threads=args.proof_threads,
                   elapsed_seconds=elapsed, outcomes=Counter(r["outcome"] for r in results),
                   counts=counts, accounting_changed=sum(bool(r["accounting_changes"]) for r in results),
                   minimum_coverage_percent={e: min(r["coverage_percent"][e] for r in results) for e in events})
    if hasattr(os, "sched_getaffinity"):
        summary["cpus"] = ",".join(map(str, sorted(os.sched_getaffinity(0))))
    allocator = {k: v for k, v in os.environ.items() if allocator_key(k)}
    allocator.update(args.allocator_env)
    summary["environment"] = dict(host=platform.node(), arch=platform.machine(),
                                  kernel=platform.release(), allocator=allocator)
    if system:
        summary["system_counters"] = system
    return {**summary, "results": results}


def verify_inputs(cases, exports):
    # Verify corpus identity after timing so the runner itself never warms inputs.
    verify = monotonic()
    for case in cases:
        path = exports / (case["name"] + ".ndjson")
        if path.stat().st_size != case["size"] or digest(path) != case["sha256"]:
            raise ValueError(f"{path}: export differs from Arena")
    return monotonic() - verify


def compare(args, cases, refs, events, arena):
    from variation import summarize

    baseline = copy(args)
    baseline.checker = args.baseline.resolve(strict=True)
    baseline.allocator_env = args.baseline_allocator_env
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
    parser.add_argument("--jobs", type=int, default=1, help="number of independent checker processes")
    parser.add_argument("--events", default="", help="comma-separated perf hardware count events")
    parser.add_argument("--system-events", default="",
                        help="comma-separated system-wide perf events over the checker interval")
    parser.add_argument("--proof-threads", type=int, metavar="N",
                        help="number of proof workers per checker process")
    parser.add_argument("--single-pass", action="store_true", help="pass --single-pass to the checker")
    parser.add_argument("--allow-accounting-changes", action="store_true",
                        help="record differences in charged work and peak capacity")
    parser.add_argument("--output", type=Path, help="write the summary and per-case counts as JSON")
    args = parser.parse_args()
    if args.proof_threads is not None and args.proof_threads < 1:
        parser.error("--proof-threads must be positive")
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    args.checker = args.checker.resolve(strict=True)
    events = args.events.split(",") if args.events else []
    arena = json.loads(args.results.read_bytes())
    inputs = {case["name"]: case for case in arena["tests"]}
    refs = {r["test"]: r for r in arena["results"] if r["checker"] == "kefir"}
    if len(inputs) != len(arena["tests"]) or inputs.keys() != refs.keys():
        parser.error("Arena must contain a Kefir reference for each distinct input")
    names = args.case if args.case is not None else list(inputs)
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
