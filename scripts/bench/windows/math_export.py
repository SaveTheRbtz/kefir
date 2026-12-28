"""Keep one solution export alive for both checks and release it on exit."""
import json
import mmap
import re
from pathlib import Path
import tempfile
from contextlib import contextmanager

import math_cases as catalog
from math_prepare import check, sha


def check_roots(path, targets):
    # lean4export's getIdx prints a name's prefix before its own name; its
    # dumpConstant prints its own name before the declaration row. Search
    # only forward on each path and reuse the common prefixes between roots.
    if not targets:
        raise ValueError("no roots to check")
    with path.open("rb") as stream, mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as mm:
        def records(needle, pos):
            while (found := mm.find(needle, pos)) >= 0:
                start = mm.rfind(b"\n", 0, found) + 1
                end = mm.find(b"\n", found)
                if end < 0:
                    raise ValueError("incomplete final record")
                pos = end + 1
                yield json.loads(mm[start:end]), pos

        names = {}
        for name in targets:
            if not re.fullmatch(r"[A-Za-z0-9_]+(?:\.[A-Za-z0-9_]+)*", name):
                raise ValueError(f"unexpected name in catalog {name!r}")
            parent = pos = 0
            for atom in name.split("."):
                key = parent, atom
                if key not in names:
                    needle = f'"pre":{parent},"str":"{atom}"'.encode()
                    for row, after in records(needle, pos):
                        if row.get("str") == {"pre": parent, "str": atom}:
                            names[key] = row["in"], after
                            break
                    else:
                        raise ValueError(f"missing exported name {name}")
                parent, pos = names[key]
            for row, _ in records(f'"name":{parent}'.encode(), pos):
                if any(row.get(k, {}).get("name") == parent and "value" in row[k]
                       for k in ("thm", "def", "opaque")):
                    break
            else:
                raise ValueError(f"missing exported declaration {name}")


def export_argv(work, job):
    return [*work.lake, "env", str(work.exporter), job["solution_module"],
            "--", *job["targets"].split()]


@contextmanager
def solution(name, job, work, log):
    path = work.project / job["config"]
    source = json.loads(path.read_bytes())
    targets = source["theorem_names"] + source.get("definition_names", [])
    check(targets and job["targets"].split() == targets and
          job["solution_module"] == source["solution_module"], "solution roots differ from upstream")

    with tempfile.TemporaryDirectory(dir=work.root / "tmp") as stage:
        target = Path(stage) / (name + ".ndjson")
        with target.open("wb") as out:
            work.build_process(export_argv(work, job), log=log, output=out)
        with target.open("rb") as stream:
            meta = json.loads(stream.readline(16384))["meta"]
        check(meta["lean"]["githash"] == catalog.LEAN and meta["format"]["version"] == "3.1.0", meta)
        check_roots(target, targets)
        receipt = json.loads(work.receipt.read_bytes())
        keys = ("math", "mathlib", "lean", "lean4export", "full", "config_sha256", "exporter_sha256")
        provenance = {k: receipt[k] for k in keys}
        catalog.verify_export(provenance)
        yield target, sha(target), provenance
