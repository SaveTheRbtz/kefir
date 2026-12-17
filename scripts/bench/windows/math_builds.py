"""Audit solution builds separately from published exports and checker verdicts."""

from argparse import ArgumentParser
import hashlib
import json
from pathlib import Path
import re

from math_cases import REVISION, names, verify_export
from math_modules import local_path


def coverage(directory, jobs):
    """A local export requires a successful Lake build. A download does not."""
    built = set()
    for file in (directory / "runs").glob("*.json"):
        row = json.loads(file.read_bytes())
        if "export" not in row:
            continue
        job = jobs[row["task"]]
        if row["corpus"] != REVISION or row["config"] != job["config"]:
            raise ValueError(f"Unrelated source export in {file}")
        verify_export(row["export"])
        built.add(job["solution_module"])
    for file in (directory / "source-builds").glob("*.json"):
        row = json.loads(file.read_bytes())
        job = jobs[file.stem]
        verify_export(row["build"])
        if (row["module"] != job["solution_module"] or row["config"] != job["config"]
                or not re.fullmatch("[0-9a-f]{64}", row["olean_sha256"])):
            raise ValueError(f"Unrelated build receipt in {file}")
        built.add(row["module"])
    return built


def pending(directory, jobs):
    built = coverage(directory, jobs)
    missing = {k: v for k, v in jobs.items() if v["solution_module"] not in built}
    left = len({j["solution_module"] for j in missing.values()})
    print(f"Source builds: {len(built)}/{len(built)+left} modules, "
          f"{len(jobs)-len(missing)}/{len(jobs)} configurations", flush=True)
    return missing


def compile_root(directory, work, name, job, log, batch_size):
    """Record the compiled root before the module lifetime ends."""
    work.build([job["config"].removeprefix("ComparatorChallenges/")], log, batch_size=batch_size)
    source = json.loads(work.receipt.read_bytes())
    verify_export(source)
    build = {k: source[k] for k in ("math", "mathlib", "lean", "lean4export",
                                    "full", "config_sha256", "exporter_sha256")}
    module = job["solution_module"]
    olean = work.project / ".lake/build/lib/lean" / local_path(module).with_suffix(".olean")
    with olean.open("rb") as f:
        if not olean.stat().st_size:
            raise ValueError(f"Empty solution module {module}")
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    out = directory / "source-builds"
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
    jobs = names(Path(__file__).with_name("jobs.csv"))
    if pending(args.directory, jobs):
        raise SystemExit(1)
