"""Inventory and identity for openai/math solution exports."""
from csv import DictReader
import hashlib
import io
from pathlib import Path
import re

REVISION = "0a7d702ba75db81ba09de7600adeefcd637588c1"
EXPORTER = "076e8e57707e813375e8f9da8bf989799ace9680"
LEAN = "5045d0056413266e57c625dcd7c365b10e377c52"
MAJOR = {"ExtendedRiemannHypothesis": "ERH", "ClassicalABC": "abc", "Schanuel": "Schanuel"}
FORK = "1f97d53babb48aca46f3d17bd309da23c978d17e"
JOBS = "940c3d0ba0e1fc03cf9cafbbea82acf00c371f5586022f010e37f2e5df0c8775"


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
