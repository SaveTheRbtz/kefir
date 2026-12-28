"""Run a full Windows comparison under the benchmark host's exclusive lease."""
import argparse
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
K32 = ct.WinDLL("kernel32", use_last_error=True)
NATIVE = {
    "ns": ("navier-stokes-alpoge-buckmaster", 7856803652,
           "26f0c44e978c3069112027a76ac5bf2a9a157829a504e5b0dc62804152481877"),
    "grh": ("grh", 61570595788,
            "5ea74b912147c5c93cc2b6d70cc727cf908df2f62ac6a20480a3fa02f6be244e"),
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


def verify_training(spec, receipt):
    # Older comparisons trained every build on one shared pair. When
    # comparing generators, pin the intended inputs independently of the
    # build receipt so reusing an old profile cannot pass as a new trial.
    files = {"training.ndjson": "training_sha256", "invalid.ndjson": "invalid_sha256"}
    directory = ROOT
    if "training" in spec:
        pins = spec["training"]
        require(isinstance(pins, dict) and pins.keys() == files.keys(), "Incomplete training inputs")
        directory = HERE / "training" / spec["key"]
        for name, field in files.items():
            require(pins[name] == receipt[field].lower(), f"Unexpected training input: {name}")
    for name, field in files.items():
        path = directory / name
        require(arena.digest(path) == receipt[field].lower(), str(path))


def image(spec, original):
    key = spec["key"]
    directory = ROOT / ("kefir-workers-" + key)
    manifest = directory / "release-manifest.json"
    require(arena.digest(manifest) == spec["manifest"], "Manifest changed")
    for path, digest in read(manifest)["files"].items():
        require(arena.digest(directory / path) == digest, path)
    name = f"hostworkers-{key}-rust1.95.0-msvc-znver3-o3-fat-pgo"
    exe = ROOT / "bin" / (name + ".exe")
    info = read(exe.with_suffix(".json"))
    expected = dict(source_manifest_id=key, mode="pgo", lto="fat", cpu="znver3",
                    target="x86_64-pc-windows-msvc", codegen_units=1, opt_level=3,
                    features=[] if original else ["short-graph-hash", "large-graph-cache"],
                    overflow_checks=True, allocator="Windows system")
    require(all(info[k] == v for k, v in expected.items()), info)
    verify_training(spec, info)
    for file, field in ((exe, "sha256"),
                        (directory.with_name(directory.name + ".tar.gz"), "source_archive_sha256")):
        require(arena.digest(file) == info[field].lower(), str(file))
    require(len(info["profile_sha256"]) == 64, "Missing training profile")
    profile = (directory / "src/resource/profile.rs").read_text()
    require(f'MANAGED_LIVE_BYTES: u64 = {spec["budget"] * GIB};' in profile, "Budget")
    info.pop("symbol_dir")
    return exe, info


def inputs(task):
    if task == "arena":
        files = HERE / "cases.json"
        cases = read(files)
        require(len(cases) == len({c["name"] for c in cases}) == 278, "Wrong Arena suite")
        require(Counter(c["outcome"] for c in cases) == {"accept": 162, "reject": 116}, "Verdicts")
        for c in cases:
            c["path"] = HERE / "exports" / (c["name"] + ".ndjson")
        digest = arena.digest(files)
    else:
        name, size, digest = NATIVE[task]
        cases = [dict(name=name, size=size, sha256=digest, path=ROOT / "inputs" / (name + ".ndjson"))]
    for case in cases:
        path = case["path"]
        require(path.stat().st_size == case["size"] and arena.digest(path) == case["sha256"], str(path))
    return cases, digest


def save_schedule(directory, start, end, cases, targets, counters):
    require(counters["instructions"] is not None, "Incomplete schedule counters")
    require((directory / "switches.txt").is_file(), "Missing ETW timeline")
    bounds = [dict(name=case["name"], pid=pid, start=lo, end=hi)
              for case, (pid, lo, hi) in zip(cases, targets, strict=True)]
    fields = ("trace_lost", "buffers_lost", "gaps", "matched", "switches")
    save(directory / "cases.json", dict(start=start, end=end, cases=bounds, cpu_count=os.cpu_count(),
                                        **{key: counters[key] for key in fields}))


def measure(task, cases, exe, original, *, service=None, published=False, timeline=None):
    require(task != "grh" or not original, "GRH runs on the branch only")
    options = ["--axiom-policy=allow-all-declared-axioms"]
    if published:
        require(task == "arena" and not original, "Arena 514 requires the current checker")
        options.append("--reject-malformed-literals")
    if task != "arena" and not original:
        options.append("--single-pass")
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
        counters = count(meter, targets, cases if task == "arena" else None)
    if len(watcher.usage) == len(cases):
        usage = {case["name"]: watcher.usage[case["name"]] for case in cases}
        counters.update(cpu_s=fsum(v["cpu_s"] for v in usage.values()),
                        read_bytes=sum(v["read_bytes"] for v in usage.values()))
        if task == "arena":
            counters["case_usage"] = usage
    profiles = {r["resource_profile"] for r in reports}
    require(len(profiles) == 1, "Multiple resource profiles")
    profile = profiles.pop()
    if task == "grh":
        require(profile == "sha256:2938878e90300054cc046bf50b857dfa6e6d6cb48dd6905c2f901b4f5e4a7a83", profile)
    elif published:
        require(profile == arena.STANDARD_PROFILES[21], profile)
        counters["native_reports"] = {c["name"]: r for c, r in zip(cases, reports, strict=True)}
        counters["case_exits"] = watcher.exits
    else:
        require(profile == arena.STANDARD_PROFILES[17 if original else 18], profile)
    different = []
    for case, report in zip(cases, reports):
        if published:
            arena.compare_report(case["name"], report, case["reference"],
                                 published=True, allow_accounting_changes=True)
        elif task == "arena":
            for key in ("specification", "build", "resource_profile"):
                report.pop(key)
            for key in ("work_charged", "peak_live_capacity_bytes"):
                report["accounting"].pop(key)
            if report != case["report"]:
                different.append(case["name"])
    stamps, rss = zip(*watcher.samples)
    gaps = [b-a for a,b in zip([start, *stamps], [*stamps, end])]
    # A maximum across distinct per-process peaks is not the batch peak.
    peak = max(rss) if task == "arena" else peaks[0]
    require(peak >= max(rss), "Inconsistent Windows high-water mark")
    if timeline:
        save_schedule(timeline, start_tick, end_tick, cases, targets, counters)
    return dict(utc=when, seconds=end-start, peak=peak, sampled_peak=max(rss),
                median=statistics.median(rss),
                samples=len(rss), period=PERIOD, max_gap=max(gaps), jobs=workers, file_scheduling="shared",
                options=options, resource_profile=profile, outcomes=Counter(r["outcome"] for r in reports),
                report=reports[0] if task != "arena" else None, mismatches=different, **counters)


def published_arena(spec, publication, timeline=None):
    """Collect the current branch without attempting 3.2 on the historical fork."""
    require(spec["budget"] == 16, "Expected a 16 GiB checker")
    cases, refs = arena.workload(publication, arena_514=True)
    corpus = publication["meta"]["git_revision"]
    revision, oracle = arena.PUBLICATIONS_514[corpus]
    exports = HERE / "exports"
    arena.verify_inputs(cases, exports)
    for case in cases:
        case["path"] = exports / (case["name"] + ".ndjson")
        case["reference"] = refs[case["name"]]
    exe, info = image(spec, False)
    names = refs.keys()
    for block in range(1 if timeline else 4):
        path = timeline / "run.json" if timeline else HERE / f"arena514-{spec['key']}-shared-{block}.json"
        meta = dict(task="arena514", block=block, budget=16, revision=spec["revision"],
                    binary=info["sha256"], source=spec["manifest"], corpus=corpus,
                    reference=revision, oracle_sha256=oracle, proof_threads=None)
        fresh = timeline is not None or not path.exists()
        if fresh:
            require(room() >= 40 * GIB, "Insufficient memory for Arena")
            print(now(), "start Arena", block, flush=True)
            row = measure("arena", cases, exe, False, published=True, timeline=timeline)
        else:
            row = read(path)
            require(meta.items() <= row.items(), "Conflicting Arena 514 receipt")
            for name in names:
                require(row["case_exits"][name] == refs[name]["exit_code"], name)
                arena.compare_report(name, row["native_reports"][name], refs[name],
                                     published=True, allow_accounting_changes=True)
        require(row["file_scheduling"] == "shared" and row["jobs"] == min(arena.available_cpus(), len(cases)),
                "Conflicting Arena schedule")
        require(row["matched"] == len(cases) and row["case_usage"].keys() == names
                and row["case_instructions"].keys() == names and row["resource_profile"] == arena.STANDARD_PROFILES[21]
                and row["trace_lost"] == row["buffers_lost"] == row["gaps"] == 0
                and sum(row["case_instructions"].values()) == row["instructions"],
                "Incomplete Arena counters")
        if fresh:
            save(path, dict(row, **meta, diagnostic=timeline is not None))


def main(publication=None, timeline=None):
    require(ct.sizeof(ct.c_void_p) == 8, "Use 64-bit Python")
    for k in os.environ:
        require(not k.startswith(("KEFIR_", "LLVM_PROFILE_")), "Unexpected checker environment " + k)
    specs = read(HERE / "revs.json")
    if publication is not None:
        return published_arena(specs["current16"], read(publication), timeline)
    for task in ("ns", "arena", "grh"):
        budget = 96 if task == "grh" else 16
        names = ("current96",) if task == "grh" else ("current16", "original16")
        images = {name: image(specs[name], name.startswith("original")) for name in names}
        print(now(), "checking inputs", task, flush=True)
        cases, digest = inputs(task)
        stopped = set()
        for i, reverse in enumerate([False, True, True, False]):
            for name in names[::-1] if reverse else names:
                if name in stopped:
                    continue
                spec = specs[name]
                path = HERE / f"{task}-{spec['key']}-shared-{i}.json"
                if path.exists():
                    prev = read(path)
                    require(prev["input"] == digest and prev["source"] == spec["manifest"]
                            and prev["binary"] == images[name][1]["sha256"], "Conflicting result")
                    if prev.get("status") == "timeout":
                        stopped.add(name)
                    continue
                exe, info = images[name]
                while room() < (104 if task == "grh" else 40) * GIB:
                    print(now(), "waiting for memory", task, room(), flush=True)
                    time.sleep(15)
                print(now(), "start", task, name, i, flush=True)
                service = [] if task == "grh" else None
                result = measure(task, cases, exe, name.startswith("original"), service=service)
                result.update(source=spec["manifest"], binary=info["sha256"], input=digest,
                              budget=budget, task=task, block=i, revision=spec["revision"])
                timed_out = result.get("status") == "timeout"
                if timed_out:
                    stopped.add(name)
                    result["cancelled"] = 3 - i
                save(path, result)
                if service:
                    # Keep partial observations out of the scored receipt and
                    # snapshot.py's input glob. The sampler has already joined.
                    folder = HERE / "service"
                    folder.mkdir(exist_ok=True)
                    save(folder / path.name, service)
                if timed_out:
                    print(now(), path.name, "timeout", result["limit_s"], flush=True)
                    continue
                print(now(), path.name, result["seconds"], result["instructions"], result["outcomes"],
                      result["mismatches"][:3], flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--arena-514", type=Path, metavar="REFERENCE",
                        help="measure the 514 exports with current16 only")
    parser.add_argument("--timeline", type=Path, metavar="DIRECTORY",
                        help="record one separate Arena scheduling diagnostic with timeline.exe")
    args = parser.parse_args()
    if args.timeline and not args.arena_514:
        parser.error("--timeline requires --arena-514")
    main(args.arena_514, args.timeline)
