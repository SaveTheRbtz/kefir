"""Build repeated, independent comparison requests within one inference."""

import argparse
from pathlib import Path
from runpy import run_path


def generate(output, depth, count, *, reject=False, independent=False):
    if depth <= 0 or count <= 0:
        raise ValueError("expected positive depth and cast count")
    library = run_path(str(Path(__file__).resolve().parents[1] / "pgo" / "workload.py"))
    export = library["Export"](output)
    pi, lam = library["pi"], library["lam"]
    one = export.level("succ", 0)
    ty = export.write_expression("sort", one)
    export.declare("axiom", "Atom", ty)
    export.declare("axiom", "Other", ty)
    export.declare("axiom", "Witness", "Atom")
    export.declare("axiom", "Cast", pi("x", ty, pi("y", "Atom" if independent else "x", "Atom")))
    cast = export.lower("Cast")
    value = export.lower("Witness")

    # Substitution creates a new spine of identity redexes on each cast.
    def app(fn, arg):
        return export.write_expression("app", fn, arg)

    identity = export.lower(lam("t", ty, "t"))
    body = export.write_expression("bvar", 0)
    for _ in range(depth):
        body = app(identity, body)
    expand = export.lower(lam("a", ty, body))
    for _ in range(count):
        leaf = next(export.expressions)
        export.emit({"ie": leaf, "const": {"name": export.name("Atom"), "us": []}})
        value = app(app(cast, app(expand, leaf)), value)

    # Select ordinary inference for this declaration.
    param = export.level("param", export.name("fresh"))
    export.level("imax", (param, one))
    claim = export.name("Compare")
    target = export.lower("Other" if reject else "Atom")
    export.emit({"def": dict(name=claim, all=[claim], type=target, value=value,
                             levelParams=[], safety="unsafe", hints="abbrev")})


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("depth", type=int)
    parser.add_argument("count", type=int)
    parser.add_argument("output", type=Path)
    parser.add_argument("--reject", action="store_true")
    parser.add_argument("--independent", action="store_true",
                        help="keep the second domain fixed while checking the first argument")
    args = parser.parse_args()
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        generate(stream, args.depth, args.count, reject=args.reject, independent=args.independent)
