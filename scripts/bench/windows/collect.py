"""Measure staged exports with one release under an exclusive Windows host lease."""
import argparse
import csv
import ctypes as ct
from collections import Counter
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import statistics
import subprocess
import threading
import time
import tomllib

import arena

HERE = Path(__file__).resolve().parent
GIB = 1 << 30
PERIOD = 0.05
TIMEOUT = 60 * 60
K32 = ct.WinDLL("kernel32", use_last_error=True) if os.name == "nt" else None
TRAINING = {
    "arithmetic_sha256": "8b59c39c74427ea79f65c0eb50c1f729cb2bf6be1da121dbaed1d3e22f2ba6cf",
    "training_sha256": "9dda1b88af239bc1bdcb4292aa3141be54f577bfc3c34b8238f9ca08cf35a488",
    "invalid_sha256": "f18502a63c3414b3866f4095cd58bbdec1af22e76da4fca9deb473bc714f01c6",
}
ALLOCATOR = "mimalloc 3.3.2 (static)"
BUDGET_GIB = 96
MEMORY = f"--memory={BUDGET_GIB * 1024}"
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


def busy_seconds():
    """Cumulative CPU service across the host. Windows includes idle time in kernel time."""
    idle, kernel, user = ct.c_ulonglong(), ct.c_ulonglong(), ct.c_ulonglong()
    if K32.GetSystemTimes(ct.byref(idle), ct.byref(kernel), ct.byref(user)):
        return (kernel.value + user.value - idle.value) / 1e7


class Monitor:
    def __init__(self, timeout=None, service=None):
        self.timeout = timeout
        self.service = service
        self.live = None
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
                proc = self.live
                value = resident(proc) if proc else 0
                t = time.monotonic()
                self.samples.append((t, value))
                if self.service is not None and len(self.samples) % 20 == 0 and proc:
                    row = process_sample(proc, t, value)
                    if row is not None:
                        self.service.append((*row, busy_seconds()))
                if len(self.samples) % 1200 == 0:
                    print(now(), "resident", value, flush=True)
                deadline += PERIOD
                if deadline < t:
                    deadline = t + PERIOD
                self.stopped.wait(deadline - t)
        except BaseException as err:
            self.error = err
            if child := self.live:
                child.kill()

    def check(self, cases, exe, options):
        if self.error:
            raise self.error
        # The full Arena fits in a Windows command line using relative paths.
        paths = [Path(case["path"]).absolute() for case in cases]
        cwd = os.path.commonpath([p.parent for p in paths])
        args = [str(Path(exe).absolute()), *options, "--", *(os.path.relpath(p, cwd) for p in paths)]
        env = dict(os.environ, LC_ALL="C")
        start = qpc()
        with subprocess.Popen(args, cwd=cwd, env=env, stdout=-1, stderr=-1) as child:
            self.live = child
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
                usage = process_sample(child, end, high)
            finally:
                self.live = None
        if self.error:
            raise self.error
        require(child.returncode in CODES.values(), (child.returncode, out[:2048], err[:256]))
        reports = [json.loads(line) for line in out.splitlines()]
        require(len(reports) == len(cases), "Missing or extra checker report")
        exits = []
        for case, report in zip(cases, reports, strict=True):
            if "reference" in case:
                arena.compare_report(case["name"], report, case["reference"],
                                     published=True, allow_accounting_changes=True)
                exits.append(case["reference"]["exit_code"])
            else:
                exits.append(CODES[report["outcome"]])
            if report["outcome"] == "accept":
                require(int(report["accounting"]["input_bytes"]) == case["size"], "Truncated acceptance")
        require(child.returncode == max(exits), "Inconsistent checker exit")
        require(usage, "Missing process statistics")
        self.usage = dict(cpu_s=usage[1], read_bytes=usage[2], process_exit=child.returncode)
        return (child.pid, start, end), reports, high


def count(meter, targets):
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
    return result


def verify_training(root, info):
    for key, expected in TRAINING.items():
        path = root / (key.removesuffix("_sha256") + ".ndjson")
        require(info[key].lower() == arena.digest(path) == expected, f"Unexpected training input: {path}")


def image(spec, root):
    key = spec["key"]
    directory = root / ("kefir-workers-" + key)
    manifest = directory / "release-manifest.json"
    require(arena.digest(manifest) == spec["manifest"] and key == spec["manifest"][:12], "Manifest changed")
    for path, digest in read(manifest)["files"].items():
        require(arena.digest(directory / path) == digest, path)
    version = tomllib.loads((directory / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    name = f"hostworkers-{key}-rust{version}-msvc-znver3-o3-fat-pgo"
    exe = root / "bin" / (name + ".exe")
    info = read(exe.with_suffix(".json"))
    require(f"release: {version}" in info["rust"].splitlines(), "Wrong Rust toolchain")
    expected = dict(source_manifest_id=key, mode="pgo", lto="fat", cpu="znver3",
                    target="x86_64-pc-windows-msvc", codegen_units=1, opt_level=3,
                    features=[],
                    overflow_checks=True, allocator=ALLOCATOR)
    require(all(info[k] == v for k, v in expected.items()), info)
    verify_training(root, info)
    for file, field in ((exe, "sha256"),
                        (directory.with_name(directory.name + ".tar.gz"), "source_archive_sha256")):
        require(arena.digest(file) == info[field].lower(), str(file))
    require(len(info["profile_sha256"]) == 64, "Missing training profile")
    info.pop("symbol_dir", None)
    return exe, info


def records(name):
    with (HERE / name).open(newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def inventory():
    from windows import math_cases

    pins = {r["case"]: r["sha256"] for r in records("source-inputs.csv")}
    prepared = read(HERE / "published.json")
    pins.update({name: r["sha256"] for name, r in prepared.items()})
    jobs = math_cases.names(HERE / "jobs.csv")
    result = {"arena": {"arena514": None}, "math": {n: pins.get(n) for n in jobs},
              "formal": {r["case"]: pins[r["case"]] for r in records("formal-math.csv")}}
    result["library"] = {r["case"]: r["sha256"] for r in records("projects.csv")}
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


def measure(task, cases, exe, *, service=None, timeline=None):
    published = task == "arena"
    options = ["--axiom-policy=allow-all-declared-axioms", MEMORY]
    if published:
        options.append("--reject-malformed-literals")
    watcher = Monitor(TIMEOUT, service)
    collector = HERE / ("timeline.exe" if timeline else "instructions.exe")
    if timeline:
        timeline.mkdir(parents=True, exist_ok=False)
    with subprocess.Popen([str(collector)], cwd=timeline, stdin=-1, stdout=-1, text=True) as meter:
        require(meter.stdout.readline().strip() == "ready", "Cannot start instruction counters")
        when = now()
        if timeline:
            start_tick = qpc()
        start = time.monotonic()
        watcher.thread.start()
        try:
            target, reports, peak = watcher.check(cases, exe, options)
            end = time.monotonic()
            if timeline:
                end_tick = qpc()
        except CheckTimeout as stopped:
            # Close the counter session without treating a partial run as a sample.
            meter.communicate("", timeout=60)
            if watcher.error:
                raise watcher.error
            return dict(status="timeout", started=when, last_sample=stopped.last_sample,
                        runner_exit=now(), exit_code=stopped.exit_code, limit_s=TIMEOUT)
        finally:
            watcher.stopped.set()
            watcher.thread.join()
        if watcher.error:
            raise watcher.error
        counters = count(meter, [target])
    counters.update(watcher.usage)
    profile = arena.ZEN3_PROFILE
    require(all(r["resource_profile"] == profile for r in reports), "Unexpected resource profile")
    if len(cases) > 1:
        counters["native_reports"] = {c["name"]: r for c, r in zip(cases, reports, strict=True)}
        require(len(counters["native_reports"]) == len(cases), "Duplicate export")
    stamps, rss = zip(*watcher.samples)
    gaps = [b-a for a,b in zip([start, *stamps], [*stamps, end])]
    require(peak >= max(rss), "Inconsistent Windows high-water mark")
    if timeline:
        save_schedule(timeline, start_tick, end_tick, [dict(name=task)], [target], counters)
    return dict(utc=when, seconds=end-start, peak=peak, sampled_peak=max(rss),
                median=statistics.median(rss),
                samples=len(rss), period=PERIOD, max_gap=max(gaps), jobs=1, file_scheduling="single-process",
                options=options, resource_profile=profile, outcomes=Counter(r["outcome"] for r in reports),
                report=reports[0] if len(cases) == 1 else None, **counters)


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
    blocks = 4 if not timeline and group in ("arena", "ns", "formal", "short-grh") else 1
    for block in range(blocks):
        path = timeline / "run.json" if timeline else output / f"{name}-{block}.json"
        stamp = dict(task=name, group=group, block=block, budget=BUDGET_GIB, revision=spec["revision"],
                     binary=info["sha256"], source=spec["manifest"], proof_threads=None,
                     logical_cpus=os.cpu_count(), bytes=sum(c["size"] for c in cases), **meta)
        if path.exists():
            previous = read(path)
            require(stamp.items() <= previous.items(), f"Conflicting receipt for {name}")
            if previous.get("status") != "timeout":
                require(previous["jobs"] == 1, "Conflicting schedule")
            continue
        require(room() >= (BUDGET_GIB + 8) * GIB, "Insufficient free memory")
        print(now(), "start", name, block, flush=True)
        service = [] if len(cases) == 1 else None
        try:
            row = measure(group, cases, exe, service=service, timeline=timeline)
        finally:
            if service:
                save(path.with_suffix(".service"), service)
        if row.get("status") != "timeout":
            require(row["jobs"] == 1, "Unexpected scheduler width")
            if row["instructions"] is None:
                save(path.with_suffix(".gap"), dict(row, **stamp))
                raise RuntimeError(f"Missing counters for {name}")
        save(path, dict(row, **stamp))


def release(root, timeline=None):
    require(ct.sizeof(ct.c_void_p) == 8, "Use 64-bit Python")
    require(arena.available_cpus() == os.cpu_count(), "Expected all processors")
    require(not any(k.startswith(("KEFIR_", "LLVM_PROFILE_")) for k in os.environ), "Unexpected profile settings")
    spec = read(root / "spec.json")
    exe, info = image(spec, root)
    if not timeline:
        output = root / "results"
        output.mkdir(exist_ok=True)
        path = output / "build.json"
        require(not path.exists() or read(path) == info, "Mixed builds")
        save(path, info)
    return spec, exe, info


def campaign(root, timeline=None):
    build = release(root, timeline)
    output = root / "results"
    for group, tasks in inventory().items():
        if timeline and group != "arena":
            continue
        exports = root / "exports" / group
        for names in project_inputs(group, tasks):
            missing = [n for n in names if group != "arena" and not (exports / (n + ".ndjson")).exists()]
            if missing:
                print("No staged input for", *missing)
                continue
            if len(names) == 1:
                cases, meta = prepare(exports, group, names[0], tasks[names[0]])
            else:
                cases, members = [], {}
                for name in names:
                    (case,), source = prepare(exports, group, name, tasks[name])
                    cases.append(case)
                    members[name] = dict(source, size=case["size"])
                meta = dict(members=members, input=members[names[0]]["input"])
            record(output, group, names[0], cases, meta, *build, timeline)


def project_inputs(group, tasks):
    # Keep the two short GRH variants as separately reported workloads.
    if group == "library":
        projects = {}
        for row in records("projects.csv"):
            projects.setdefault(row["repository"], []).append(row["case"])
        return projects.values()
    if group == "short-grh":
        return [[n] for n in tasks]
    return [list(tasks)]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="release directory with spec.json, binaries and exports")
    parser.add_argument("--timeline", type=Path, help="record only an Arena diagnostic in this new directory")
    args = parser.parse_args()
    campaign(args.root.resolve(), args.timeline)
