"""Inventory and identity for openai/math solution exports."""
from csv import DictReader
import hashlib
import io
import json
from pathlib import Path
import re

REVISION = "a2bbc6fd79ca59f967fa6599169d1e688ca75185"
EXPORTER = "076e8e57707e813375e8f9da8bf989799ace9680"
LEAN = "5045d0056413266e57c625dcd7c365b10e377c52"
MATHLIB = "d13f23b723b8a846827a245b89c10fc7d3f11612"
JOBS = "3bb6de8809e707c712ed6f10fa320ae4c22ef75f1de958a91fc5874049fbc621"
ROOTS = "8651d0d2a84b35a0b83115828a4c29967fa2de6ec53ecec89e04aa988846fc78"


def library_jobs(path=Path(__file__).with_name("library-roots.txt")):
    data = path.read_bytes().replace(b"\r\n", b"\n")
    if hashlib.sha256(data).hexdigest() != ROOTS:
        raise ValueError("Unexpected OpenAI library root list")
    # Keep short, stable log and receipt names on Windows. No Comparator
    # config or export exists for these modules.
    return {f"library-{i:03}": dict(config=None, solution_module=module)
            for i, module in enumerate(data.decode().splitlines(), 1)}


def verify_export(source):
    expected = dict(math=REVISION, mathlib=MATHLIB, lean=LEAN, lean4export=EXPORTER)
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


def compiled_modules(jobs, receipts):
    """Require a pinned build receipt for each locally compiled module."""
    built = set()
    for name, row in receipts.items():
        job = jobs.get(name)
        verify_export(row["build"])
        if (not job or row["module"] != job["solution_module"] or row["config"] != job["config"]
                or not re.fullmatch("[0-9a-f]{64}", row["olean_sha256"])):
            raise ValueError(f"Unrelated build receipt for {name}")
        built.add(row["module"])
    return built
