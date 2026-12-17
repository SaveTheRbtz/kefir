"""Inventory and identity for openai/math solution exports."""
from csv import DictReader
import hashlib
import io
import json
from pathlib import Path
import re

REVISION = "0a7d702ba75db81ba09de7600adeefcd637588c1"
EXPORTER = "076e8e57707e813375e8f9da8bf989799ace9680"
LEAN = "5045d0056413266e57c625dcd7c365b10e377c52"
MATHLIB = "d13f23b723b8a846827a245b89c10fc7d3f11612"
MAJOR = {"ExtendedRiemannHypothesis": "ERH", "ClassicalABC": "abc", "Schanuel": "Schanuel"}
FORK = "1f97d53babb48aca46f3d17bd309da23c978d17e"
JOBS = "940c3d0ba0e1fc03cf9cafbbea82acf00c371f5586022f010e37f2e5df0c8775"
ROOTS = "0d827dc3de25e860dc27f33cdf425f242a1fae570114e956faadee5bb607b917"


def library_jobs(path=Path(__file__).with_name("library-roots.txt")):
    data = path.read_bytes().replace(b"\r\n", b"\n")
    if hashlib.sha256(data).hexdigest() != ROOTS:
        raise ValueError("Unexpected OpenAI library root list")
    # Keep short, stable log and receipt names on Windows. No Comparator
    # config or export exists for these modules.
    return {f"library-{i:03}": dict(config=None, solution_module=module)
            for i, module in enumerate(data.decode().splitlines(), 1)}


def pair_order(config, block, *, major):
    """Keep the first checker independent of module order and batch restarts."""
    order = ("current16", "original16")
    # Most exports run once. Use only the pinned configuration path so
    # neither input size nor verdict can affect the choice.
    fork_first = not major and bool(hashlib.sha256(config.encode()).digest()[0] & 1)
    if block % 4 in (1, 2):
        fork_first = not fork_first
    return order[::-1] if fork_first else order


def verify_export(source, *, revision=REVISION):
    expected = dict(math=revision, mathlib=MATHLIB, lean=LEAN, lean4export=EXPORTER)
    if (not isinstance(source, dict) or not expected.items() <= source.items()
            or not isinstance(source.get("full"), bool)
            or not all(re.fullmatch("[0-9a-f]{64}", source.get(k, ""))
                       for k in ("config_sha256", "exporter_sha256"))):
        raise ValueError("unexpected source export provenance")


def names(path):
    """Retain nested challenges and all roots of each configuration."""
    payload = path.read_bytes().replace(b"\r\n", b"\n")
    if hashlib.sha256(payload).hexdigest() != JOBS:
        raise ValueError("Unexpected OpenAI math catalog")
    jobs = {}
    for job in DictReader(io.StringIO(payload.decode("utf-8"))):
        config = Path(job["config"])
        key = config.parent.name if config.name == "main.json" else config.stem
        if not re.fullmatch("[a-zA-Z0-9_]+", key) or key in jobs or not job["targets"].split():
            raise ValueError(job)
        jobs[key] = job
    return jobs


def build_receipts(directory):
    """Read the compiled roots independently of successful checker runs."""
    receipts = {}
    for folder in ("source-builds", "library-builds"):
        for file in sorted((directory / folder).glob("*.json")):
            row = json.loads(file.read_bytes())
            if (row["config"] is None) != (folder == "library-builds") or file.stem in receipts:
                raise ValueError(f"Misplaced build receipt {file}")
            receipts[file.stem] = row
    return receipts


def compiled_modules(jobs, trials, receipts, *, revision=REVISION):
    """A local export requires a successful Lake build. A download does not."""
    built = set()
    for row in trials:
        if "export" not in row:
            continue
        job = jobs[row["task"]]
        if row["corpus"] != revision or row["config"] != job["config"]:
            raise ValueError(f"Unrelated source export for {row['task']}")
        verify_export(row["export"], revision=revision)
        built.add(job["solution_module"])
    for name, row in receipts.items():
        job = jobs.get(name)
        verify_export(row["build"], revision=revision)
        if (not job or row["module"] != job["solution_module"] or row["config"] != job["config"]
                or not re.fullmatch("[0-9a-f]{64}", row["olean_sha256"])):
            raise ValueError(f"Unrelated build receipt for {name}")
        built.add(row["module"])
    return built
