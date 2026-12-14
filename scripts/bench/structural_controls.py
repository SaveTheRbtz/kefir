"""Generate equal types with different sharing for repeated structural comparisons."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, width, count, *, reject=False, shared=False):
    if width < 2 or width & (width - 1) or count <= 0:
        raise ValueError("expected a power-of-two width >= 2 and a positive cast count")
    workload = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = workload["Export"](output)
    pi = workload["pi"]
    ty = export.write_expression("sort", export.level("succ", 0))
    export.declare("axiom", "Atom", ty)
    export.declare("axiom", "Other", ty)
    export.declare("axiom", "PairType", pi("x", ty, pi("y", ty, ty)))
    head = export.lower("PairType")

    # Bypass the generator's interning for separate occurrences of equal syntax.
    def row(tag, **fields):
        slot = next(export.expressions)
        export.emit({"ie": slot, tag: fields})
        return slot

    def leaf():
        return row("const", name=export.name("Atom"), us=[])

    def app(fn, arg):
        return row("app", fn=fn, arg=arg)

    def pair(a, b):
        return app(app(head, a), b)

    def balanced(nodes):
        while len(nodes) > 1:
            nodes = [pair(nodes[i], nodes[i + 1]) for i in range(0, len(nodes), 2)]
        return nodes[0]

    def repeat(node):
        for _ in range(width.bit_length() - 1):
            node = pair(node, node)
        return node

    # Both trees have width ** 2 leaves. One shares within each row,
    # the other repeats an entire row. A pair can visit the full product.
    left = balanced([repeat(leaf()) for _ in range(width)])
    right = repeat(balanced([leaf() for _ in range(width)]))
    if shared:
        first, second = left, right
        for _ in range(6):
            left = pair(first, left)
            right = pair(second, right)
    export.declare("axiom", "Witness", left)
    export.declare("axiom", "Cast", pi("x", right, left))
    cast = export.lower("Cast")
    value = export.lower("Witness")
    for _ in range(count):
        value = app(cast, value)
    claim = export.name("Compare")
    target = export.lower("Other") if reject else left
    export.emit({"def": dict(name=claim, all=[claim], type=target, value=value,
                             levelParams=[], safety="unsafe", hints="abbrev")})


def spine(output, depth, count, *, left, reject):
    """Force the differing leaf down function edges or argument edges."""
    if depth <= 0 or count <= 0:
        raise ValueError("expected a positive depth and cast count")
    workload = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = workload["Export"](output)
    pi = workload["pi"]
    one = export.level("succ", 0)
    ty = export.write_expression("sort", one)
    export.declare("axiom", "Atom", ty)
    export.declare("axiom", "Other", ty)
    domain = ty
    for _ in range(depth if left else 1):
        domain = pi("_", ty, domain)
    export.declare("axiom", "F", domain)
    family, atom = export.lower("F"), export.lower("Atom")

    def app(f, x):
        return export.write_expression("app", f, x)

    def path(x):
        result = app(family, x)
        for _ in range(depth - 1):
            result = app(result, atom) if left else app(family, result)
        return result

    target = path(atom)
    export.declare("axiom", "Witness", target)
    binder = export.write_expression("bvar", 0)
    export.declare("axiom", "Cast", pi("x", ty, pi("p", path(binder), target)))
    cast = export.lower("Cast")
    value = export.lower("Witness")
    for i in range(count):
        # Fresh rows make the substituted type and the target distinct IDs.
        expr = next(export.expressions)
        name = export.name("Other" if reject and i + 1 == count else "Atom")
        export.emit({"ie": expr, "const": dict(name=name, us=[])})
        value = app(app(cast, expr), value)
    # Select ordinary inference just as in cast_controls.py.
    export.level("imax", (export.level("param", export.name("u")), one))
    claim = export.name("Compare")
    export.emit({"def": dict(name=claim, all=[claim], type=target, value=value,
                             levelParams=[], safety="unsafe", hints="abbrev")})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("width", type=int)
    parser.add_argument("count", type=int)
    parser.add_argument("output", type=Path)
    parser.add_argument("--reject", action="store_true")
    shape = parser.add_mutually_exclusive_group()
    shape.add_argument("--shared", action="store_true")
    shape.add_argument("--spine", choices=("left", "right"), help="use width as application depth")
    args = parser.parse_args()
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        if args.spine:
            spine(stream, args.width, args.count, left=args.spine == "left", reject=args.reject)
        else:
            generate(stream, args.width, args.count, reject=args.reject, shared=args.shared)
