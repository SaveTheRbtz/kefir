"""Record a proof check or open the separate Kefir Proofiler renderer."""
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
    env = os.environ.copy()
    env.pop("KEFIR_PROOF_RANGES", None)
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
    elif "--cache-stats" in args and Path("/sys/bus/event_source/devices/cpu/events/mem-loads").is_file():
        # Pair data-source samples with allocation lifetimes in this capture.
        # Other CPU profiles retain their original event sets.
        env["KEFIR_PROOF_RANGES"] = "1"
        extra = ["-d", "-e", "cpu/mem-loads,ldlat=30,period=1024,call-graph=no/upp"]
    directory.mkdir(mode=0o700, parents=True, exist_ok=False)
    (directory / "cores.json").write_text(json.dumps(topology()) + "\n")
    # Only the runner and descendants. A switch sample supplies a wait stack.
    # The separate 100 Hz software event supplies sparse user-mode locations.
    # Restricted machines allow user call chains only. Keep the kernel's
    # default ring size there so perf can stay inside its locked-page limit.
    restricted = int(Path("/proc/sys/kernel/perf_event_paranoid").read_text()) >= 2
    chains = ["--user-callchains"] if restricted else ["-m", "512"]
    command = [
        "perf", "record", "--clockid", "mono", "--switch-events", "--sample-cpu",
        "--no-buildid", "--no-buildid-cache", "-g", *chains,
        "-e", "context-switches/period=1/" + ("u" if restricted else ""), "-e", profile,
        *extra, "-o", str(directory / "perf.data"), "--",
        sys.executable, "-B", str(HERE / "arena.py"), *args, "--trace-pids",
        "--output", str(directory / "arena.json"),
    ]
    subprocess.run(command, check=True, env=env)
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
    flags = ["--axiom-policy=allow-all-declared-axioms", collect.MEMORY]
    if options.proof_threads is not None:
        flags.append(f"--proof-threads={options.proof_threads}")
    directory.mkdir(parents=True, exist_ok=False)
    watcher = collect.Monitor()
    with subprocess.Popen([str(options.collector.resolve(strict=True))], cwd=directory,
                          stdin=-1, stdout=-1, text=True) as meter:
        collect.require(meter.stdout.readline().strip() == "ready", "Cannot start ETW")
        watcher.thread.start()
        try:
            target, (report,), peak = watcher.check([case], options.checker.resolve(strict=True), flags)
        finally:
            watcher.stopped.set()
            watcher.thread.join()
        counts = collect.count(meter, target)
    collect.require(counts["instructions"] is not None, "Incomplete capture")
    collect.require(report["resource_profile"] == arena.ZEN3_PROFILE, "Unexpected resource profile")
    collect.require(report["outcome"] == options.expected, "Unexpected checker verdict")
    info = dict(name=case["name"], target=target, peak=peak, report=report, options=flags,
                checker_sha256=arena.digest(options.checker), input_sha256=arena.digest(case["path"]),
                **counts)
    collect.save(directory / "windows.json", info)


def proofiler(action, directory, options):
    """Preserve existing rendering commands in installations with both repos."""
    sibling = HERE.parents[2] / "kefir-proofiler"
    script = Path(os.environ.get("KEFIR_PROOFILER", sibling)) / "proofiler.py"
    if not script.is_file():
        raise SystemExit(
            f"Proofiler missing at {script}. Clone https://github.com/SaveTheRbtz/kefir-proofiler "
            "beside Kefir or set KEFIR_PROOFILER to its directory. Recording works separately."
        )
    # Existing scripts read the entire JSON summary from stdout.
    flags = ["--json"] if action == "render" else []
    return subprocess.call([sys.executable, "-B", str(script), action, str(directory), *options, *flags])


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
    else:
        raise SystemExit(proofiler(args.action, args.directory, args.options))


if __name__ == "__main__":
    main()
