"""Collect a self-contained OpenAI solution series from a Windows run directory."""

from argparse import ArgumentParser
import json
from pathlib import Path

from math_cases import FORK, REVISION, build_receipts


def load(path):
    return json.loads(path.read_bytes())


def snapshot(directory):
    images = load(directory / "images.json")
    current, = {v["revision"] for v in images.values()} - {FORK}
    result = dict(corpus=REVISION, original=FORK, current=current, images=images,
                  inputs={}, bytes={}, trials=[])
    for file in sorted((directory / "runs").glob("*.json")):
        row = load(file)
        name = row["task"]
        if (row["input"] != result["inputs"].setdefault(name, row["input"]) or
                row["size"] != result["bytes"].setdefault(name, row["size"])):
            raise ValueError(f"Mixed input for {name}")
        fields = ("outcome", "code", "checked_declarations", "accounting", "location")
        row["report"] = {k: row["report"][k] for k in fields if k in row["report"]}
        result["trials"].append(row)
    if not result["trials"]:
        raise ValueError("No completed checks")
    if receipts := build_receipts(directory):
        result["source_builds"] = receipts
    return result


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="contains images.json and runs/*.json")
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    data = snapshot(args.directory)
    args.output.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
