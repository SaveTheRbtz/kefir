"""Record the scheduler events for a fresh Arena run or a Windows proof."""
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
    directory.mkdir(parents=True, exist_ok=False)
    (directory / "cores.json").write_text(json.dumps(topology()) + "\n")
    # Only the runner and descendants. A switch sample supplies a wait stack.
    # The separate 100 Hz software event supplies sparse user-mode locations.
    command = [
        "perf", "record", "--clockid", "mono", "--switch-events", "--sample-cpu",
        "--no-buildid", "--no-buildid-cache", "-m", "512", "-g",
        "-e", "context-switches/period=1/", "-e", "cpu-clock/period=10000000/u",
        "-o", str(directory / "perf.data"), "--",
        sys.executable, "-B", str(HERE / "arena.py"), *args, "--trace-pids",
        "--output", str(directory / "arena.json"),
    ]
    subprocess.run(command, check=True)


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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["record", "record-windows"])
    parser.add_argument("directory", type=Path)
    parser.add_argument("options", nargs=argparse.REMAINDER, help="arena.py options for record")
    args = parser.parse_args()
    if args.action == "record":
        record(args.directory, args.options)
    elif args.action == "record-windows":
        record_windows(args.directory, args.options)


if __name__ == "__main__":
    main()
