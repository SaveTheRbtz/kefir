"""Measure pinned OpenAI solutions under the Windows lease."""
from argparse import ArgumentParser
import ctypes as ct
import os
import subprocess
import time

import math_builds
from math_download import fetch
from math_export import check_roots
from collect import GIB, HERE, arena, image, measure, now, read, require, room, save
from math_cases import FORK, LEAN, MAJOR, REVISION, library_jobs, names, pair_order, verify_export


def images():
    require(ct.sizeof(ct.c_void_p) == 8, "Use 64-bit Python")
    require(not any(k.startswith(("KEFIR_", "LLVM_PROFILE_")) for k in os.environ),
            "Unexpected instrumentation or checker options")
    builds = {}
    specs = read(HERE / "revs.json")
    for key, original in (("current16", False), ("original16", True)):
        spec = specs[key]
        require(spec["budget"] == 16 and original == (spec["revision"] == FORK), key)
        exe, receipt = image(spec, original)
        require(receipt["source_archive_sha256"].lower() == spec["archive"], key)
        builds[key] = spec, exe, receipt
    return builds


def key_and_path(name, job, spec, info, block, digest):
    identity = dict(task=name, input=digest, budget=16, block=block, revision=spec["revision"],
                    binary=info["sha256"], source=spec["manifest"], corpus=REVISION, config=job["config"])
    return identity, HERE / "runs" / f"{name}-{spec['key']}-{block}.json"


def check(name, job, target, digest, provenance, builds, blocks):
    require(arena.digest(target) == digest, name)
    size = target.stat().st_size
    cases = [dict(name=name, path=target, size=size, sha256=digest)]
    for block in range(blocks):
        for key in pair_order(job["config"], block, major=name in MAJOR):
            spec, exe, info = builds[key]
            identity, out = key_and_path(name, job, spec, info, block, digest)
            identity["size"] = size
            if provenance:
                identity["export"] = provenance
            if out.exists():
                previous = read(out)
                require(identity.items() <= previous.items(), "Conflicting result " + str(out))
                continue
            while room() < 40 * GIB:
                print(now(), "waiting for memory", name, flush=True)
                time.sleep(15)
            print(now(), "start", name, key, block, flush=True)
            record = measure(name, cases, exe, key == "original16")
            save(out, dict(record, **identity))
            print(now(), out.name, record["seconds"], record["instructions"],
                  record["outcomes"], flush=True)
    require(arena.digest(target) == digest, name)


def complete(name, job, published, builds, blocks):
    # A completed pair needs no further copy of the source export.
    # Match both receipts even after that temporary file has gone away.
    digest = published.get(name, {}).get("sha256")
    source = None
    for block in range(blocks):
        for spec, _, info in builds.values():
            identity, path = key_and_path(name, job, spec, info, block, digest)
            if not path.exists():
                return False
            row = read(path)
            digest = digest or row["input"]
            if name not in published:
                verify_export(row.get("export"))
                source = source or row["export"]
                identity["export"] = source
            identity["input"] = digest
            require(identity.items() <= row.items() and row.get("report"), path)
    return True


def generated(jobs, builds, *, full=False, first=False, mathlib_only=False, batch_size=None,
              batch_width=None, compile_only=(), source_workspace=None):
    """Build one module at a time, with exports scoped to a single configuration."""
    from math_prepare import HeadroomError, Workspace
    from math_export import solution
    from math_modules import parse_graph, retire, schedule

    work = source_workspace or Workspace(full=full, batch_width=batch_width)
    directory = HERE
    revision = REVISION
    if source_workspace is not None:
        require(not builds and set(compile_only) == jobs.keys(), "A source update can only compile")
        full = work.full
        revision = work.revision
        directory = HERE / work.revision
    work.verify_checkout()
    require(work.receipt.exists(), "Run math_prepare.py prepare for this mode first")
    roots = {job["solution_module"] for job in jobs.values()}
    print(now(), "reading Lean dependencies", len(roots), flush=True)
    graph, extra = parse_graph(work, roots, lambda n: print(now(), "read", n, "modules", flush=True))
    plan = schedule(jobs, graph, extra, mathlib_only=mathlib_only)
    del graph, extra
    print(now(), len(plan), "builds, expected live modules", max((t["peak_modules"] for t in plan), default=0),
          "external builds", sum(bool(t["requires"]) for t in plan), flush=True)
    logs = directory / "source-logs"
    logs.mkdir(parents=True, exist_ok=True)
    failed = []
    for group in plan:
        pending = [n for n in group["jobs"]
                   if n not in compile_only and not complete(n, jobs[n], {}, builds, 1)]
        unmeasured = [n for n in group["jobs"] if n in compile_only]
        if pending or unmeasured:
            if group["requires"] and not full:
                raise RuntimeError("Use math_prepare.py prepare --full for remaining external packages")
            name = (pending or unmeasured)[0]
            print(now(), "building", group["module"], len(group["start"]), flush=True)
            try:
                with (logs / (name + ".log")).open("ab") as log:
                    math_builds.compile_root(directory, work, name, jobs[name], log, batch_size,
                                             revision=revision)
                    for name in pending:
                        with solution(name, jobs[name], work, log) as (path, sha, source):
                            check(name, jobs[name], path, sha, source, builds, 1)
            except (HeadroomError, subprocess.CalledProcessError) as error:
                if first or isinstance(error, HeadroomError):
                    # A stopped group can leave too little disk for even the
                    # initial checkout check on retry. Retire only its finished
                    # lifetimes. An arbitrary interruption is unsafe here.
                    retire(work, group, apply=True)
                    raise
                print(now(), "preparation failed", name, error, flush=True)
                failed.append(name)
        # All processes for this group have exited. A failed attempt
        # remains pending on restart and can rebuild its private modules.
        removed = retire(work, group, apply=True)
        if pending or unmeasured:
            print(now(), "released", sum(removed.values()), "bytes", flush=True)
            if first:
                break
    require(not failed, f"Unfinished solution builds: {failed!r}")


def main():
    parser = ArgumentParser(description=__doc__)
    queue_mode = parser.add_mutually_exclusive_group()
    queue_mode.add_argument("--all", action="store_true", help="compile the library and benchmark every solution")
    queue_mode.add_argument("--build-only", action="store_true", help="compile all missing proofs without timing")
    queue_mode.add_argument("--first", action="store_true", help="only the next pending source build")
    queue_mode.add_argument("--mathlib", action="store_true", help="only source jobs using the minimal packages")
    parser.add_argument("--full", action="store_true", help="use all upstream dependencies")
    parser.add_argument("--batch-size", type=int, help="limit new local modules per Lake build")
    parser.add_argument("--batch-width", type=int, help="limit independent chains in each batch")
    parser.add_argument("cases", nargs="*", help="specific configuration names")
    args = parser.parse_args()
    if args.batch_size is not None and args.batch_size < 1:
        parser.error("--batch-size requires a positive integer")
    if args.batch_width is not None and not 0 < args.batch_width <= (args.batch_size or 0):
        parser.error("--batch-width must be positive and at most --batch-size")
    jobs = names(HERE / "jobs.csv")
    published = read(HERE / "published.json")
    queued = args.all or args.first or args.mathlib or args.build_only
    require(not (args.cases and queued), "choose a queue or explicit cases")
    require(not (args.mathlib and args.full), "use the minimal workspace with --mathlib")
    if args.all or args.build_only:
        library = library_jobs()
        sources = jobs | library
    if args.build_only:
        missing = math_builds.pending(HERE, sources)
        if missing:
            generated(missing, None, full=args.full, mathlib_only=not args.full,
                      batch_size=args.batch_size or 4, batch_width=args.batch_width, compile_only=missing)
        require(not math_builds.pending(HERE, sources), "Some modules still need a full source build")
        return
    queue = args.cases or [*MAJOR, *(k for k in published if k not in MAJOR)]
    if queued:
        queue = (queue if args.all else []) + [k for k in jobs if k not in published]
    require(len(queue) == len(set(queue)) and set(queue) | published.keys() <= jobs.keys(), "Invalid queue")
    builds = images()
    (HERE / "runs").mkdir(exist_ok=True)
    (HERE / "inputs").mkdir(exist_ok=True)
    manifest = {r["sha256"]: dict(r, revision=s["revision"], source=s["manifest"], budget=16)
                for s, _, r in builds.values()}
    receipts = HERE / "images.json"
    require(not receipts.exists() or read(receipts) == manifest, "Start a new directory for new builds")
    save(receipts, manifest)
    for name in queue:
        if name not in published:
            continue
        blocks = 4 if name in MAJOR else 1
        if complete(name, jobs[name], published, builds, blocks):
            continue
        with fetch(name, published[name], HERE / "inputs", LEAN) as (path, digest):
            check_roots(path, jobs[name]["targets"].split())
            check(name, jobs[name], path, digest, None, builds, blocks)
    local = {n: jobs[n] for n in queue if n not in published}
    # Published downloads supply the measured inputs. Compile their source
    # modules as well, without replacing either arm of a published pair.
    compile_only = set()
    if args.all:
        compile_only = (published.keys() | library.keys()) & math_builds.pending(HERE, sources).keys()
        local.update((name, sources[name]) for name in compile_only)
    if local:
        generated(local, builds, full=args.full, first=args.first, mathlib_only=args.mathlib,
                  batch_size=args.batch_size, batch_width=args.batch_width, compile_only=compile_only)
    if args.all:
        require(not math_builds.pending(HERE, sources), "Missing proof builds")


if __name__ == "__main__":
    main()
