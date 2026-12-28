"""Build the ordinary head-reduction controls in PERFORMANCE-STUDIES.md."""

import argparse
from hashlib import sha256
from pathlib import Path


SOURCE = "6e669aef4f85d584bff3e35cb5a9603e859e1a0c6290a46661560883823d6088"

# These unused entries select ordinary inference for the final theorem.
# Its inputs and the original expression numbering are unchanged.
LEVELS = b"""{"in":9012,"str":{"pre":0,"str":"freshScopeProbe"}}
{"il":57,"param":9012}
{"il":58,"succ":0}
{"il":59,"imax":[57,58]}
"""


def generate(source, case):
    data = source.read_bytes()
    if sha256(data).hexdigest() != SOURCE:
        raise ValueError("expected the pinned perf/ite-taken-branch.ndjson export")
    prefix, theorem = data.rstrip().rsplit(b"\n", 1)
    if case in ("accept", "reject"):
        prefix = prefix.replace(b'{"ie":78314,"natVal":"300"}', b'{"ie":78314,"natVal":"9"}')
    if case == "reject":
        # An ill-typed argument reached after the expensive comparison.
        prefix = prefix.replace(b'"arg":78401,"fn":78399', b'"arg":1,"fn":78399')
    return prefix + b"\n" + LEVELS + theorem + b"\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("case", choices=("accept", "reject", "reduction-limit"))
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    result = generate(args.source, args.case)
    with args.output.open("xb") as output:
        output.write(result)
