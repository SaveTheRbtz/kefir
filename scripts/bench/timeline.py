"""Record one fresh Arena run under perf, then build an offline proof timeline."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent


def topology():
    """Keep SMT siblings together even under a sparse affinity mask."""
    groups = {}
    for cpu in sorted(os.sched_getaffinity(0)):
        base = Path(f"/sys/devices/system/cpu/cpu{cpu}/topology")
        package, core = (int((base / f).read_text()) for f in ("physical_package_id", "core_id"))
        groups.setdefault((package, core), []).append(cpu)
    return [[f"P{p} · C{c}", cpus] for (p, c), cpus in sorted(groups.items())]


def record(directory, args):
    options = argparse.ArgumentParser(add_help=False, allow_abbrev=False)
    events = options.add_mutually_exclusive_group()
    events.add_argument("--l3-miss-period", type=int)
    events.add_argument("--lbr-cycle-period", type=int)
    opt, args = options.parse_known_args(args)
    profile = "cpu-clock/period=10000000/u"
    extra = []
    if opt.lbr_cycle_period is not None:
        if opt.lbr_cycle_period <= 0:
            raise ValueError("cycle period must be positive")
        # A software clock cannot request the hardware branch stack.
        profile = f"cycles/period={opt.lbr_cycle_period},call-graph=lbr/u"
        extra = ["-c", str(opt.lbr_cycle_period)]
    elif opt.l3_miss_period is not None:
        if opt.l3_miss_period <= 0:
            raise ValueError("L3 miss period must be positive")
        # A stack's innermost frame can point past the load. Request the
        # sample IP alone for this event, retaining stacks for switch-outs.
        # A vendor event alias can carry its own default period. Set the
        # count explicitly too. The two software events set their periods
        # locally, so this does not retune the clock or switch sampling.
        extra = ["-e", f"mem_load_retired.l3_miss/period={opt.l3_miss_period},call-graph=no/upp",
                 "-c", str(opt.l3_miss_period)]
    directory.mkdir(parents=True, exist_ok=False)
    (directory / "cores.json").write_text(json.dumps(topology()) + "\n")
    # Only the runner and descendants. A switch sample supplies a wait stack.
    # The separate 100 Hz software event supplies sparse user-mode locations.
    command = [
        "perf", "record", "--clockid", "mono", "--switch-events", "--sample-cpu",
        "--no-buildid", "--no-buildid-cache", "-m", "512", "-g",
        "-e", "context-switches/period=1/", "-e", profile,
        *extra, "-o", str(directory / "perf.data"), "--",
        sys.executable, "-B", str(HERE / "arena.py"), *args, "--trace-pids",
        "--output", str(directory / "arena.json"),
    ]
    subprocess.run(command, check=True)
    if opt.lbr_cycle_period is not None:
        (directory / "lbr-period.txt").write_text(f"{opt.lbr_cycle_period}\n")


def record_windows(directory, args):
    """A short, single-check diagnostic with the normal Windows safety floor."""
    import arena
    from windows import collect

    parser = argparse.ArgumentParser(description=record_windows.__doc__)
    parser.add_argument("--collector", type=Path, required=True)
    parser.add_argument("--checker", type=Path, required=True)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--expected", choices=collect.CODES, required=True)
    parser.add_argument("--proof-threads", type=int)
    options = parser.parse_args(args)
    case = dict(name=options.input.stem, path=options.input.resolve(strict=True),
                size=options.input.stat().st_size)
    flags = ["--axiom-policy=allow-all-declared-axioms", "--single-pass"]
    if options.proof_threads is not None:
        flags.append(f"--proof-threads={options.proof_threads}")
    directory.mkdir(parents=True, exist_ok=False)
    watcher = collect.Monitor()
    with subprocess.Popen([str(options.collector.resolve(strict=True))], cwd=directory,
                          stdin=-1, stdout=-1, text=True) as meter:
        collect.require(meter.stdout.readline().strip() == "ready", "Cannot start ETW")
        watcher.thread.start()
        try:
            target, report, peak = watcher.check(case, False, options.checker.resolve(strict=True), flags)
        finally:
            watcher.stopped.set()
            watcher.thread.join()
        counts = collect.count(meter, [target])
    collect.require(counts["instructions"] is not None, "Incomplete capture")
    collect.require(report["outcome"] == options.expected, "Unexpected checker verdict")
    info = dict(name=case["name"], target=target, peak=peak, report=report, options=flags,
                checker_sha256=arena.digest(options.checker), input_sha256=arena.digest(case["path"]),
                **counts)
    collect.save(directory / "windows.json", info)


def compare(left, right, *, html=None):
    """Compare two diagnostic captures without treating samples as replicates."""
    def load(directory):
        def read(name):
            return json.loads((directory / name).read_text())
        stats = read("summary.json")
        stats.setdefault("shortfall_s", stats["capacity_gap_s"] - stats["gap_with_ready_s"])
        if (directory / "windows.json").exists():
            report = read("windows.json")
            workload = report["input_sha256"], report["report"]["outcome"]
        else:
            report = read("arena.json")
            workload = (report["arena"], read("cores.json"),
                        sorted((r["name"], r["outcome"]) for r in report["results"]))
        if report["checker_sha256"] != stats["binary"]:
            raise ValueError("stale timeline summary")
        return stats, workload
    a, expected = load(left)
    b, actual = load(right)
    if expected != actual or a["by_cpu_s"].keys() != b["by_cpu_s"].keys():
        raise ValueError("different inputs, outcomes or CPUs")
    if html is not None:
        import trace_pair
        trace_pair.write(html, left, right, a, b)
    print("Diagnostic seconds                   before       after       delta")

    def line(label, x, y):
        print(f"{label:<32} {x:10.3f}  {y:10.3f}  {y-x:+10.3f}")

    for key in ("wall_s", "scheduled_s", "capacity_gap_s", "gap_with_ready_s", "shortfall_s",
                "full_core_gap_s"):
        line(key, a[key], b[key])
    if a["source"] == "Linux perf":
        for active in (False, True):
            line("gap with teams" if active else "gap outside worker teams",
                 *(sum(r["gap_s"] for r in d["team_windows"] if bool(r["teams"]) == active)
                   for d in (a, b)))
        tails = [{r["name"]: r["last_two_finishes_apart_s"] for r in d["largest_exports"]
                  if "last_two_finishes_apart_s" in r} for d in (a, b)]
        for name in sorted(tails[0].keys() & tails[1].keys()):
            line("last finish gap · " + name, tails[0][name], tails[1][name])
    if "worker_tails" in a and "worker_tails" in b:
        shares = [{r["name"]: r["shortfall_share_s"] for r in d["worker_tails"]}
                  for d in (a, b)]
        common = shares[0].keys() & shares[1].keys()
        for name in sorted(common, key=lambda k: (-max(s[k] for s in shares), k)):
            line("tail share (CPU-s) · " + name, shares[0][name], shares[1][name])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["record", "record-windows", "render", "compare"])
    parser.add_argument("directory", type=Path)
    parser.add_argument("options", nargs=argparse.REMAINDER, help="arena.py options for record")
    args = parser.parse_args()
    if args.action == "record":
        record(args.directory, args.options)
    elif args.action == "record-windows":
        record_windows(args.directory, args.options)
    elif args.action == "compare":
        options = argparse.ArgumentParser(description=compare.__doc__)
        options.add_argument("right", type=Path)
        options.add_argument("--html", type=Path, help="write a new offline comparison page")
        opt = options.parse_args(args.options)
        compare(args.directory, opt.right, html=opt.html)
    else:
        from prooftrace import render
        options = argparse.ArgumentParser(description="Symbolize a live Windows recording")
        options.add_argument("--image", type=Path)
        render(args.directory, image=options.parse_args(args.options).image)


if __name__ == "__main__":
    main()
