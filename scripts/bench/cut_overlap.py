"""Reconstruct the first split pass on a compact, unrenumbered Lean export (format 3.1).

Use expression slots from a single-pass check. Only the interval between
the planner's first slot and the proof body is decoded. The output describes
the original owner and reachable syntax. The checker can bypass an
owner when it flattens an application. Inspect executed sites separately.
"""

import argparse
from collections import Counter
import csv
from itertools import combinations
import json
import mmap
from pathlib import Path
import sys


def children(row):
    # Match kernel/parallel.rs. Binder premises are invisible on this pass.
    if "app" in row:
        app = row["app"]
        return app["fn"], app["arg"]
    for tag in ("lam", "letE"):
        if tag in row:
            return (row[tag]["body"],)
    return ()


def interval(path, first, body):
    if not 0 <= first <= body < 2**32:
        raise ValueError("expected an inclusive interval of expression IDs")
    with path.open("rb") as source, mmap.mmap(source.fileno(), 0, access=mmap.ACCESS_READ) as data:
        # Expression IDs may be the first or last field. Confirm every ID
        # after parsing so a decimal prefix cannot move the starting point.
        key = f'"ie":{first}'.encode()
        pos = data.find(key)
        while pos >= 0 and data[pos + len(key):pos + len(key) + 1] not in (b",", b"}"):
            pos = data.find(key, pos + len(key))
        if pos < 0:
            raise ValueError("missing first expression in compact export")
        data.seek(data.rfind(b"\n", 0, pos) + 1)
        edges = {}
        while line := data.readline():
            row = json.loads(line)
            if "ie" not in row:
                continue
            i = row["ie"]
            refs = children(row)
            if i != first + len(edges) or any(not 0 <= j < i for j in refs):
                raise ValueError("expected dense expressions with backward references")
            edges[i] = tuple(j for j in refs if j >= first)
            if i == body:
                return edges
    raise ValueError("missing proof body")


def cuts(edges, grain):
    """Count newly visited rows once, propagating a split on every incoming edge."""
    split = {}
    origins = []
    stack = [(max(edges), None)]
    while stack:
        i, start = stack.pop()
        if i in split:
            continue
        if start is None:
            stack.append((i, len(split)))
            stack.extend((child, None) for child in reversed(edges[i]))
        elif any(split[j] for j in edges[i]):
            split[i] = True
        else:
            split[i] = len(split) + 1 - start >= grain
            if split[i]:
                origins.append(i)
    return origins, len(split)


def pairs(edges, workers):
    if not 2 <= workers <= len(edges):
        raise ValueError("expected the initial team size, capped by the interval length")
    grain = (len(edges) + workers - 1) // workers
    origins, visited = cuts(edges, grain)
    if len(origins) < 2:
        return
    # Propagate all origin memberships in one reverse topological pass.
    # A repeated path adds no extra weight at a shared descendant.
    masks = {slot: 1 << rank for rank, slot in enumerate(origins)}
    counts = Counter()
    first, body = min(edges), max(edges)
    for i in range(body, first - 1, -1):
        mask = masks.pop(i, 0)
        if mask:
            counts[mask] += 1
            for child in edges[i]:
                masks[child] = masks.get(child, 0) | mask

    def owner(slot):
        return ((slot * 0x9E3779B1 & 0xFFFFFFFF) * workers) >> 32

    def size(bits):
        return sum(n for mask, n in counts.items() if mask & bits == bits)

    # Moving a cut can separate it from a third cut on its old lane.
    # Count distinct (lane, row) pairs for the whole placement. For a
    # move, subtract rows reached only by this cut on the old lane
    # and add rows missing on the new lane.
    lanes = [0] * workers
    for i, slot in enumerate(origins):
        lanes[owner(slot)] |= 1 << i
    original = sum(n for mask, n in counts.items() for lane in lanes if lane & mask)

    def moved(i, j):
        source = owner(origins[i])
        dest = owner(origins[j])
        if source == dest:
            return original
        bit = 1 << i
        removed = sum(n for mask, n in counts.items() if mask & lanes[source] == bit)
        added = sum(n for mask, n in counts.items() if mask & bit and not mask & lanes[dest])
        return original - removed + added

    sizes = [size(1 << i) for i in range(len(origins))]
    for i, j in combinations(range(len(origins)), 2):
        left, right = origins[i], origins[j]
        shared = size((1 << i) | (1 << j))
        yield dict(first=first, body=body, workers=workers, grain=grain,
                   visited=visited, origins=len(origins), left=left, right=right,
                   left_lane=owner(left), right_lane=owner(right),
                   left_rows=sizes[i], right_rows=sizes[j], shared=shared,
                   original_lane_rows=original, left_to_right=moved(i, j), right_to_left=moved(j, i),
                   candidate=int(owner(left) != owner(right) and 2 * shared >= min(sizes[i], sizes[j])))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("export", type=Path)
    parser.add_argument("--first", type=int, required=True)
    parser.add_argument("--body", type=int, required=True)
    parser.add_argument("--workers", type=int, required=True)
    args = parser.parse_args()
    writer = None
    for row in pairs(interval(args.export, args.first, args.body), args.workers):
        if writer is None:
            writer = csv.DictWriter(sys.stdout, fieldnames=list(row), lineterminator="\n")
            writer.writeheader()
        writer.writerow(row)
    if writer is None:
        print("Fewer than two independent cuts on the initial pass.", file=sys.stderr)


if __name__ == "__main__":
    main()
