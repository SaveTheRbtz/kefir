"""Build OpenAI proof sources and optionally check exports as they become available."""
from argparse import ArgumentParser
from functools import partial
from pathlib import Path
import subprocess

import math_builds
import math_export
import math_modules
import math_prepare
from collect import BUDGET_GIB, HERE, inventory, now, read, record, release, require
from math_cases import LEAN, REVISION, library_jobs, names, verify_export


def generated(jobs, *, checks=None, full=False, batch_size=None, source_workspace=None):
    """Compile each module once. Consume temporary exports before retiring their inputs."""
    checks = checks or {}
    work = source_workspace or math_prepare.Workspace(full=full)
    directory, revision = HERE, REVISION
    if source_workspace is not None:
        require(not checks, "A source update can only compile")
        revision = work.revision
        directory = HERE / revision
    work.verify_checkout()
    require(work.receipt.exists(), "Run math_prepare.py prepare for this mode first")
    roots = {job["solution_module"] for job in jobs.values()}
    graph, extra = math_modules.parse_graph(work, roots, lambda n: print(now(), "read", n, "modules", flush=True))
    plan = math_modules.schedule(jobs, graph, extra, mathlib_only=not work.full)
    del graph, extra
    logs = directory / "source-logs"
    logs.mkdir(parents=True, exist_ok=True)
    failed = []
    for group in plan:
        name = group["jobs"][0]
        print(now(), "building", group["module"], flush=True)
        try:
            with (logs / (name + ".log")).open("ab") as log:
                math_builds.compile_root(directory, work, name, jobs[name], log, batch_size, revision=revision)
                for name in group["jobs"]:
                    if name in checks:
                        with math_export.solution(name, jobs[name], work, log) as (path, sha, source):
                            checks[name](path, sha, source)
        except math_prepare.HeadroomError:
            # The watchdog confirmed that the compiler stopped. An arbitrary
            # interruption cannot safely release its input modules.
            math_modules.retire(work, group, apply=True)
            raise
        except subprocess.CalledProcessError as error:
            print(now(), "preparation failed", name, error, flush=True)
            failed.append(name)
        math_modules.retire(work, group, apply=True)
    require(not failed, f"Unfinished solution builds: {failed!r}")


def pending_checks(root, jobs):
    """Return one checker callback per missing export, keyed by configuration."""
    spec, exe, info = release(root)
    pins = inventory()["math"]
    output = root / "results"

    def check(name, path, digest, source=None):
        require(not pins[name] or pins[name] == digest, name)
        case = dict(name=name, path=path, size=path.stat().st_size, sha256=digest)
        meta = dict(input=digest)
        if source is not None or not pins[name]:
            verify_export(source)
            meta["export"] = source
        record(output, "math", name, [case], meta, spec, exe, info)

    pending = {}
    for name in jobs:
        path = output / f"{name}-0.json"
        if not path.exists():
            pending[name] = partial(check, name)
            continue
        row = read(path)
        require(row["task"] == name and row["group"] == "math" and row["block"] == 0
                and row["revision"] == spec["revision"] and row["binary"] == info["sha256"]
                and row["source"] == spec["manifest"] and row["budget"] == BUDGET_GIB and row.get("report"), path)
        if pins[name]:
            require(row["input"] == pins[name], path)
        else:
            verify_export(row.get("export"))
    return pending


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("release", type=Path, nargs="?", help="staged Windows release, omit for build only")
    parser.add_argument("--full", action="store_true", help="include imports outside Mathlib")
    parser.add_argument("--batch-size", type=int, help="limit new local modules per Lake build")
    args = parser.parse_args()
    if args.batch_size is not None and args.batch_size < 1:
        parser.error("--batch-size requires a positive integer")
    jobs = names(HERE / "jobs.csv")
    sources = jobs | library_jobs()
    checks = pending_checks(args.release.resolve(), jobs) if args.release else {}
    for name, spec in read(HERE / "published.json").items():
        if name in checks:
            from math_download import fetch
            inputs = args.release / "inputs"
            inputs.mkdir(exist_ok=True)
            with fetch(name, spec, inputs, LEAN) as (path, digest):
                math_export.check_roots(path, jobs[name]["targets"].split())
                checks.pop(name)(path, digest)
    # Every solution needs a source build even if a prebuilt export was
    # measured. Library roots without a Comparator configuration only compile.
    pending = math_builds.pending(HERE, sources)
    pending.update((n, jobs[n]) for n in checks)
    if pending:
        generated(pending, checks=checks, full=args.full, batch_size=args.batch_size)
    if args.full:
        require(not math_builds.pending(HERE, sources), "Missing source builds")


if __name__ == "__main__":
    main()
