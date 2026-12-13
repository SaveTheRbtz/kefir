"""Exercise local retirement by comparing two dependent telescopes per cast."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, pairs, count, *, reject=False):
    if pairs <= 0 or count <= 0:
        raise ValueError("expected positive binder-pair and cast counts")
    terms = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = terms["Export"](output)
    pi, lam, app = terms["pi"], terms["lam"], terms["app"]
    ty = export.write_expression("sort", export.level("succ", 0))
    export.declare("axiom", "Atom", ty)
    export.declare("axiom", "Other", ty)
    export.declare("axiom", "P", pi("t", "Atom", ty))

    def telescope(tail):
        for _ in range(pairs):
            tail = pi("t", "Atom", pi("p", app("P", "t"), tail))
        return tail

    # Equal only after reducing the identity application inside the binders.
    plain = telescope("Atom")
    export.declare("axiom", "Witness", plain)
    export.declare("axiom", "Cast", pi("x", ty, pi("y", "x", plain)))
    cast = export.lower("Cast")
    value = export.lower("Witness")
    expanded = export.lower(telescope(app(lam("x", ty, "x"), "Atom")))

    def fresh_app(fn, arg):
        slot = next(export.expressions)
        export.emit({"ie": slot, "app": dict(fn=fn, arg=arg)})
        return slot

    for _ in range(count):
        value = fresh_app(fresh_app(cast, expanded), value)

    # Select ordinary inference for this declaration.
    param = export.level("param", export.name("fresh"))
    export.level("imax", (param, export.level("succ", 0)))
    claim = export.name("Compare")
    target = export.lower("Other" if reject else plain)
    export.emit({"def": dict(name=claim, all=[claim], type=target, value=value,
                             levelParams=[], safety="unsafe", hints="abbrev")})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pairs", type=int)
    parser.add_argument("count", type=int)
    parser.add_argument("output", type=Path)
    parser.add_argument("--reject", action="store_true")
    args = parser.parse_args()
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        generate(stream, args.pairs, args.count, reject=args.reject)
