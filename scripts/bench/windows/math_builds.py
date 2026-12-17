"""Audit solution builds separately from published exports and checker verdicts."""

from argparse import ArgumentParser
import hashlib
import json
from pathlib import Path

from math_cases import REVISION, build_receipts, compiled_modules, library_jobs, names, verify_export
from math_modules import local_path


def coverage(directory, jobs):
    trials = (json.loads(file.read_bytes()) for file in (directory / "runs").glob("*.json"))
    return compiled_modules(jobs, trials, build_receipts(directory))


def receipt_dir(directory, job):
    return directory / ("source-builds" if job["config"] else "library-builds")


def pending(directory, jobs):
    built = coverage(directory, jobs)
    missing = {k: v for k, v in jobs.items() if v["solution_module"] not in built}
    configs = [j for j in jobs.values() if j["config"]]
    roots = {j["solution_module"] for j in configs}
    others = {j["solution_module"] for j in jobs.values()} - roots
    completed = sum(j["solution_module"] in built for j in configs)
    print(f"Source builds: {len(roots & built)}/{len(roots)} solutions, "
          f"{completed}/{len(configs)} configurations, "
          f"{len(others & built)}/{len(others)} additional library roots", flush=True)
    return missing


def compile_root(directory, work, name, job, log, batch_size, *, revision=REVISION):
    """Record the compiled root before the module lifetime ends."""
    if job["config"] is None:
        work.build_module(job["solution_module"], log, batch_size=batch_size)
    else:
        work.build([job["config"].removeprefix("ComparatorChallenges/")], log, batch_size=batch_size)
    source = json.loads(work.receipt.read_bytes())
    verify_export(source, revision=revision)
    build = {k: source[k] for k in ("math", "mathlib", "lean", "lean4export",
                                    "full", "config_sha256", "exporter_sha256")}
    module = job["solution_module"]
    olean = work.project / ".lake/build/lib/lean" / local_path(module).with_suffix(".olean")
    with olean.open("rb") as f:
        if not olean.stat().st_size:
            raise ValueError(f"Empty solution module {module}")
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    out = receipt_dir(directory, job)
    out.mkdir(exist_ok=True)
    dest = out / (name + ".json")
    receipt = dict(config=job["config"], module=module, olean_sha256=digest, build=build)
    tmp = dest.with_suffix(".tmp")
    tmp.write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf8")
    tmp.replace(dest)


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Windows benchmark directory")
    args = parser.parse_args()
    jobs = names(Path(__file__).with_name("jobs.csv")) | library_jobs()
    if pending(args.directory, jobs):
        raise SystemExit(1)
