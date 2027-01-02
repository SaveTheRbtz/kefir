# kefir

**K**ernel **E**nforcing **F**ormal **I**nference **R**ules: an independent
external proof checker for Lean 4.

kefir checks Lean developments without trusting Lean's own kernel, and aims to do
it with as little memory and as few instructions as possible. It reads
declarations exported by [lean4export](https://github.com/leanprover/lean4export)
(formats 3.1.0 and 3.2.0). It checks every type and proof and re-derives
inductive types and their recursors from the declarations.

## Zen 3 refresh

Ryzen 9 5900X · Windows · 80 GiB limit · PGO + fat LTO · `37c0613`

| Workload | Completed / tested | Check time (s) | Instructions (billions) | Peak RAM (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Arena | 517/517 | **16.1 ± 1.5** | 1,012.1 ± 7.6 | 7.33 |
| Navier–Stokes | 1/1 | **21.3 ± 10.3** | 948.8 ± 312.9 | 4.36 |
| [anthropics/formal-math](https://github.com/anthropics/formal-math/tree/6bb031d7ecd6f25331359cd20e5d4333f389da9b) | 10/10 | **19.1 ± 0.4** | 1,072.2 ± 0.8 | 6.39 |
| [Equational Theories](https://github.com/teorth/equational_theories/tree/c680a76783d26778c910823416cc40a48df7518d) | 1/1 | **16.5 ± 0.4** | 531.2 ± 1.6 | 4.13 |
| [LeanBio](https://github.com/fractastical/leanbio/tree/23c38ad2d4b9c46a6f1b0158faae973751545635) | 1/1 | **15.9 ± 0.6** | 773.2 ± 28.0 | 4.99 |
| [TensorLean (one kernel)](https://github.com/TensorLean/TensorLean/tree/f2feefa19b45451ba7fb922d698a29a62e069e53) | 1/1 | **11.6 ± 0.9** | 427.2 ± 3.1 | 4.34 |
| [Physlib](https://github.com/leanprover-community/physlib/tree/40ede53a10312581876a9ae88b357597a551e17a) | 1/1 | **10.8 ± 0.5** | 643.7 ± 8.0 | 4.89 |
| [TauCeti (two roots)](https://github.com/TauCetiProject/TauCeti/tree/16d634309de641b138e0d1edf56c20e1435d608a) | 1/1 | **10.3 ± 0.1** | 530.4 ± 2.1 | 3.24 |
| [Short GRH, compact](https://github.com/lsernau/grh-lean) | 1/1 | **10.3 ± 0.6** | 632.4 ± 14.2 | 4.54 |
| [Lean US Law (six roots)](https://github.com/lexifina/lean-us-law/tree/07d1dc154aefdea4e156a0fdb794ed8ac71d43cc) | 1/1 | **9.7 ± 0.5** | 734.4 ± 1.9 | 3.73 |
| [Short GRH, readable](https://github.com/lsernau/grh-lean) | 1/1 | **9.2 ± 1.9** | 542.7 ± 59.6 | 3.57 |
| [FormalChem](https://github.com/FormalChem/FormalChem/tree/c4c43db347098cefd11b967979adfee0a8a1f181) | 1/1 | **8.8 ± 0.1** | 452.8 ± 2.3 | 3.04 |
| [ThinMatMul](https://github.com/izulin/thinmatmul/tree/f0ff8b1c08585df3914ebe0dfd036a4f5131fe49) | 3/3 | **8.1 ± 0.2** | 556.4 ± 1.5 | 4.46 |
| [FloatLib](https://github.com/lean-dojo/FloatLib/tree/fdbbf09499c5693bbbdb49c3d3e32ec414521a89) | 1/1 | **7.7 ± 0.1** | 393.2 ± 3.7 | 5.84 |
| [DeepMind Formal Papers (two PaperLib roots)](https://github.com/google-deepmind/formal-papers/tree/8391c739c56881e15eedc60678b787bd7d558f9f) | 1/1 | **7.6 ± 0.2** | 395.9 ± 9.7 | 3.11 |
| [PFR](https://github.com/teorth/pfr/tree/8435cbc9043f6aab54d58573b3e816e6e184f916) | 2/2 | **6.67 ± 0.05** | 391.8 ± 1.6 | 3.49 |
| [Formalized Formal Logic](https://github.com/FormalizedFormalLogic/Foundation/tree/9a1b8963da1e9669ce60034a7fa761ea9593bc2c) | 3/3 | **3.8 ± 0.1** | 226.5 ± 4.2 | 3.45 |
| [Lean4Lean](https://github.com/digama0/lean4lean/tree/d0d21c1f65677ea6b6cbf302e3c5f4b5d55c1436) | 3/3 | **3.5 ± 0.1** | 199.6 ± 1.8 | 3.65 |

Times and instructions are totals per pass. ± gives the 95% confidence interval across repeated passes.
[Revisions, coverage and counters](scripts/bench/README.md#zen-3-comparison)

The [new measurements](scripts/bench/evidence/zen3-refresh.json) cover
four passes per row. We retrained PGO on the
[517-case Arena](https://github.com/leanprover/lean-kernel-arena/actions/runs/53223709733),
the [previous project exports](https://github.com/SaveTheRbtz/kefir/blob/37c06131003556d56aadef22e064ecf2d52e7a17/scripts/bench/windows/projects.csv),
TauCeti at [`5913d8b`](https://github.com/TauCetiProject/TauCeti/tree/5913d8b60a940c8c57897a33cf1351bfc45298aa),
formal-math, Navier–Stokes and both short GRH variants.
Timed project links identify the refreshed revisions. The
[96 GiB results](https://github.com/SaveTheRbtz/kefir/blob/ad1e822/README.md#zen-3-refresh)
are separate. Full Fermat and GRH are deferred. The earlier sweep
follows while the 80 GiB checks finish.

<!-- zen3:start -->
## Zen 3 benchmarks

Ryzen 9 5900X · Windows · 96 GiB limit · PGO + fat LTO · `8b66af3`

| Workload | Completed / tested | Check time (s) | Instructions (billions) | Peak RAM (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Arena | 514/514 | **15.5 ± 0.7** | 1,020.7 ± 5.7 | 7.00 |
| [Alpoge](https://github.com/AndrewVSutherland/alpoge-anon-claude) | 56/56 | **214.4** | 13,602.1 | 30.80 |
| Navier–Stokes | 1/1 | **20.0 ± 5.7** | 824.9 ± 126.7 | 4.15 |
| [anthropics/formal-math](https://github.com/anthropics/formal-math/tree/6bb031d7ecd6f25331359cd20e5d4333f389da9b) | 10/10 | **19.0 ± 0.6** | 1,073.3 ± 4.0 | 5.97 |
| [LeanBio](https://github.com/fractastical/leanbio/tree/23c38ad2d4b9c46a6f1b0158faae973751545635) | 1/1 | **16.3 ± 0.4** | 781.2 ± 14.6 | 4.99 |
| [Equational Theories](https://github.com/teorth/equational_theories/tree/c680a76783d26778c910823416cc40a48df7518d) | 1/1 | **16.3 ± 0.1** | 537.2 ± 0.7 | 3.96 |
| [TensorLean (one kernel)](https://github.com/TensorLean/TensorLean/tree/74f23480eb95d0f3575c20da34e2b0a222f44998) | 1/1 | **11.6 ± 0.2** | 435.9 ± 11.0 | 4.30 |
| [Physlib](https://github.com/leanprover-community/physlib/tree/4e76aaeaa484b64526fcd10b6ac9b8f347642c59) | 1/1 | **11.1 ± 0.3** | 656.6 ± 18.3 | 4.92 |
| [Short GRH, compact](https://github.com/lsernau/grh-lean) | 1/1 | **10.9 ± 1.4** | 653.0 ± 27.0 | 4.56 |
| [Short GRH, readable](https://github.com/lsernau/grh-lean) | 1/1 | **10.8 ± 0.1** | 590.0 ± 5.2 | 3.52 |
| [FormalChem](https://github.com/FormalChem/FormalChem/tree/1a355a93e469f271d230b3289f8fc8bc3443cdbe) | 1/1 | **9.6 ± 0.2** | 501.3 ± 5.5 | 3.02 |
| [Lean US Law (six roots)](https://github.com/lexifina/lean-us-law/tree/07d1dc154aefdea4e156a0fdb794ed8ac71d43cc) | 1/1 | **9.3 ± 0.4** | 735.2 ± 1.1 | 3.55 |
| [ThinMatMul](https://github.com/izulin/thinmatmul/tree/f0ff8b1c08585df3914ebe0dfd036a4f5131fe49) | 3/3 | **8.56 ± 0.05** | 569.4 ± 3.7 | 4.41 |
| [DeepMind Formal Papers (two PaperLib roots)](https://github.com/google-deepmind/formal-papers/tree/829bf655c57354b315b04986a4be2a6d4e7388a4) | 1/1 | **8.1 ± 0.1** | 406.9 ± 4.0 | 3.13 |
| [FloatLib](https://github.com/lean-dojo/FloatLib/tree/fdbbf09499c5693bbbdb49c3d3e32ec414521a89) | 1/1 | **7.7 ± 0.3** | 399.2 ± 12.5 | 6.14 |
| [PFR](https://github.com/teorth/pfr/tree/7849ee69585c43b67f166e11a00e6cb1a3c0bde5) | 2/2 | **7.0 ± 0.1** | 402.4 ± 1.6 | 3.52 |
| [Formalized Formal Logic](https://github.com/FormalizedFormalLogic/Foundation/tree/9a1b8963da1e9669ce60034a7fa761ea9593bc2c) | 3/3 | **3.7 ± 0.1** | 228.3 ± 1.9 | 3.44 |
| [Lean4Lean](https://github.com/digama0/lean4lean/tree/d0d21c1f65677ea6b6cbf302e3c5f4b5d55c1436) | 3/3 | **3.56 ± 0.04** | 202.6 ± 1.0 | 3.57 |

Times and instructions are totals per pass. ± gives the 95% confidence interval across repeated passes.
[Revisions, coverage and counters](scripts/bench/README.md#zen-3-comparison)
<!-- zen3:end -->

We trained PGO on Arena and all other rows except Alpoge. We timed
four passes per row and one for Alpoge. Times include dependencies.
[Coverage](scripts/bench/README.md#coverage) lists the project roots and the
new samples for [OpenAI/math](scripts/bench/windows/math-sample.csv)
and TauCeti. See [earlier results](scripts/bench/README.md#earlier-resource-declines)
for Fermat and full GRH.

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
- **Workers share a queue.** They claim proofs in source order and reuse
  their own evaluator graphs. Rayon can steal independent
  [argument checks](src/check/environment/kernel/dag/typing.rs). Stolen
  branches reopen the checked scope and evaluate binder types on demand.

## Build and run

The repository pins Rust 1.101.0 (LLVM 23.1.8) with rustup. The minimum
supported Rust version is 1.95.0.
The Linux and Windows CLI links mimalloc statically for all heap allocation
sizes. Install a C compiler on Linux or the Visual Studio C++ build tools
on Windows. Library callers choose their own global allocator.

Pass one or more lean4export NDJSON files, or set `IN` for Arena.

```sh
cargo build --release --locked
./target/release/kefir check path/to/export.ndjson
./target/release/kefir first.ndjson second.ndjson
IN=path/to/export.ndjson ./target/release/kefir
```

Filenames take precedence over `IN`. Use `--` before a filename starting
with a dash or named `check`. Each file gets an independent check. Kefir
writes one JSON report per line in argument order and returns the highest
exit code across the files.

For Lean Comparator, include this entry in the challenge configuration
with the absolute path to the executable.

```json
{ "external_kernels": { "kefir": ["/path/to/kefir", "check"] } }
```

Comparator appends the export path.

On Linux and 64-bit Windows, regular files and pipes use the same streaming
checker. By default it uses the CPUs available to the process. Concurrent
file checks in one process share a worker pool. `--proof-threads=N` limits
execution, including `1` for a single thread.

By default Kefir sets no memory cap. Use `--memory=N` to limit managed
storage per check in MiB (1,048,576 bytes). For example, `--memory=4096`
allows 4 GiB per file. Zero restores the default. Allow for concurrent
files, stacks and allocator overhead when choosing a limit.

All workers share the limit. Under pressure Kefir drops source indexes
before retiring idle graphs and can pause input. It retries unfinished
proofs together when space permits. A final isolated retry uses one graph
to avoid duplicating subproofs. Completed judgments stay verified.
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

Kefir does not elaborate Lean source or run tactics. The checker is available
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
