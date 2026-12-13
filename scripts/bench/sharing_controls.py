"""Generate the three original-prefix controls in the proof sharing study."""

import argparse
import json
from pathlib import Path


def generate(output, case):
    if case not in ("frontier", "future", "levels"):
        raise ValueError(case)

    def emit(record, *, header=False):
        print(json.dumps(record, sort_keys=header, separators=(",", ":")), file=output)

    emit({"meta": {
        "exporter": {"name": "synthetic", "version": "1"},
        "format": {"version": "3.1.0"},
        "lean": {"githash": "0" * 40, "version": "synthetic"},
    }}, header=True)
    emit({"ie": 0, "sort": 0})
    for name, symbol in enumerate(("P", "p"), 1):
        emit({"in": name, "str": {"pre": 0, "str": symbol}})
        if name == 2:
            emit({"const": {"name": 1, "us": []}, "ie": 1})
        emit({"axiom": {"isUnsafe": False, "levelParams": [], "name": name, "type": name - 1}})

    count = 4096
    # Include all names from the outset. Grow the chain past the normal
    # parallel threshold without creating any extra proof obligations.
    padding = "x" * (512 if case == "levels" else 2048)
    for name in range(3, count + 3):
        emit({"in": name, "str": {"pre": 0, "str": f"t{name}{padding}"}})
    if case == "levels":
        for i in range(1, 262145):
            emit({"il": i, "succ": 0})

    # The first job fills the highest index. A subsequent in-bounds slot
    # can still be empty at the consumer's frontier.
    order = [count + 2, *range(3, count + 2)]
    for i, name in enumerate(order):
        parent = 2 if i == 0 else order[i - 1]
        if case == "future" and i == count // 2:
            parent = order[i + 1]
        emit({"ie": i + 2, "const": {"name": parent, "us": []}})
        emit({"thm": {"all": [name], "levelParams": [], "name": name, "type": 1, "value": i + 2}})


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("case", choices=("frontier", "future", "levels"))
    cli.add_argument("destination", type=Path)
    args = cli.parse_args()
    with args.destination.open("x", encoding="ascii", newline="\n") as f:
        generate(f, args.case)
