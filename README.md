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

Ryzen 9 5900X · Windows · PGO + fat LTO · `a2c696d`

| Workload | Completed / tested | Check time (s) | Instructions (billions) | Peak RAM (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Arena | 514/514 | **19.4 ± 0.6** | 1,073.4 ± 17.7 | 8.85 |
| [Alpoge](https://github.com/AndrewVSutherland/alpoge-anon-claude) | 55/56 | **481.6** | 13,546.1 | 13.77 |
| [openai/math](https://github.com/openai/math/tree/main/lean) | 29/29 | **103.4** | 3,240.1 | 6.73 |
| [anthropics/formal-math](https://github.com/anthropics/formal-math/tree/6bb031d7ecd6f25331359cd20e5d4333f389da9b) | 10/10 | **42.2 ± 0.8** | 1,210.4 ± 6.4 | 10.24 |
| Navier–Stokes | 1/1 | **25.3 ± 0.8** | 597.4 ± 14.4 | 12.99 |
| GRH | 0/1 (decline) | **—** | — | — |
| [Fermat’s Last Theorem](https://github.com/anthropics/fermats-last-theorem) | 0/1 (decline) | **—** | — | — |
| [Other Lean projects](https://github.com/lsernau/grh-lean) | 2/2 | **58.9 ± 15.9** | 1,160.7 ± 92.4 | 13.52 |

Time and instructions sum completed checks. ± gives the 95% confidence interval.
[Revisions, coverage and counters](scripts/bench/README.md#zen-3-comparison)
<!-- zen3:end -->

In a [96 GiB follow-up on Zen 3](scripts/bench/README.md#sharing-within-a-proof),
`e07ecb6` matched all 514 Arena results in **17.29 ± 0.20 s** and
accepted all 1,044,230 declarations of Fermat’s Last Theorem in **387 s**
and **452 s** across two runs.
[Navier–Stokes and SharpMordell](scripts/bench/README.md#runtime-memory-limits)
also passed at `19331a0`.

On Intel Linux `e07ecb6` matched all 514
[Arena results](https://github.com/leanprover/lean-kernel-arena/actions/runs/52196526819)
with **905.46 ± 0.64 billion user instructions** at 48 GiB (95% interval).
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
  in reject. Scheduling and cache reuse affect resource use. Near a limit,
  one run can finish while another declines.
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

- **One graph evaluator checks every judgment.** Declarations, generated
  inductive rules and quotient signatures use the same evaluator. It
  unfolds definitions on demand and can resume interrupted reductions,
  argument comparisons and application checks within a proof.
- **Binders preserve sharing.** In shallow scopes the graph identifies a
  variable by its type and its rank among binders of that type. An unrelated
  binder leaves the identities used by cached judgments intact. Deep scopes
  use absolute positions.
- **Proofs can compare equal without evaluating their bodies.** The checker
  first establishes that they prove the same proposition. For a computing
  eliminator it must also account for the argument that drives reduction.
- **Generated rules retain their exact syntax.** When the checker opens a
  family type, it reduces the outer head and preserves the syntax beneath
  it. A recursor must still match the generated rule.
- **Verified work carries over.** The checker recognizes repeated theorem
  statements and proofs. A worker can keep its graph if the actual storage
  fits the session cache limit and leaves room for another graph of that size.
- **Proofs start while input arrives.** Each proof sees only the declarations
  available at its original position. Acceptance waits for the end of input
  and every proof.
- **Workers share a pool.** Independent [argument checks](src/check/environment/kernel/dag/typing.rs)
  can split recursively while inferring a function's type. A stolen branch
  opens the checked scope, evaluates binder types on demand and can reuse
  [verified types and completed reductions](src/check/environment/kernel/dag/typing/frontier.rs)
  from that application.

## Build and run

Use Rust 1.95.0 or newer. The repository pins 1.95.0 for rustup users.
The Linux and Windows CLI links mimalloc statically for all heap allocation
sizes. Install a C compiler on Linux or the Visual Studio C++ build tools
on Windows. Library callers choose their own global allocator.

Pass a lean4export NDJSON file directly or set `IN` for Arena.

```sh
cargo build --release --locked
./target/release/kefir check path/to/export.ndjson
./target/release/kefir path/to/export.ndjson
IN=path/to/export.ndjson ./target/release/kefir
```

A filename takes precedence over `IN`. Use `--` before a filename starting
with a dash or named `check`. For Lean Comparator, include this entry in
the challenge configuration with the absolute path to the executable.

```json
{ "external_kernels": { "kefir": ["/path/to/kefir", "check"] } }
```

Comparator appends the export path. Only an accepted export exits with zero.

On Linux and 64-bit Windows, regular files and pipes use the same streaming
checker. By default it uses the CPUs available to the process. Concurrent
file checks in one process share a worker pool. `--proof-threads=N` limits
execution, including `1` for a single thread.

By default Kefir sets no memory cap. Use `--memory=N` to limit managed
storage per check in MiB (1,048,576 bytes). For example, `--memory=4096`
allows 4 GiB. Zero restores the default. Leave room for stacks, allocator
overhead and other processes when choosing a limit.

All workers share the limit. Under pressure Kefir releases
idle caches and can pause input. It retries unfinished proofs together
when space permits. Even a proof that needs the remaining memory to
itself can split independent work across CPUs. Completed judgments stay
verified and reading continues from the same input position.
[How memory limits and work charges are calculated](scripts/bench/README.md#accounting)

For library callers, `Run::check_file` rewinds regular files. `Run::check`
and `Run::check_file_parallel` read from the current position. Pipes always
start at the current position. Detailed declaration reports and platforms
without stable mappings use the same decoder and check in source order.

For a build tuned to the machine it runs on, use
`RUSTFLAGS="-C target-cpu=native" cargo build --release --locked`.
The ordinary build above remains the reference build.

For a profile-guided native build, the following command prepares its own
training exports. It needs Python 3.9 or newer and the Rust LLVM tools.
Run it from the repository root.

```sh
rustup component add llvm-tools-preview
scripts/pgo/build.sh --synthetic
IN=path/to/export.ndjson ./target/pgo/kefir
```

The generated workload exercises dependent functions, universe instantiation,
finite inductives and their recursors, proof comparison and rejection.
The build also checks [wide natural arithmetic](scripts/pgo/arithmetic.lean)
using a pinned export from upstream Kefir. Each input runs with one thread
and with all available CPUs. Profile merging gives the generated inputs
weight 10 and arithmetic weight 1.
To train on your own exports, pass their paths to
`scripts/pgo/build.sh`. The script builds for the current CPU and
writes the checker to `target/pgo/kefir` (under `CARGO_TARGET_DIR` when set).
`KEFIR_PGO_FEATURES` selects Cargo features for both build stages and defaults
to the standard feature set. To select a training axiom policy, pass the CLI's
`--axiom-policy=...` as the first argument.

Synthetic PGO builds default to fat LTO during training and final compilation.
`CARGO_PROFILE_RELEASE_LTO` applies to both stages.

The CLI reads the file named by `IN` and writes its JSON report to stdout.
It does not elaborate Lean source or run tactics. The same checker is available
in process through `Run::new(false).check(reader, writer)`. Use
`Run::with_memory(false, policy, memory_mb)` to set the same limit in Rust.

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

kefir runs on one thread under Node.js's WASI. It uses the same resource
limits as the native checker, but charges can differ because it checks
declarations in source order. To run it, install Node.js and the Rust
standard library for `wasm32-wasip1`.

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

The checker declines when it exhausts a resource budget.

- **Stack:** each native checking thread reserves a 2 GiB stack. This is address
  space, used only as deep recursion needs it. The evaluator tracks its own stack use and
  gives up an attempt before the end of the reservation.
- **Storage** is limited by `--memory` when specified. The report's
  `resource_profile` identifies the effective limit. Limits on input size,
  record size, nesting depth and charged work always apply.

Overflow checks stay enabled in release builds.

## License

Licensed under the Apache License, Version 2.0. See LICENSE. Third-party notices do not specify the license of kefir itself.
