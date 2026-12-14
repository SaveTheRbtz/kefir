"""Measure a pinned subset of the OpenAI suite under the Windows lease."""
from argparse import ArgumentParser
import ctypes as ct
import os
import time

from math_download import fetch
from collect import GIB, HERE, arena, image, measure, now, read, require, room, save
from math_cases import FORK, LEAN, MAJOR, REVISION, names


def images():
    require(ct.sizeof(ct.c_void_p) == 8, "Use 64-bit Python")
    require(not any(k.startswith(("KEFIR_", "LLVM_PROFILE_")) for k in os.environ),
            "Unexpected instrumentation or checker options")
    builds = {}
    specs = read(HERE / "revs.json")
    for key, original in (("current16", False), ("original16", True)):
        spec = specs[key]
        require(spec["budget"] == 16 and original == (spec["revision"] == FORK), key)
        exe, receipt = image(spec, original)
        require(receipt["source_archive_sha256"].lower() == spec["archive"], key)
        builds[key] = spec, exe, receipt
    return builds


def check(name, job, digest, builds, blocks):
    target = HERE / "inputs" / (name + ".ndjson")
    require(arena.digest(target) == digest, name)
    size = target.stat().st_size
    cases = [dict(name=name, path=target, size=size, sha256=digest)]
    for block in range(blocks):
        # Counterbalance within each export, keeping the two images adjacent.
        order = list(builds)
        if block % 4 in (1, 2):
            order.reverse()
        for key in order:
            spec, exe, info = builds[key]
            identity = dict(task=name, input=digest, size=size, budget=16, block=block,
                            revision=spec["revision"], binary=info["sha256"],
                            source=spec["manifest"], corpus=REVISION, config=job["config"])
            out = HERE / "runs" / f"{name}-{spec['key']}-{block}.json"
            if out.exists():
                previous = read(out)
                require(identity.items() <= previous.items(), "Conflicting result " + str(out))
                continue
            while room() < 40 * GIB:
                print(now(), "waiting for memory", name, flush=True)
                time.sleep(15)
            print(now(), "start", name, key, block, flush=True)
            record = measure(name, cases, exe, key == "original16")
            save(out, dict(record, **identity))
            print(now(), out.name, record["seconds"], record["instructions"],
                  record["outcomes"], flush=True)
    require(arena.digest(target) == digest, name)


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("cases", nargs="*", help="Challenge names, defaulting to all published exports")
    args = parser.parse_args()
    jobs = names(HERE / "jobs.csv")
    published = read(HERE / "published.json")
    queue = args.cases or [*MAJOR, *(k for k in published if k not in MAJOR)]
    require(len(queue) == len(set(queue)) and set(queue) <= published.keys() <= jobs.keys(), "Invalid queue")
    builds = images()
    (HERE / "runs").mkdir(exist_ok=True)
    (HERE / "inputs").mkdir(exist_ok=True)
    manifest = {r["sha256"]: dict(r, revision=s["revision"], source=s["manifest"], budget=16)
                for s, _, r in builds.values()}
    receipts = HERE / "images.json"
    require(not receipts.exists() or read(receipts) == manifest, "Start a new directory for new builds")
    save(receipts, manifest)
    for name in queue:
        digest = fetch(name, published[name], HERE / "inputs", LEAN)
        check(name, jobs[name], digest, builds, 4 if name in MAJOR else 1)


if __name__ == "__main__":
    main()
