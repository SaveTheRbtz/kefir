#!/usr/bin/env python3
"""Verify a Windows comparison directory and emit only complete old/new pairs."""
import argparse
import csv
from datetime import datetime
import hashlib
import io
import json
import re
import subprocess
import sys
from pathlib import Path

import zen3
from zen3 import check
from zen3_pairs import BENCH, coverage, inventory, pairs
from windows import math_cases


FORMAL = "anthropics/formal-math"
FORMAL_REVISION = "6bb031d7ecd6f25331359cd20e5d4333f389da9b"
FORMAL_INPUTS = ("project", "tree", "manifest_sha256", "lean", "mathlib", "targets")
FIELDS = ("repo case input block slot revision image outcome code declarations "
          "seconds instructions peak_bytes median_bytes").split()


def read(path):
    return json.loads(path.read_bytes())


def digest(data):
    return hashlib.sha256(data).hexdigest()


def formal_inputs(receipt):
    """Pin the build dependencies and the ordered list of requested roots."""
    fields = {k: receipt[k] for k in FORMAL_INPUTS}
    return digest(json.dumps(fields, sort_keys=True, separators=(",", ":")).encode())


def git(*args):
    return subprocess.check_output(["git", *args], cwd=BENCH)


def image_budgets(specs, builds):
    """Only an experiment including main GRH needs the two 96 GiB images."""
    standard = {"before16", "after16"}
    check(specs.keys() == builds.keys() and
          specs.keys() in (standard, standard | {"before96", "after96"}),
          "expected matching image pairs for each budget")
    return (16,) if specs.keys() == standard else (16, 96)


def images(directory, revisions):
    """Bind a pre-commit source label to Git only after reproducing both manifests."""
    specs = read(directory / "revs.json")
    builds = read(directory / "native-images.json")
    budgets = image_budgets(specs, builds)
    result = {}
    for arm, rev in zip(("before", "after"), revisions, strict=True):
        payload = git("show", rev + ":release-manifest.json")
        manifest = json.loads(payload)
        rust = {k: v for k, v in manifest["files"].items()
                if k.startswith("src/") or k in ("build.rs", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml")}
        identity = digest(json.dumps(rust, sort_keys=True).encode())
        for budget in budgets:
            if budget == 96:
                path = "src/resource/profile.rs"
                profile = git("show", rev + ":" + path)
                old = b"MANAGED_LIVE_BYTES: u64 = 17179869184;"
                check(profile.count(old) == 1, "unexpected memory profile")
                manifest["files"][path] = digest(profile.replace(old, b"MANAGED_LIVE_BYTES: u64 = 103079215104;"))
                payload = (json.dumps(manifest, sort_keys=True, indent=2) + "\n").encode()
            label = arm + str(budget)
            spec, build = specs[label], builds[label]
            source = digest(payload)
            check(spec["budget"] == budget and spec["manifest"] == source and spec["inputs"] == identity
                  and spec["revision"] in (rev, "source-sha256-" + identity), f"wrong source for {label}")
            check(build["source_manifest_id"] == spec["key"] == source[:12]
                  and build["source_archive_sha256"].lower() == spec["archive"]
                  and build["profiler_flush"] == "training driver", f"wrong release for {label}")
            key = build["sha256"]
            check(key not in result, "shared image between builds")
            result[key] = dict(build, source=source, revision=rev, budget=budget, recorded=spec["revision"])
    return result


def exported(row, repo, jobs, formal):
    """Validate source-built exports as well as the pinned published files."""
    name = row["task"]
    if repo == "openai/math":
        check(row["corpus"] == math_cases.REVISION and row["config"] == jobs[name]["config"],
              f"wrong OpenAI source for {name}")
        if "export" in row:
            math_cases.verify_export(row["export"])
            check(row["export"]["full"], f"incomplete OpenAI export for {name}")
    elif repo == FORMAL:
        receipt, spec = row["export"], formal[name]
        check(row["corpus"] == receipt["commit"] == FORMAL_REVISION and receipt["repo"] == repo
              and row["config"] == spec["config"] and formal_inputs(receipt) == spec["inputs_sha256"]
              and len(receipt["targets"]) == len(set(receipt["targets"])) == int(spec["roots"])
              and receipt["sha256"] == row["input"] and receipt["size"] == row["size"]
              and all(receipt[k] == spec[k] for k in
                      ("config", "config_sha256", "solution_module", "lean_version", "lean4export")),
              f"wrong Anthropic source for {name}")


def collect(directory, revisions):
    builds = images(directory, revisions)
    expected = inventory()
    primary = read(BENCH / "evidence/zen3.json")
    windows = BENCH / "windows"
    jobs = math_cases.names(windows / "jobs.csv")
    with (windows / "formal-math.csv").open(newline="") as fp:
        formal = {r["case"]: r for r in csv.DictReader(fp)}
    paths = [p for task in zen3.TASKS for p in directory.glob(f"{task}-*.json")]
    for sub in ("runs", "repeats", "formal", "extra"):
        paths.extend((directory / sub).glob("*.json"))
    seen = {}
    for path in paths:
        r = read(path)
        name = r["task"]
        repo = name if path.parent == directory else r.get("repo", "openai/math")
        check(name in expected.get(repo, {}), f"unknown {repo} export {name}")
        pinned = expected[repo][name]
        if pinned:
            check(r["input"] == pinned, f"changed export for {name}")
        else:
            check("export" in r, f"missing source receipt for {name}")
        size = primary["bytes"][name] if repo in zen3.TASKS else r["size"]
        exported(r, repo, jobs, formal)
        signature = (size, r["input"], r.get("config"), r.get("export"))
        check(seen.setdefault(name, signature) == signature, f"mixed export receipts for {name}")
        check(r["binary"] in builds, f"unrecognized image for {name}")
        image = builds[r["binary"]]
        check(image["recorded"] == r["revision"], f"wrong build label in {path.name}")
        r["revision"] = image["revision"]
        timeout = r.get("status") == "timeout"
        if timeout:
            check(r["limit_s"] == 7200 and repo != "arena", "unexpected timeout")
        data = dict(inputs={name: r["input"]}, bytes={name: size}, images=builds,
                    trials=[] if timeout else [r], timeouts=[r] if timeout else [])
        zen3.groups(data, {name: image["revision"]}, timeout_tasks=(name,))
        yield repo, r


def render(records, revisions):
    """Keep a lone receipt pending. Never publish half a pair or reuse another block."""
    order = list(inventory())
    grouped = {}
    accepted = {}
    for repo, row in records:
        # Arena already compares every report with its reference. Other
        # exports must agree even on the names and order of assumed axioms.
        report = row.get("report") or {}
        if row.get("status") != "timeout" and report.get("outcome") == "accept":
            result = {k: v for k, v in report.items() if k not in ("build", "specification")}
            result["accounting"] = {k: v for k, v in report.get("accounting", {}).items()
                                    if k not in ("work_charged", "peak_live_capacity_bytes")}
            proof = repo, row["task"]
            check(accepted.setdefault(proof, result) == result,
                  f"accepted reports differ for {repo}/{row['task']}")
        key = order.index(repo), row["task"], row["block"]
        block = grouped.setdefault(key, {})
        rev = row["revision"]
        check(rev in revisions and rev not in block, f"duplicate or unknown revision for {row['task']}")
        stamp = datetime.fromisoformat(row.get("utc") or row["started"])
        check(stamp.tzinfo is not None, "ambiguous measurement time")
        block[rev] = stamp, row
    out = io.StringIO()
    writer = csv.writer(out, lineterminator="\n")
    writer.writerow(FIELDS)
    for (i, name, block), group in sorted(grouped.items()):
        if len(group) < 2:
            print(f"Pending {order[i]}/{name} block {block + 1}", file=sys.stderr)
            continue
        (t, a), (u, b) = group.values()
        check(t != u and a["input"] == b["input"], f"ambiguous pair for {name}")
        if not any(r.get("status") == "timeout" for r in (a, b)):
            check(a["resource_profile"] == b["resource_profile"], f"mixed resource profiles for {name}")
        for slot, (_, r) in enumerate(sorted(group.values()), 1):
            timeout = r.get("status") == "timeout"
            report = {} if timeout else r.get("report") or {}
            state = "matched" if order[i] == "arena" else report.get("outcome", r.get("status"))
            metrics = [None if timeout else r[k] for k in ("seconds", "instructions", "peak", "median")]
            writer.writerow([order[i], name, r["input"], block + 1, slot, r["revision"], r["binary"],
                             state, report.get("code", r.get("status")), report.get("checked_declarations"),
                             *metrics])
    out.seek(0)
    coverage(pairs(csv.DictReader(out), *revisions), *revisions)
    return out.getvalue()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("before")
    parser.add_argument("after")
    args = parser.parse_args()
    refs = [args.before, args.after]
    check(all(re.fullmatch("[a-f0-9]{7,40}", ref) for ref in refs), "expected two commit IDs")
    revisions = [git("rev-parse", "--verify", ref + "^{commit}").decode().strip() for ref in refs]
    print(render(collect(args.directory, revisions), revisions), end="")
