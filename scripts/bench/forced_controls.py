"""Compare two equal iterators after a previous argument forced just one of them."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, depth, *, reject=False, copies=1):
    if depth < 0:
        raise ValueError("expected nonnegative depth")
    if copies < 1:
        raise ValueError("expected at least one function row")
    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = terms["Export"](output)
    app, pi = terms["app"], terms["pi"]
    ty = export.write_expression("sort", export.level("succ", 0))
    function = pi("x", ty, ty)
    for name in ("A", "B"):
        export.declare("axiom", name, ty)
    for name in ("G", "H"):
        export.declare("axiom", name, function)

    def fresh(tag, **fields):
        # Interning both bodies together would hide the cost of conversion.
        index = next(export.expressions)
        export.emit({"ie": index, tag: fields})
        return index

    def apply(fn, arg):
        return fresh("app", fn=fn, arg=arg)

    def bind(name, domain, body):
        return fresh("lam", name=export.name(name), type=domain, body=body, binderInfo="default")

    def iterator(label, base, rows):
        x = export.write_expression("bvar", 0)
        f = export.write_expression("bvar", 1)
        body = bind(label, ty, apply(f, apply(f, x)))
        # Distinct outer lambdas share the same inner body. Cycling through
        # them tests reuse when another successful comparison intervenes.
        twice = [bind("f", export.lower(function), body) for _ in range(rows)]
        value = export.lower("G")
        for i in range(depth):
            value = apply(twice[i % rows], value)
        return apply(value, export.lower(base))

    def target(arg):
        return pi("z", "A", app("H", arg))

    a = iterator("source", "A", 1)
    b = iterator("renamed", "B" if reject else "A", copies)
    # Checking seed against the domain demands a before comparing the result.
    export.declare("axiom", "seed", a)
    export.declare("axiom", "witness", pi("w", a, target(a)))
    export.declare("def", "result", target(b), app("witness", "seed"), height=1)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("depth", type=int)
    cli.add_argument("destination", type=Path)
    cli.add_argument("--reject", action="store_true")
    cli.add_argument("--copies", type=int, default=1, help="distinct outer function rows on the right")
    args = cli.parse_args()
    if args.copies < 1:
        cli.error("--copies must be positive")
    with args.destination.open("x", encoding="ascii", newline="\n") as out:
        generate(out, args.depth, reject=args.reject, copies=args.copies)
