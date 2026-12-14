"""Inventory and identity for openai/math solution exports."""
from csv import DictReader
import hashlib
import io
from pathlib import Path
import re

REVISION = "0a7d702ba75db81ba09de7600adeefcd637588c1"
EXPORTER = "076e8e57707e813375e8f9da8bf989799ace9680"
LEAN = "5045d0056413266e57c625dcd7c365b10e377c52"
MATHLIB = "d13f23b723b8a846827a245b89c10fc7d3f11612"
MAJOR = {"ExtendedRiemannHypothesis": "ERH", "ClassicalABC": "abc", "Schanuel": "Schanuel"}
FORK = "1f97d53babb48aca46f3d17bd309da23c978d17e"
JOBS = "940c3d0ba0e1fc03cf9cafbbea82acf00c371f5586022f010e37f2e5df0c8775"


def pair_order(config, block, *, major):
    """Keep the first checker independent of module order and batch restarts."""
    order = ("current16", "original16")
    # Most exports run once. Use only the pinned configuration path so
    # neither input size nor verdict can affect the choice.
    fork_first = not major and bool(hashlib.sha256(config.encode()).digest()[0] & 1)
    if block % 4 in (1, 2):
        fork_first = not fork_first
    return order[::-1] if fork_first else order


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
