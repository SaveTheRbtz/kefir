"""Prepare deterministic PGO inputs without an installed Lean library."""
from functools import cache
import gzip
from hashlib import sha256
from itertools import count
import json
from pathlib import Path
import sys


class Export:
    def __init__(self, output):
        self.output = output
        self.names = count(1)
        self.levels = count(1)
        self.expressions = count()
        self.emit({"meta": {"exporter": {"name": "synthetic", "version": "1"},
                            "format": {"version": "3.1.0"},
                            "lean": {"version": "synthetic", "githash": "0" * 40}}})

    def emit(self, row):
        self.output.write(json.dumps(row, sort_keys=True, separators=(",", ":")) + "\n")

    @cache
    def name(self, text):
        parent, _, component = text.rpartition(".")
        prefix = self.name(parent) if parent else 0
        index = next(self.names)
        self.emit({"in": index, "str": {"pre": prefix, "str": component}})
        return index

    @cache
    def level(self, kind, argument):
        index = next(self.levels)
        self.emit({"il": index, kind: argument})
        return index

    @cache
    def write_expression(self, tag, *fields):
        if tag in ("sort", "bvar"):
            value, = fields
        elif tag == "app":
            value = dict(zip(("fn", "arg"), fields))
        elif tag == "const":
            value = dict(zip(("name", "us"), fields))
        elif tag == "letE":
            value = dict(zip(("name", "type", "value", "body"), fields), nondep=False)
        else:
            value = dict(zip(("name", "type", "body"), fields), binderInfo="default")
        index = next(self.expressions)
        self.emit({"ie": index, tag: value})
        return index

    @cache
    def lower(self, term, context=()):
        if isinstance(term, int):
            return term
        if isinstance(term, str):
            if term in context:
                return self.write_expression("bvar", context.index(term))
            return self.write_expression("const", self.name(term), ())
        tag, *parts = term
        if tag == "app":
            return self.write_expression(tag, *(self.lower(part, context) for part in parts))
        name, domain, *bodies = parts
        inner = (name,) + context
        values = [self.lower(value, context) for value in bodies[:-1]] + [self.lower(bodies[-1], inner)]
        return self.write_expression(tag, self.name(name), self.lower(domain, context), *values)

    def declare(self, kind, name, ty, body=None, params=(), height=None):
        key = self.name(name)
        data = {"name": key, "type": self.lower(ty), "levelParams": [self.name(p) for p in params]}
        if kind == "axiom":
            data["isUnsafe"] = False
        else:
            data.update(value=self.lower(body), all=[key])
            if kind == "def":
                data.update(safety="safe", hints="abbrev" if height is None else {"regular": height})
        self.emit({kind: data})


def app(function, *arguments):
    for argument in arguments:
        function = ("app", function, argument)
    return function


def pi(name, domain, body):
    return ("forallE", name, domain, body)


def lam(name, domain, body):
    return ("lam", name, domain, body)


def bind(binders, tail, make=pi):
    for name, domain in reversed(binders):
        tail = make(name, domain, tail)
    return tail


def conversions(export, rounds):
    declare = export.declare
    level = export.level("param", export.name("u"))
    sort = export.write_expression("sort", level)
    prop = export.write_expression("sort", 0)

    def poly(name):
        return export.write_expression("const", export.name(name), (level,))

    def related(left, right):
        return app(poly("Related"), "A", left, right)

    a = ("A", sort)
    x = ("x", "A")
    y = ("y", "A")
    z = ("z", "A")
    f = ("map", pi("t", "A", "A"))
    xy = related("x", "y")
    declare("axiom", "Related", bind([a, x, y], prop), params=("u",))
    declare("axiom", "reflexive", bind([a, x], related("x", "x")), params=("u",))
    declare("axiom", "symmetric",
            bind([a, x, y, ("h", xy)], related("y", "x")), params=("u",))
    declare("axiom", "compose",
            bind([a, x, y, z, ("p", xy), ("q", related("y", "z"))], related("x", "z")),
            params=("u",))
    declare("axiom", "congruence",
            bind([a, f, x, y, ("h", xy)], related(app("map", "x"), app("map", "y"))),
            params=("u",))
    for i in range(rounds):
        sides = ["x", "y"]
        binders = [a, f, x, y, ("base", related(*sides))]
        proof = "base"
        for j in range(i % 9):
            name = f"next{j}"
            h = f"link{j}"
            binders += [(name, "A"), (h, related(sides[1], name))]
            proof = app(poly("compose"), "A", *sides, name, proof, h)
            sides[1] = name
        for _ in range(1 + i % 4):
            proof = app(poly("congruence"), "A", "map", *sides, proof)
            sides = [app("map", t) for t in sides]
        if i % 3:
            proof = app(poly("symmetric"), "A", *sides, proof)
            sides.reverse()
        if i % 2:
            proof = ("letE", "conclusion", related(*sides), proof, "conclusion")
        statement = related(*sides)
        name = f"composition{i}"
        declare("thm", name, bind(binders, statement), bind(binders, proof, lam), params=("u",))
        applied = app(poly(name), *(n for n, _ in binders))
        reversed_proof = app(poly("symmetric"), "A", *sides, applied)
        double = app(poly("symmetric"), "A", sides[1], sides[0], reversed_proof)
        declare("thm", f"reverseTwice{i}", bind(binders, statement), bind(binders, double, lam), params=("u",))

    # Give the optimizer dependent applications on both narrow and
    # broad contexts. Prove that a binary operator preserves Related
    # through every node of a full tree, keeping both endpoints and
    # the proof of the relation available to each parent.
    op = ("op", pi("s", "A", pi("t", "A", "A")))
    lhs = app("op", "l", "r")
    rhs = app("op", "l2", "r2")
    arguments = [a, op, ("l", "A"), ("l2", "A"), ("r", "A"), ("r2", "A"),
                 ("hl", related("l", "l2")), ("hr", related("r", "r2"))]
    declare("axiom", "binary_congruence", bind(arguments, related(lhs, rhs)), params=("u",))
    combine = poly("binary_congruence")
    max_depth, max_width = 8, 16
    for i in range(rounds):
        depth = 1 + i % max_depth
        width = 1 + (i // max_depth) % max_width
        variables = [(f"a{j}", f"b{j}", f"h{j}") for j in range(width)]
        binders = [a, op]
        for left, right, proof in variables:
            binders.extend([(left, "A"), (right, "A"), (proof, related(left, right))])
        context = tuple(n for n, _ in reversed(binders))
        # Change the stride on each pass through all tree shapes. The
        # bit count varies the reuse of variables in neighboring subtrees.
        stride = 1 + i // (max_depth * max_width)
        layer = [variables[(j * stride + bin(j).count("1") + i) % width]
                 for j in range(1 << depth)]
        while len(layer) > 1:
            parents = []
            for (x1, y1, h1), (x2, y2, h2) in zip(layer[::2], layer[1::2]):
                derivation = app(combine, "A", "op", x1, y1, x2, y2, h1, h2)
                parents.append((export.lower(app("op", x1, x2), context),
                                export.lower(app("op", y1, y2), context),
                                export.lower(derivation, context)))
            layer = parents
        left, right, evidence = layer[0]
        declare("thm", f"preserve{i}", bind(binders, related(left, right)),
                bind(binders, evidence, lam), params=("u",))


def finite_conversions(export, rounds):
    """Check dependent elimination and reduction for a generated two-point type."""
    lower, name, declare = export.lower, export.name, export.declare
    one = export.level("succ", 0)
    data = export.write_expression("sort", one)
    prop = export.write_expression("sort", 0)
    u = export.level("param", name("u"))
    sort_u = export.write_expression("sort", u)
    family = "Switch"
    low, high = "Switch.low", "Switch.high"
    recursor = "Switch.rec"
    motive = pi("s", family, sort_u)
    branches = [("motive", motive), ("lo", app("motive", low)), ("hi", app("motive", high))]

    signature = bind(branches, pi("s", family, app("motive", "s")), pi)
    family_name = name(family)
    ctors = [name(low), name(high)]
    type_row = dict(name=family_name, levelParams=[], type=data, numParams=0, numIndices=0,
                    all=[family_name], ctors=ctors, numNested=0, isRec=False, isUnsafe=False,
                    isReflexive=False)
    constructors = [dict(name=c, levelParams=[], type=lower(family), induct=family_name,
                         cidx=i, numParams=0, numFields=0, isUnsafe=False)
                    for i, c in enumerate(ctors)]
    rules = [dict(ctor=c, nfields=0, rhs=lower(bind(branches, branch, lam)))
             for c, branch in zip(ctors, ("lo", "hi"))]
    rec = dict(name=name(recursor), levelParams=[name("u")], type=lower(signature),
               all=[family_name], numParams=0, numIndices=0, numMotives=1, numMinors=2,
               rules=rules, k=False, isUnsafe=False)
    export.emit({"inductive": dict(types=[type_row], ctors=constructors, recs=[rec])})
    data_rec = export.write_expression("const", name(recursor), (one,))
    proof_rec = export.write_expression("const", name(recursor), (0,))
    pred = "switchProperty"
    declare("axiom", pred, pi("s", family, prop))
    declare("axiom", "atLow", app(pred, low))
    declare("axiom", "atHigh", app(pred, high))
    function = pi("s", family, family)
    constant_motive = lam("s", family, family)
    declare("def", "flipSwitch", function, lam("s", family, app(data_rec, constant_motive, high, low, "s")))
    for i in range(rounds):
        path = f"switchPath{i}"
        term = "s"
        length = 1 + i % 6
        for _ in range(length):
            term = app("flipSwitch", term)
        declare("def", path, function, lam("s", family, term), height=2 + i % 8)
        start = (low, high)[i % 2]
        finish = ("atLow", "atHigh")[(i + length) % 2]
        declare("thm", f"switchEndpoint{i}", app(pred, app(path, start)), finish)
        motive = lam("s", family, app(pred, app(path, "s")))
        lo = ("atLow", "atHigh")[length % 2]
        hi = ("atHigh", "atLow")[length % 2]
        decide = lam("s", family, app(proof_rec, motive, lo, hi, "s"))
        declare("thm", f"switchAll{i}", pi("s", family, app(pred, app(path, "s"))), decide)


def transports(export, rounds):
    """Compare two spellings of a chain of maps under an arbitrary predicate."""
    u, v = (export.level("param", export.name(p)) for p in ("u", "v"))
    a, b = export.write_expression("sort", u), export.write_expression("sort", v)
    prop = export.write_expression("sort", 0)
    args = [("A", a), ("B", b), ("f", pi("x", "A", "B")), ("x", "A")]
    export.declare("def", "applyMap", bind(args, "B"), bind(args, app("f", "x"), lam), ("u", "v"))

    for i in range(rounds):
        binders = [("A", a), ("B", b), ("x", "A")]
        wrapped = direct = "x"
        # Alternate universes and vary the distance to the captured arguments.
        for j in range(2 + i % 15):
            src, dst, levels = ("A", "B", (u, v)) if j % 2 == 0 else ("B", "A", (v, u))
            name = f"map{i}_{j}"
            binders.append((name, pi("t", src, dst)))
            apply = export.write_expression("const", export.name("applyMap"), levels)
            wrapped = app(apply, src, dst, name, wrapped)
            fn = lam("w", src, app(name, "w")) if j % 3 == 2 else name
            direct = app(fn, direct)

        # Mix signature formation with proofs of P (f x) from P (applyMap f x).
        binders.extend([("P", pi("t", dst, prop)), ("h", app("P", wrapped))])
        statement = bind(binders, app("P", direct))
        if i % 3 == 0:
            export.declare("axiom", f"transportAxiom{i}", statement, params=("u", "v"))
        else:
            export.declare("thm", f"transport{i}", statement, bind(binders, "h", lam), ("u", "v"))


def generate(output, rounds, invalid):
    # A transport emits about a quarter as many bytes as one original round.
    sets = 0 if invalid else rounds // 4
    rounds -= sets
    export = Export(output)
    declare = export.declare
    one = export.level("succ", 0)
    type_ = export.write_expression("sort", one)
    prop = export.write_expression("sort", 0)
    sort_u = export.write_expression("sort", export.level("param", export.name("u")))
    identity = export.write_expression("const", export.name("identity"), (one,))
    declare("def", "identity", pi("A", sort_u, pi("x", "A", "A")),
            lam("A", sort_u, lam("x", "A", "x")), ("u",))
    declare("axiom", "Carrier", type_)
    carrier = "Carrier"
    endomorphism = pi("x", carrier, carrier)
    declare("axiom", "advance", endomorphism)
    declare("axiom", "Predicate", pi("x", carrier, prop))
    declare("axiom", "Item", pi("x", carrier, type_))
    item = app("Item", "x")
    declare("axiom", "make", pi("x", carrier, item))
    declare("axiom", "Property", pi("x", carrier, pi("y", item, prop)))
    declare("axiom", "establish", pi("x", carrier, pi("y", item, app("Property", "x", "y"))))
    predicate = app("Predicate", "x")
    declare("axiom", "witness", pi("x", carrier, predicate))
    declare("axiom", "Family", pi("x", carrier, pi("h", predicate, type_)))
    declare("axiom", "introduce", pi("x", carrier, pi("h", predicate, app("Family", "x", "h"))))
    declare("def", "Numeral", type_, pi("f", endomorphism, endomorphism))
    declare("def", "number0", "Numeral", lam("f", endomorphism, lam("x", carrier, "x")))
    declare("def", "successor", pi("n", "Numeral", "Numeral"),
            lam("n", "Numeral", lam("f", endomorphism, lam("x", carrier, app("f", app("n", "f", "x"))))), height=1)
    for n in range(1, 12):
        declare("def", f"number{n}", "Numeral", app("successor", f"number{n-1}"), height=n+1)

    proof_type = pi("P", prop, pi("h", "P", "P"))
    for i in range(rounds):
        n = i % 12
        lhs = app(f"number{n}", "advance", "x")
        rhs = "x"
        for _ in range(n):
            rhs = app("advance", rhs)
        if i % 3 == 0:
            rhs = ("letE", "y", carrier, rhs, app(identity, carrier, "y"))
        walk = f"walk{i}"
        declare("def", walk, endomorphism, lam("x", carrier, rhs), height=2 + i % 19)
        result = app(walk, "x")
        family = f"item{i}"
        declare("def", family, pi("x", carrier, type_), lam("x", carrier, app("Item", result)))
        member = f"member{i}"
        declare("def", member, pi("x", carrier, app(family, "x")), lam("x", carrier, app("make", lhs)))
        declare("thm", f"property{i}", pi("x", carrier, app("Property", result, app(member, "x"))),
                lam("x", carrier, app("establish", lhs, app("make", lhs))))
        witness = f"witness{i}"
        declare("thm", witness, pi("x", carrier, app("Predicate", result)), lam("x", carrier, app("witness", lhs)))
        declare("def", f"dependent{i}", pi("x", carrier, app("Family", result, app(witness, "x"))),
                lam("x", carrier, app("introduce", lhs, app("witness", lhs))), height=2 + i % 10)
        proof = "h"
        if i % 11:
            for _ in range(1 + i % 4):
                proof = app(f"proof{i-1}", "P", proof)
        declare("thm", f"proof{i}", proof_type, lam("P", prop, lam("h", "P", proof)))

    conversions(export, rounds)
    finite_conversions(export, max(1, rounds // 2))

    if sets:
        transports(export, 4 * sets)

    if invalid:
        # Carrier is a type in Type and cannot serve as a theorem statement.
        declare("thm", "invalid", carrier, type_)


if __name__ == "__main__":
    valid_rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 900
    for destination, rounds, invalid in [(sys.argv[1], valid_rounds, False), (sys.argv[2], 2, True)]:
        with Path(destination).open("w", encoding="utf-8") as output:
            generate(output, rounds, invalid)
    if len(sys.argv) > 4:
        data = gzip.decompress(Path(__file__).with_name("arithmetic.ndjson.gz").read_bytes())
        if sha256(data).hexdigest() != "8b59c39c74427ea79f65c0eb50c1f729cb2bf6be1da121dbaed1d3e22f2ba6cf":
            raise ValueError("wide arithmetic training export changed")
        Path(sys.argv[4]).write_bytes(data)
