"""Measure staged exports with one release under an exclusive Windows host lease."""
import argparse
import csv
import ctypes as ct
from collections import Counter
from datetime import datetime, timezone
import json
from math import fsum
import os
from pathlib import Path
import statistics
import subprocess
import threading
import time

import arena

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
GIB = 1 << 30
PERIOD = 0.05
GRH_TIMEOUT = 2 * 60 * 60
K32 = ct.WinDLL("kernel32", use_last_error=True) if os.name == "nt" else None
NATIVE = {
    "ns": "26f0c44e978c3069112027a76ac5bf2a9a157829a504e5b0dc62804152481877",
    "grh": "5ea74b912147c5c93cc2b6d70cc727cf908df2f62ac6a20480a3fa02f6be244e",
}
CODES = {"accept": 0, "reject": 1, "decline": 2}


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def now():
    return datetime.now(timezone.utc).isoformat()


def read(path):
    return json.loads(path.read_bytes())


def save(path, data):
    tmp = path.with_suffix(".part")
    tmp.write_text(json.dumps(data, separators=(",", ":")) + "\n")
    tmp.replace(path)


def qpc():
    tick = ct.c_longlong()
    require(K32.QueryPerformanceCounter(ct.byref(tick)), "QPC unavailable")
    return tick.value


def room():
    # MEMORYSTATUSEX, including physical and commit headroom.
    m = (ct.c_ulonglong * 8)()
    m[0] = ct.sizeof(m)
    require(K32.GlobalMemoryStatusEx(ct.byref(m)), "GlobalMemoryStatusEx failed")
    return min(m[2], m[4])


def resident(proc, *, peak=False):
    # PROCESS_MEMORY_COUNTERS on x64. Keep the Popen object alive for the
    # full read, so a recycled PID can never refer to another process.
    m = (ct.c_size_t * 10)()
    m[0] = ct.sizeof(m)
    if not K32.K32GetProcessMemoryInfo(ct.c_void_p(int(proc._handle)), ct.byref(m), ct.sizeof(m)):
        if peak or proc.poll() is None:
            raise ct.WinError(ct.get_last_error())
        return 0
    return m[1 if peak else 2]


class CheckTimeout(Exception):
    def __init__(self, last_sample, exit_code):
        super().__init__("Checker exceeded its wall time limit")
        self.last_sample = last_sample
        self.exit_code = exit_code


def process_sample(proc, timestamp, working_set):
    """Get cumulative process CPU seconds and transfer bytes, even on timeout."""
    handle = ct.c_void_p(int(proc._handle))
    times = (ct.c_ulonglong * 4)()
    io = (ct.c_ulonglong * 6)()
    if (working_set > 0 and
            K32.GetProcessTimes(handle, *(ct.byref(times, 8 * i) for i in range(4))) and
            K32.GetProcessIoCounters(handle, ct.byref(io))):
        return timestamp, (times[2] + times[3]) / 1e7, io[3], working_set
    return None


class Monitor:
    def __init__(self, timeout=None, service=None):
        self.timeout = timeout
        self.service = service
        self.live = {}
        self.usage = {}
        self.exits = {}
        self.stopped = threading.Event()
        self.samples = []
        self.error = None
        self.thread = threading.Thread(target=self.sample)

    def sample(self):
        deadline = time.monotonic()
        try:
            while not self.stopped.is_set():
                if room() < 8 * GIB:
                    raise MemoryError("Host headroom below 8 GiB")
                live = self.live.copy()
                value = sum(resident(p) for p in live.values())
                t = time.monotonic()
                self.samples.append((t, value))
                if self.service is not None and len(self.samples) % 20 == 0 and live:
                    proc, = live.values()
                    row = process_sample(proc, t, value)
                    if row is not None:
                        self.service.append(row)
                if len(self.samples) % 1200 == 0:
                    print(now(), "live", len(live), "resident", value, flush=True)
                deadline += PERIOD
                if deadline < t:
                    deadline = t + PERIOD
                self.stopped.wait(deadline - t)
        except BaseException as err:
            self.error = err
            for child in self.live.copy().values():
                child.kill()

    def check(self, case, exe, options):
        if self.error:
            raise self.error
        args = [str(exe), *options]
        env = dict(os.environ, IN=str(case["path"]), LC_ALL="C")
        start = qpc()
        with subprocess.Popen(args, env=env, stdout=-1, stderr=-1) as child:
            self.live[child.pid] = child
            try:
                if self.error:
                    child.kill()
                    raise self.error
                try:
                    out, err = child.communicate(timeout=self.timeout)
                except subprocess.TimeoutExpired:
                    last_sample = now()
                    if child.poll() is None:
                        child.kill()
                        child.communicate()
                        if self.error:
                            raise self.error
                        raise CheckTimeout(last_sample, child.returncode) from None
                    out, err = child.communicate()
                end = qpc()
                high = resident(child, peak=True)
                # The process handle still names this invocation after exit.
                # A PID alone can already identify a different Arena child.
                final = process_sample(child, end, high)
                if final is not None:
                    _, cpu, reads, _ = final
                    self.usage[case["name"]] = dict(cpu_s=cpu, read_bytes=reads)
            finally:
                self.live.pop(child.pid, None)
        if self.error:
            raise self.error
        require(child.returncode in CODES.values(), (case["name"], child.returncode, err[:256]))
        report = json.loads(out)
        if "reference" in case:
            require(child.returncode == case["reference"]["exit_code"], case["name"])
            self.exits[case["name"]] = child.returncode
        else:
            require(child.returncode == CODES[report["outcome"]], "Inconsistent checker exit")
        if report["outcome"] == "accept":
            require(int(report["accounting"]["input_bytes"]) == case["size"], "Truncated acceptance")
        return (child.pid, start, end), report, high


def count(meter, targets, cases=None):
    lines = "".join("%d %d %d\n" % item for item in targets)
    text, _ = meter.communicate(lines, timeout=60)
    header, *rows = text.splitlines()
    marker, total, measured, lost, buffers = header.split()
    counts = [list(map(int, line.split())) for line in rows]
    valid = (meter.returncode == 0 and marker == "trace" and int(lost) == int(buffers) == 0
             and [r[0] for r in counts] == [t[0] for t in targets]
             and all(n and switches and not gaps and threads
                     for _, n, switches, gaps, threads in counts))
    if not valid:
        print("Counter unavailable", header, len(rows), [r for r in counts if r[3]][:10])
    result = dict(instructions=sum(r[1] for r in counts) if valid else None,
                  switches=sum(r[2] for r in counts), threads=sum(r[4] for r in counts),
                  trace_lost=int(lost), buffers_lost=int(buffers), matched=len(counts),
                  gaps=sum(r[3] for r in counts))
    if valid and cases is not None:
        # The collector resolves each PID within its start/end bounds and
        # returns rows in request order. Keep that order across PID reuse.
        result["case_instructions"] = {c["name"]: row[1]
                                       for c, row in zip(cases, counts, strict=True)}
        require(len(result["case_instructions"]) == len(counts), "Duplicate export")
    return result


def verify_training(spec, receipt, root=None):
    # Older comparisons trained every build on one shared pair. When
    # comparing generators, pin the intended inputs independently of the
    # build receipt so reusing an old profile cannot pass as a new trial.
    files = {"training.ndjson": "training_sha256", "invalid.ndjson": "invalid_sha256"}
    directory = root or ROOT
    if "training" in spec:
        pins = spec["training"]
        require(isinstance(pins, dict) and pins.keys() == files.keys(), "Incomplete training inputs")
        directory = HERE / "training" / spec["key"]
        for name, field in files.items():
            require(pins[name] == receipt[field].lower(), f"Unexpected training input: {name}")
    for name, field in files.items():
        path = directory / name
        require(arena.digest(path) == receipt[field].lower(), str(path))


def image(spec, root=None):
    root = root or ROOT
    key = spec["key"]
    directory = root / ("kefir-workers-" + key)
    manifest = directory / "release-manifest.json"
    require(arena.digest(manifest) == spec["manifest"] and key == spec["manifest"][:12], "Manifest changed")
    for path, digest in read(manifest)["files"].items():
        require(arena.digest(directory / path) == digest, path)
    name = f"hostworkers-{key}-rust1.95.0-msvc-znver3-o3-fat-pgo"
    exe = root / "bin" / (name + ".exe")
    info = read(exe.with_suffix(".json"))
    expected = dict(source_manifest_id=key, mode="pgo", lto="fat", cpu="znver3",
                    target="x86_64-pc-windows-msvc", codegen_units=1, opt_level=3,
                    features=[],
                    overflow_checks=True, allocator="Windows system")
    require(all(info[k] == v for k, v in expected.items()), info)
    verify_training(spec, info, root)
    for file, field in ((exe, "sha256"),
                        (directory.with_name(directory.name + ".tar.gz"), "source_archive_sha256")):
        require(arena.digest(file) == info[field].lower(), str(file))
    require(len(info["profile_sha256"]) == 64, "Missing training profile")
    profile = (directory / "src/resource/profile.rs").read_text()
    require(f'MANAGED_LIVE_BYTES: u64 = {spec["budget"] * GIB};' in profile, "Budget")
    info.pop("symbol_dir", None)
    return exe, info


def inventory():
    from windows import math_cases

    def records(name):
        with (HERE / name).open(newline="") as f:
            return list(csv.DictReader(f))

    pins = {r["case"]: r["sha256"] for r in records("source-inputs.csv")}
    prepared = read(HERE / "published.json")
    pins.update({name: r["sha256"] for name, r in prepared.items()})
    jobs = math_cases.names(HERE / "jobs.csv")
    result = {"arena": {"arena514": None}, "math": {n: pins.get(n) for n in jobs},
              "formal": {r["case"]: pins[r["case"]] for r in records("formal-math.csv")}}
    for name, digest in NATIVE.items():
        result[name] = {name: digest}
    for r in records("mit-solutions.csv"):
        group = {"lsernau/grh-lean": "short-grh", "anthropics/fermats-last-theorem": "fermat",
                 "AndrewVSutherland/alpoge-anon-claude": "alpoge"}[r["repo"]]
        result.setdefault(group, {})[r["case"]] = r["sha256"]
    return result


def save_schedule(directory, start, end, cases, targets, counters):
    require(counters["instructions"] is not None, "Incomplete schedule counters")
    require((directory / "switches.txt").is_file(), "Missing ETW timeline")
    bounds = [dict(name=case["name"], pid=pid, start=lo, end=hi)
              for case, (pid, lo, hi) in zip(cases, targets, strict=True)]
    fields = ("trace_lost", "buffers_lost", "gaps", "matched", "switches")
    save(directory / "cases.json", dict(start=start, end=end, cases=bounds, cpu_count=os.cpu_count(),
                                        **{key: counters[key] for key in fields}))


def measure(task, cases, exe, original=False, *, service=None, timeline=None):
    published = task == "arena"
    require(task != "grh" or not original, "GRH runs on the branch only")
    options = ["--axiom-policy=allow-all-declared-axioms"]
    if published:
        require(not original, "Arena 514 requires the current checker")
        options.append("--reject-malformed-literals")
    watcher = Monitor(GRH_TIMEOUT, service) if task == "grh" else Monitor()
    collector = HERE / ("timeline.exe" if timeline else "instructions.exe")
    if timeline:
        timeline.mkdir(parents=True, exist_ok=False)
    with subprocess.Popen([str(collector)], cwd=timeline, stdin=-1, stdout=-1, text=True) as meter:
        require(meter.stdout.readline().strip() == "ready", "Cannot start instruction counters")
        def check(case):
            return watcher.check(case, exe, options)

        when = now()
        if timeline:
            start_tick = qpc()
        start = time.monotonic()
        watcher.thread.start()
        try:
            jobs, workers = arena.run_files(cases, None, check)
            end = time.monotonic()
            if timeline:
                end_tick = qpc()
        except CheckTimeout as stopped:
            # Close the counter session without treating a partial run as a sample.
            meter.communicate("", timeout=60)
            if watcher.error:
                raise watcher.error
            return dict(status="timeout", started=when, last_sample=stopped.last_sample,
                        runner_exit=now(), exit_code=stopped.exit_code, limit_s=GRH_TIMEOUT)
        finally:
            watcher.stopped.set()
            watcher.thread.join()
        if watcher.error:
            raise watcher.error
        targets, reports, peaks = zip(*jobs)
        counters = count(meter, targets, cases if published else None)
    if len(watcher.usage) == len(cases):
        usage = {case["name"]: watcher.usage[case["name"]] for case in cases}
        counters.update(cpu_s=fsum(v["cpu_s"] for v in usage.values()),
                        read_bytes=sum(v["read_bytes"] for v in usage.values()))
        if published:
            counters["case_usage"] = usage
    profiles = {r["resource_profile"] for r in reports}
    require(len(profiles) == 1, "Multiple resource profiles")
    profile = profiles.pop()
    if task == "grh":
        require(profile == "sha256:b12b608ee324120c222efbd9405517b2e7fd804aaf01c9d474bd51b8c45b3b35", profile)
    elif published:
        require(profile in arena.LOCAL_PROFILES_514, profile)
        counters["native_reports"] = {c["name"]: r for c, r in zip(cases, reports, strict=True)}
        counters["case_exits"] = watcher.exits
        for case, report in zip(cases, reports, strict=True):
            arena.compare_report(case["name"], report, case["reference"],
                                 published=True, allow_accounting_changes=True)
    else:
        require(profile == arena.STANDARD_PROFILES[17 if original else 25], profile)
    stamps, rss = zip(*watcher.samples)
    gaps = [b-a for a,b in zip([start, *stamps], [*stamps, end])]
    # A maximum across distinct per-process peaks is not the batch peak.
    peak = max(rss) if published else peaks[0]
    require(peak >= max(rss), "Inconsistent Windows high-water mark")
    if timeline:
        save_schedule(timeline, start_tick, end_tick, cases, targets, counters)
    return dict(utc=when, seconds=end-start, peak=peak, sampled_peak=max(rss),
                median=statistics.median(rss),
                samples=len(rss), period=PERIOD, max_gap=max(gaps), jobs=workers, file_scheduling="shared",
                options=options, resource_profile=profile, outcomes=Counter(r["outcome"] for r in reports),
                report=None if published else reports[0], **counters)


def prepare(exports, group, name, pin):
    if group == "arena":
        cases, refs = arena.workload(read(arena.PINNED_RESULTS), arena_514=True)
        arena.verify_inputs(cases, exports)
        for case in cases:
            case.update(path=exports / (case["name"] + ".ndjson"), reference=refs[case["name"]])
        return cases, dict(input=arena.digest(arena.PINNED_RESULTS), corpus=arena.ARENA_514,
                           reference=arena.KEFIR_514, oracle_sha256=arena.ORACLE_514)
    path = exports / (name + ".ndjson")
    digest = arena.digest(path)
    meta = dict(input=digest)
    if pin is None:
        from windows import math_cases
        source = read(path.with_suffix(".json"))
        require(group == "math" and source["name"] == name and source["sha256"] == digest, name)
        math_cases.verify_export(source["export"])
        meta["export"] = source["export"]
    else:
        require(digest == pin, path)
    return [dict(name=name, path=path, size=path.stat().st_size, sha256=digest)], meta


def record(output, group, name, cases, meta, spec, exe, info, timeline=None):
    budget = 96 if group == "grh" else 16
    require(spec["budget"] == budget, name)
    blocks = 4 if not timeline and group in ("arena", "ns", "formal", "short-grh") else 1
    for block in range(blocks):
        path = timeline / "run.json" if timeline else output / f"{name}-{block}.json"
        stamp = dict(task=name, group=group, block=block, budget=budget, revision=spec["revision"],
                     binary=info["sha256"], source=spec["manifest"], proof_threads=None,
                     logical_cpus=os.cpu_count(), bytes=sum(c["size"] for c in cases), **meta)
        if path.exists():
            previous = read(path)
            require(stamp.items() <= previous.items(), f"Conflicting receipt for {name}")
            if previous.get("status") != "timeout":
                require(previous["jobs"] == min(arena.available_cpus(), len(cases)), "Conflicting schedule")
            continue
        require(room() >= (104 if budget == 96 else 40) * GIB, "Insufficient free memory")
        print(now(), "start", name, block, flush=True)
        service = [] if group == "grh" else None
        row = measure(group, cases, exe, service=service, timeline=timeline)
        if row.get("status") != "timeout":
            require(row["jobs"] == min(arena.available_cpus(), len(cases)), "Unexpected scheduler width")
            if row["instructions"] is None:
                save(path.with_suffix(".gap"), dict(row, **stamp))
                raise RuntimeError(f"Missing counters for {name}")
        save(path, dict(row, **stamp))
        if service:
            save(path.with_suffix(".service"), service)


def campaign(root, timeline=None):
    require(ct.sizeof(ct.c_void_p) == 8, "Use 64-bit Python")
    require(arena.available_cpus() == os.cpu_count(), "Expected all processors")
    require(not any(k.startswith(("KEFIR_", "LLVM_PROFILE_")) for k in os.environ), "Unexpected profile settings")
    specs = read(root / "specs.json")
    require(len(specs) == 2 and {s["budget"] for s in specs} == {16, 96}
            and len({s["revision"] for s in specs}) == 1, "Expected one revision at both budgets")
    images = {s["budget"]: (s, *image(s, root)) for s in specs}
    output = root / "results"
    if not timeline:
        output.mkdir(exist_ok=True)
        for budget, (_, _, info) in images.items():
            path = output / f"build{budget}.json"
            require(not path.exists() or read(path) == info, "Mixed builds")
            save(path, info)
    for group, tasks in inventory().items():
        if timeline and group != "arena":
            continue
        exports = root / "exports" / group
        for name, pin in tasks.items():
            if group != "arena" and not (exports / (name + ".ndjson")).exists():
                print("No staged input for", name)
                continue
            cases, meta = prepare(exports, group, name, pin)
            record(output, group, name, cases, meta, *images[96 if group == "grh" else 16], timeline)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="release directory with specs.json, binaries and exports")
    parser.add_argument("--timeline", type=Path, help="record only an Arena diagnostic in this new directory")
    args = parser.parse_args()
    campaign(args.root.resolve(), args.timeline)
