"""Check open products and let-bound numerals using real Lean definitions.

For z = (x + k) * y, prove by reflexivity that a Nat.rec on z agrees
with a named copy of the same recursor. Change the copy's zero case for
a false statement, witnessed by y = 0. Both inputs use the same proof.
"""

import argparse
import arena
from hashlib import sha256
from itertools import count
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory


CASES = ("local", "application", "defined", "discarded")


def generate(source, output, k, invalid=False, case="local"):
    data = source.read_bytes()
    if sha256(data).hexdigest() != "41333e6e8c06623d8064583e040d2983148ca7d2c6e98b6604c0fc98ef8b7102":
        raise ValueError("expected the pinned Arena perf/magma-list-pair-n7.ndjson")
    if k < 0:
        raise ValueError("expected a natural number")
    if case not in CASES:
        raise ValueError("unknown operand")

    # Keep the real definitions through Nat.mul, including their recursors.
    prefix = data.splitlines()[:5850]
    records = [json.loads(line) for line in prefix]
    theorem = 1 + max(row.get("in", 0) for row in records)
    alias = theorem + 1
    ids = count(1 + max(row.get("ie", 0) for row in records))
    rows = [{"in": theorem, "str": {"pre": 0, "str": "localMajor"}}]
    if case != "defined":
        rows.append({"in": alias, "str": {"pre": 0, "str": "viaElimination"}})

    def expr(**fields):
        i = next(ids)
        rows.append(dict(ie=i, **fields))
        return i

    def const(name, *levels):
        return expr(const=dict(name=name, us=levels))

    def apply(fn, *args):
        for arg in args:
            fn = expr(app=dict(fn=fn, arg=arg))
        return fn

    def binder(body, kind="lam", domain=None):
        ty = nat if domain is None else domain
        return expr(**{kind: dict(name=0, type=ty, body=body, binderInfo="default")})

    def eliminate(zero):
        # Nat.rec (fun _ => Nat) zero (fun _ _ => 1)
        return apply(const(66, one), binder(nat), expr(natVal=str(zero)),
                     binder(binder(expr(natVal="1"))))

    # Level and name IDs in the pinned prefix.
    one, nat = 4, const(62)
    eq, refl, add, mul = 29, 30, 527, 697
    if case == "defined":
        # The local has a value here. To accept by reflexivity the checker
        # has to establish that 3 * y reduces to the expected numeral.
        value = expr(natVal=str(k))

        def let(body):
            return expr(letE=dict(name=0, type=nat, value=value, body=body, nondep=False))

        product = apply(const(mul), expr(natVal="3"), expr(bvar=0))
        target = expr(natVal=str(3 * k + int(invalid)))
        ty = let(apply(const(eq, one), nat, product, target))
        proof = let(apply(const(refl, one), nat, product))
    else:
        x, y = expr(bvar=1), expr(bvar=0)
        domain = binder(nat, "forallE") if case == "application" else nat
        right = apply(y, x) if case == "application" else y
        offset = expr(natVal=str(k))
        if case == "discarded":
            # (fun _ : Nat => x + k) Nat has a bad argument even though
            # the function discards it and the product stays neutral.
            body = apply(const(add), expr(bvar=2), offset)
            left = apply(binder(body), nat if invalid else x)
        else:
            left = apply(const(add), x, offset)
        z = apply(const(mul), left, right)
        direct = apply(eliminate(0), z)
        alias_type = binder(nat, "forallE")
        alias_value = binder(apply(eliminate(int(invalid and case != "discarded")), y))
        rows.append({"def": dict(name=alias, all=[alias], safety="safe", hints={"regular": 1},
                                 type=alias_type, value=alias_value, levelParams=[])})
        indirect = apply(const(alias), z)
        equality = apply(const(eq, one), nat, direct, indirect)
        ty = binder(binder(equality, "forallE", domain), "forallE")
        proof = binder(binder(apply(const(refl, one), nat, direct), domain=domain))
    rows.append(dict(thm=dict(all=[theorem], levelParams=[], name=theorem, type=ty, value=proof)))
    suffix = [json.dumps(row, separators=(",", ":")).encode() for row in rows]
    output.write_bytes(b"\n".join(prefix + suffix) + b"\n")


def check(checker, source):
    with TemporaryDirectory() as folder:
        path = Path(folder) / "product.ndjson"
        for case in CASES:
            for k in (0, 2, 64, 4096, 1_000_000):
                for invalid in (False, True):
                    generate(source, path, k, invalid, case)
                    result = subprocess.run(
                        [checker.resolve(), "--axiom-policy=allow-all-declared-axioms",
                         arena.INTEL_MEMORY, "--proof-threads=1"],
                        env={**os.environ, "IN": str(path)}, stdout=subprocess.PIPE)
                    report = json.loads(result.stdout)
                    expected = (1, "reject", "checking.failed") if invalid else (0, "accept", "checked")
                    actual = result.returncode, report["outcome"], report["code"]
                    if actual != expected:
                        raise ValueError(f"{case} k={k} invalid={invalid}: expected {expected}, got {actual}")
                    charges = report["accounting"]
                    print(case, k, report["outcome"], charges["work_charged"],
                          charges["peak_live_capacity_bytes"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checker", type=Path)
    parser.add_argument("source", type=Path, help="Arena's perf/magma-list-pair-n7.ndjson")
    args = parser.parse_args()
    check(args.checker, args.source)
