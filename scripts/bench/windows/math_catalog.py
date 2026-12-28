#!/usr/bin/env python3
"""List one export per pinned openai/math Comparator challenge, in path order."""

import argparse
import csv
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys

from math_cases import REVISION

# SHA-256 over paths and file digests, including the Lean toolchain and Lake lockfile.
# A metadata-only copy can reproduce the catalog without the rest of the checkout.
METADATA = "6396e0e5b384a34d416171c1b033281df49561f3a0de1ee342917cc1a2594a4d"


def catalog(root):
    """Read a repository root or its lean/ directory. Preserve order within a config."""
    root = root.resolve()
    project = root / "lean" if (root / "lean").is_dir() else root
    if (project.parent / ".git").exists():
        head = subprocess.check_output(
            ["git", "-C", str(project.parent), "rev-parse", "HEAD"], text=True
        ).strip()
        if head != REVISION:
            raise ValueError(f"Expected openai/math {REVISION}, found {head}")

    # Validate actual bytes too. Git on Windows can check out text using CRLF.
    digest = hashlib.sha256()

    def read(path):
        data = (project / path).read_bytes().replace(b"\r\n", b"\n")
        digest.update(path.encode() + b"\0" + hashlib.sha256(data).digest())
        return data

    toolchain = read("lean-toolchain").decode().strip()
    manifest = json.loads(read("lake-manifest.json"))
    configs = sorted(p.relative_to(project).as_posix()
                     for p in (project / "ComparatorChallenges").rglob("*.json"))
    jobs = []
    for config in configs:
        record = json.loads(read(config))
        jobs.append({"config": config, "solution_module": record["solution_module"],
                     "theorem_names": record["theorem_names"],
                     "definition_names": record.get("definition_names", [])})
    if digest.hexdigest() != METADATA:
        raise ValueError("Missing, added or changed openai/math benchmark metadata")
    mathlib, = (p for p in manifest["packages"] if p["name"] == "mathlib")
    return {"repository": "https://github.com/openai/math", "revision": REVISION,
            "metadata_sha256": METADATA, "toolchain": toolchain,
            "mathlib": mathlib["rev"], "jobs": jobs}


def jobs_csv(data):
    stream = io.StringIO(newline="")
    writer = csv.writer(stream, lineterminator="\n")
    writer.writerow(["config", "solution_module", "targets"])
    for job in data["jobs"]:
        # Different challenges can exercise the same declaration. Keep both jobs.
        targets = job["theorem_names"] + job["definition_names"]
        writer.writerow([job["config"], job["solution_module"], " ".join(targets)])
    return stream.getvalue().encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path, help="openai/math root or lean/ directory")
    parser.add_argument("--json", action="store_true", help="include roles and pinned provenance")
    parser.add_argument("-o", "--output", type=Path, help="write UTF-8 directly, including on Windows")
    args = parser.parse_args()
    data = catalog(args.checkout)
    payload = (json.dumps(data, indent=2) + "\n").encode() if args.json else jobs_csv(data)
    if args.output:
        args.output.write_bytes(payload)
    else:
        sys.stdout.buffer.write(payload)


if __name__ == "__main__":
    main()
