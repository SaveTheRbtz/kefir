"""Generate a fresh graph check with many binders or a deep universe name."""

import argparse
from itertools import count
import json
from pathlib import Path


def generate(output, depth, case, deep_name=False):
    if depth < 2 or case not in ("good", "wrong", "universe"):
        raise ValueError("expected a depth of at least two and a known case")
    ids = count()

    def emit(**record):
        output.write((json.dumps(record, separators=(",", ":")) + "\n").encode())

    def term(tag, data):
        slot = next(ids)
        emit(ie=slot, **{tag: data})
        return slot

    def binder(tag, domain, body):
        return term(tag, dict(name=1, type=domain, body=body, binderInfo="default"))

    emit(meta=dict(format={"version": "3.1.0"}, lean=dict(version="synthetic", githash="0" * 40),
                   exporter=dict(name="synthetic", version="1")))
    write = level_boundary if deep_name else identity
    write(emit, term, binder, depth, case)

    # Smaller regular files use the serial checker. Keep the declaration
    # unchanged and append unreferenced rows to reach the worker threshold.
    while output.tell() < 8 << 20:
        output.write(b'{"ie":%d,"bvar":0}' % next(ids) + b" " * 4096 + b"\n")


def identity(emit, term, binder, depth, case):
    """Write the identity proof under depth - 2 unused binders, or a near miss."""
    for i, label in enumerate(("x", "claim", "u"), 1):
        emit(**{"in": i, "str": dict(pre=0, str=label)})
    params = []
    if case == "universe":
        # Identity at an arbitrary universe is a definition, but the
        # declaration below asks for a theorem in Prop.
        emit(il=1, param=3)
        params.append(3)
    sort = term("sort", len(params))
    x, y = term("bvar", 0), term("bvar", 1)
    # For the Prop instance y is a proposition and x is its proof.
    ty = binder("forallE", x, y)
    value = binder("lam", x, y if case == "wrong" else x)
    for _ in range(depth - 1):
        ty = binder("forallE", sort, ty)
        value = binder("lam", sort, value)
    emit(thm=dict(name=2, type=ty, value=value, levelParams=params, all=[2]))


def level_boundary(emit, term, binder, depth, case):
    """Under Tall.{u} : Sort (u+2), check (fun _ : Tall.{v} => Prop) : Tall.{v} → Type."""
    for i, label in enumerate(("x", "Tall", "u", "test"), 1):
        emit(**{"in": i, "str": dict(pre=0, str=label)})
    v = 0
    for i in range(5, depth + 5):
        emit(**{"in": i, "str": dict(pre=v, str="v")})
        v = i
    emit(il=1, param=3)
    emit(il=2, succ=1)
    emit(il=3, succ=2)
    emit(il=4, param=v)
    emit(il=5, succ=0)
    emit(axiom=dict(name=2, type=term("sort", 3), levelParams=[3], isUnsafe=False))
    domain = term("const", dict(name=2, us=[4]))
    data, prop = term("sort", 5), term("sort", 0)
    ty = binder("forallE", domain, data)
    value = binder("lam", domain, data if case == "wrong" else prop)
    decl = dict(name=4, all=[4], type=ty, value=value, levelParams=[v])
    if case == "universe":
        emit(thm=decl)
    else:
        emit(**{"def": dict(decl, safety="safe", hints="abbrev")})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("depth", type=int)
    parser.add_argument("output", type=Path)
    parser.add_argument("--case", default="good", choices=("good", "wrong", "universe"))
    parser.add_argument("--deep-name", action="store_true",
                        help="use depth for the universe name of a single matched pair")
    args = parser.parse_args()
    if args.depth < 2:
        parser.error("depth must be at least two")
    with args.output.open("xb") as stream:
        generate(stream, args.depth, args.case, args.deep_name)
