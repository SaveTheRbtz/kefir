"""Generate Lean exports that straddle the thresholds for reusing previous checks.

The first theorem builds a reusable tree. Each following theorem uses part of it
with a fresh combiner (global) or a different right child (local).
"""

import argparse
import json
from functools import cache
from itertools import count
from pathlib import Path


def generate(output, kind, width, repeats=3, *, reject=False):
    """A family F over a proposition cannot distinguish two proofs of it."""
    if kind not in ("global", "local") or width <= 0 or repeats < 0:
        raise ValueError("expected global or local, positive width and nonnegative repeats")
    names, expressions = count(1), count()

    def emit(**fields):
        print(json.dumps(fields, separators=(",", ":")), file=output)

    @cache
    def name(label):
        i = next(names)
        emit(**{"in": i, "str": {"pre": 0, "str": label}})
        return i

    @cache
    def term(tag, *fields):
        if tag == "const":
            data = {"name": name(fields[0]), "us": []}
        elif tag == "app":
            data = dict(zip(("fn", "arg"), fields, strict=True))
        elif tag in ("lam", "forallE"):
            data = dict(name=name("v"), type=fields[0], body=fields[1], binderInfo="default")
        else:
            (data,) = fields
        i = next(expressions)
        emit(ie=i, **{tag: data})
        return i

    def axiom(label, ty):
        emit(axiom=dict(name=name(label), type=ty, levelParams=[], isUnsafe=False))
        return term("const", label)

    def pi(dom, body):
        return term("forallE", dom, body)

    def apply(f, x):
        return term("app", f, x)

    def tree(join, leaves):
        while len(leaves) > 1:
            pairs = zip(leaves[::2], leaves[1::2], strict=False)
            parents = [apply(apply(join, a), b) for a, b in pairs]
            if len(leaves) % 2:
                parents.append(leaves[-1])
            leaves = parents
        return leaves[0]

    emit(meta=dict(
        format={"version": "3.1.0"},
        lean={"version": "synthetic", "githash": "0" * 40},
        exporter={"name": "synthetic", "version": "1"},
    ))
    emit(il=1, succ=0)
    prop = term("sort", 0)
    a = axiom("A", term("sort", 1) if reject else prop)
    y = axiom("y", a)
    local = kind == "local"
    size = 2 * width + repeats if local else width
    xs = [axiom(f"x{i}", a) for i in range(size)]
    family = pi(a, prop)
    zero = term("bvar", 0)
    if local:
        # Before binding the combiner, H is #0 and F is #1.
        one, two, three = (term("bvar", i) for i in (1, 2, 3))
        producer = pi(a, apply(one, zero))
        combiner = pi(apply(one, y), pi(apply(two, y), apply(three, y)))
        binders = (combiner, producer, family)
        h, target = one, apply(two, y)
        joins = [zero] * (repeats + 1)
    else:
        f = axiom("F", family)
        h = axiom("H", pi(a, apply(f, zero)))
        target = apply(f, y)
        binders = ()
        joins = [axiom(f"join{i}", pi(target, pi(target, target))) for i in range(repeats + 1)]

    leaves = [apply(h, x) for x in xs]
    for i, join in enumerate(joins):
        if local:
            # Keep the left subtree identical. A distinct right child rules out theorem aliases.
            left = tree(join, leaves[:width])
            right = leaves[2 * width + i - 1] if i else tree(join, leaves[width:2 * width])
            proof = apply(apply(join, left), right)
        else:
            # Vary the combiner so the next declaration can reuse only the shared operands.
            proof = tree(join, leaves[:256] if i else leaves)
        ty = target
        for dom in binders:
            ty, proof = pi(dom, ty), term("lam", dom, proof)
        key = name(f"test{i}")
        emit(thm=dict(name=key, type=ty, value=proof, levelParams=[], all=[key]))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("kind", choices=("global", "local"))
    cli.add_argument("width", type=int)
    cli.add_argument("destination", type=Path)
    cli.add_argument("--repeats", type=int, default=3)
    cli.add_argument("--reject", action="store_true", help="make A a type with distinct elements")
    args = cli.parse_args()
    with args.destination.open("x", encoding="ascii", newline="\n") as out:
        generate(out, args.kind, args.width, args.repeats, reject=args.reject)
