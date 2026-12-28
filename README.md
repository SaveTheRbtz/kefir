# kefir

**K**ernel **E**nforcing **F**ormal **I**nference **R**ules: an independent
external proof checker for Lean 4.

kefir checks Lean developments without trusting Lean's own kernel, and aims to do
it with as little memory and as few instructions as possible. It reads
declarations exported by [lean4export](https://github.com/leanprover/lean4export)
(formats 3.1.0 and 3.2.0). It checks every type and proof and re-derives
inductive types and their recursors from the declarations.

<!-- zen3:start -->
## Zen 3 benchmarks

Ryzen 9 5900X · Windows · PGO + fat LTO · `5d6894e`

| Workload | Completed / tested | Check time (s) | Instructions (billions) | Peak RAM (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Arena | 514/514 | **25.1 ± 0.2** | 1,037.8 ± 0.5 | 5.14 |
| GRH | 1/1 | **1,665.0** | 23,292.8 | 49.93 |
| [Fermat’s Last Theorem](https://github.com/anthropics/fermats-last-theorem) | 1/1 | **797.2** | 11,927.0 | 13.88 |
| [Alpoge](https://github.com/AndrewVSutherland/alpoge-anon-claude) | 56/56 | **487.7** | 13,620.7 | 8.07 |
| [openai/math](https://github.com/openai/math/tree/0a7d702ba75db81ba09de7600adeefcd637588c1/lean) (`2da6d19`) | 136/137 | **372.2** | 8,962.2 | 8.09 |
| [anthropics/formal-math](https://github.com/anthropics/formal-math/tree/6bb031d7ecd6f25331359cd20e5d4333f389da9b) (`1b9a59a`) | 10/10 | **64.0 ± 0.2** | 1,306.5 ± 0.5 | 5.89 |
| Navier–Stokes | 1/1 | **19.4 ± 0.4** | 537.7 ± 7.0 | 8.42 |
| Other Lean projects | 2/2 | **28.9 ± 2.5** | 1,018.2 ± 101.7 | 7.53 |

Time and instructions sum completed checks. ± gives the 95% confidence interval.
[Revisions, coverage and counters](scripts/bench/README.md#zen-3-comparison)
<!-- zen3:end -->

On [Intel Linux](scripts/bench/README.md#current-arena-suite), `2535a1b`
matched all 514 results from the [December 27 Arena](https://github.com/leanprover/lean-kernel-arena/actions/runs/52179805855)
in **56.56 ± 1.46 s** over four fresh runs. Four separate runs averaged
**722.2292 ± 0.0004 billion user instructions**.
The [public leaderboard](https://arena.lean-lang.org/) measures upstream
Kefir on Arena’s own runners.

Acceptance is relative to the axioms the report lists. It does not establish that
a theorem states the intended claim or that its assumptions are justified.

## What it does differently

kefir checks the same type theory as Lean's kernel and aims to accept and
reject the same declarations. The differences are in what it trusts, what its
answers mean, and how it computes.

### What it trusts

- **Recursors are rebuilt, not read.** Lean's kernel generates an inductive
  type's recursor and computation rules itself; an export contains them as
  data. kefir generates them from the inductive declaration, then requires the
  exported recursor type, every computation rule, the parameter, index, motive
  and minor-premise counts and the K-like flag to match what it generated. A
  mismatch rejects: an export whose rule for `PUnit.unit` returns the wrong
  term is rejected even though every declaration in it is well typed.
- **Declarations must be closed.** A declaration type or body, inductive type
  or constructor type that contains a bound variable no binder binds, or a
  universe parameter the declaration does not list, is rejected. The first
  check reads a summary kefir records on every term as it builds it, so it
  costs one lookup per declaration; the second is one walk over the term.
- **Native arithmetic is earned.** Nat and String literals are computed
  natively only after the prelude definitions they stand for have been checked
  and found to have their expected form.
- **Native-computation axioms are refused by default.** Reaching an axiom
  with a `_native` name component ends the run in decline unless the run allows
  all declared axioms (see [Axiom policy](#axiom-policy)).

### What its answers mean

- **Decline is a verdict of its own.** An unsupported construct, an exhausted
  work or storage budget, or a computation kefir abandons ends in decline, never
  in reject. Budgets are charged the same way in every build, so a given input
  always gets the same verdict.
- **Rejections come from named rules.** Failing to show two terms equal proves
  nothing. kefir rejects only when a specific rule establishes a difference:
  two universes that compare unequal, a Sort against a function type, two
  distinct constructors, two different axioms or local variables in head
  position, a wrong exported recursor, a duplicate name. A comparison that
  fails in any other way declines.
- **Equalities are not chained.** Lean's kernel joins proven equalities into
  classes, so a = b and b = c answer a = c without a check. kefir compares a
  and c itself, because chaining makes an incomplete procedure's answers
  depend on the order of comparisons.

### How it computes

- **Proofs reuse calculations in a value graph.** In both serial and parallel
  checks, kefir stores a term with its environment, unfolds definitions on
  demand and reuses checked types and comparisons. If the graph cannot
  finish, the general checker checks the original proof. Only a completed
  check can authorize a declaration.
- **Variables under binders are reused.** In a shallow ordinary scope, the
  evaluator names a new variable by its type and the number of open binders
  of that same type. Adding a binder of another type preserves the identities
  used by cached judgments. Deeper or specialized scopes use absolute depths.
- **Proof arguments are not compared.** When two applications of the same
  function are compared, an argument whose type is a proposition is skipped,
  since any two proofs of a proposition are equal. Which arguments are proofs
  is read once from the function's type and cached.
- **Structures are split before they are reduced.** A recursor applied to a
  value of a single-constructor structure can fire on that value's projections
  without first reducing the value.
- **Hot definitions get derived rules.** When one definition has been unfolded
  32 times while checking a declaration, kefir derives rules from its body of
  the form "if these arguments are these constructors, the call is this field,
  this argument or this recursive call", and applies them instead of unfolding
  while they match. Nothing is keyed by name.
- **Work carries over between declarations.** Lean's kernel
  starts each declaration with empty caches. kefir keeps up to 20 MiB of
  evaluator state from one declaration to the next (512 MiB with the
  optional `large-graph-cache` feature), and recognizes a theorem
  whose statement and proof repeat one already checked.
- **Caches are small and forgetful.** Most caches are fixed-size tables of at
  most 2¹⁹ slots that overwrite on collision, so a large input pays memory only
  where kefir must remember exactly. Every cache states which results it holds
  and where they remain valid.
- **Proofs start while input arrives.** Each proof sees only the declarations
  available at its original position. Workers share the immutable input
  rows and keep their own temporary values. A failed check can retry one
  declaration. Acceptance waits for the end of input and every proof.

## Build and run

Input is lean4export NDJSON, version 3.1.0 or 3.2.0. Requires Rust 1.95.0 or newer. Under
rustup, `rust-toolchain.toml` selects 1.95.0, the version kefir is tested and measured
with; the JSON report's build identity records the compiler actually used. Then:

```sh
cargo build --release --locked
IN=path/to/export.ndjson ./target/release/kefir
```

On Linux and 64-bit Windows, regular files and pipes use the same streaming
checker. By default it uses the CPUs available to the process. Concurrent
file checks in one process share a worker pool. `--proof-threads=N` limits
execution, including `1` for a single thread. Work assignments and resource
allowances stay with each sequence of proofs when another thread takes over.

`Run::check_file` starts regular files at byte zero.
`Run::check_file_single_pass` and `Run::check_file_parallel` start at the
current position. Pipes always start at the current position. Detailed
declaration reports and targets without stable mappings check declarations
in order. On Linux, `--single-pass` also skips the optional pre-scan for
large regular files with detailed reports.

When one expensive declaration remains, the checker can use the same
worker budget to [divide checks within the proof](scripts/bench/PERFORMANCE-PARALLEL.md#can-one-scheduler-handle-both-arguments-and-binders).
It assigns arguments and bindings automatically. Every worker must succeed
before the team can certify the declaration.

For a build tuned to the machine it runs on, use
`RUSTFLAGS="-C target-cpu=native" cargo build --release --locked`.
The ordinary build above remains the reference build.

For a profile-guided native build, the following command generates its own
training exports. It needs Python 3.9 or newer and the Rust LLVM tools.
Run it from the repository root.

```sh
rustup component add llvm-tools-preview
KEFIR_PGO_FEATURES=short-graph-hash,large-graph-cache \
  scripts/pgo/build.sh --synthetic
IN=path/to/export.ndjson ./target/pgo/kefir --single-pass
```

The generated workload exercises dependent functions, universe instantiation,
finite inductives and their recursors, proof comparison and rejection. The
command trains the same checker with one thread and then with the CPUs
available to the process.
`KEFIR_PGO_PROOF_THREADS=N` limits its worker count, and `1` selects
serial-only training. To train on your own exports, pass their paths to
`scripts/pgo/build.sh`. The script builds for the current CPU and
writes the checker to `target/pgo/kefir` (under `CARGO_TARGET_DIR` when set).
`KEFIR_PGO_FEATURES` selects Cargo features for both build stages and defaults
to the standard feature set. To select a training axiom policy, pass the CLI's
`--axiom-policy=...` as the first argument.

Generated PGO builds use fat LTO during training and final compilation.
Set `CARGO_PROFILE_RELEASE_LTO` to choose another Cargo setting for both
stages. Across two paired full Arena runs on the i5-10210U, fat LTO retired
1.494% fewer instructions (95% CI 1.487–1.501% fewer). Wall time changed
by −0.93% (95% CI −2.65% to +0.81%).

The CLI reads the file named by `IN` and writes its JSON report to stdout.
It does not elaborate Lean source or run tactics. The same checker is available
in process through `Run::new(false).check(reader, writer)`.

| Exit | Outcome |
| --- | --- |
| 0 | The checker accepted the complete input |
| 1 | The checker rejected the input |
| 2 | The checker declined due to support, policy or resource limits |
| 3 | Input error or internal failure, distinguished by the report's diagnostic code |

For Arena runs, `--reject-malformed-literals` also returns exit 1 for
confirmed malformed string and byte array literals in complete 3.2 records
of at most 4 KiB. The JSON outcome stays `input_error`. The default exit
for these inputs is 3.

### Axiom policy

By default, kefir excludes axioms whose names contain an exact `_native`
component. To admit all declared axioms explicitly:

```sh
IN=path/to/export.ndjson ./target/release/kefir \
  --axiom-policy=allow-all-declared-axioms
```

Admitted axioms still have their types checked and appear in the acceptance
report, including `sorryAx`. This option does not verify native computations.
Keep the selected policy with the command or run configuration; the report alone
does not identify the policy.

### WebAssembly

kefir also builds for `wasm32-wasip1` and runs under Node.js's WASI on one thread.
It checks with the same code and charges the same resource budgets as the native
build, so its reports differ only in the build identity. It needs the target's
standard library and Node.js 24 (tested with 24.16):

```sh
rustup target add wasm32-wasip1
scripts/wasm/build.sh
node scripts/wasm/run-wasm.mjs target/wasm32-wasip1/release/kefir.wasm \
  path/to/export.ndjson --axiom-policy=allow-all-declared-axioms
```

The runner takes the export as an argument instead of `IN` and passes kefir's exit
code through. A trap, an engine-stack overflow or any other host failure exits 3,
never a verdict. The wasm build can address at most 4 GiB of memory. An input
that needs more ends with an internal failure (exit 3), never a verdict.

Build with the Cargo feature `cache-stats` and pass `--cache-stats` to the
checker to write per-cache hits, misses and capacity measurements to stderr.
The [Arena benchmark guide](scripts/bench/README.md#cache-efficiency) describes
how to aggregate these counters over an export corpus.

## Resource limits

Resource budgets are part of checking and are fixed in this release. Exhausting a budget
declines; it never accepts or rejects.

- **Stack:** each native checking thread reserves a 2 GiB stack. This is address
  space, used only as deep recursion needs it. The evaluator tracks its own stack use and
  gives up an attempt before the end of the reservation.
- **Storage:** up to 16 GiB of managed live storage, plus fixed limits on input size,
  record size, nesting depth and charged work.

Overflow checks stay enabled in release builds.

## License

Licensed under the Apache License, Version 2.0. See LICENSE. Third-party notices do not specify the license of kefir itself.
