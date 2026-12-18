# kefir

**K**ernel **E**nforcing **F**ormal **I**nference **R**ules: an independent
external proof checker for Lean 4.

kefir checks Lean developments without trusting Lean's own kernel, and aims to do
it with as little memory and as few instructions as possible. It reads
declarations exported by [lean4export](https://github.com/leanprover/lean4export)
(format 3.1.0) and checks every type and proof itself, including inductive types
and their recursors, which it re-derives rather than taking from the export.

<!-- zen3:start -->
## Zen 3 benchmarks

Ryzen 9 5900X · Windows · PGO + fat LTO · Percent change from `1f97d53` in parentheses

| Workload | Wall time (s) | Instructions (T) | Peak RAM (GiB) | Median RAM (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Arena | **38.5** (−87%) | 1.765 (−52%) | 8.65 (+235%) | 4.91 (+233%) |
| Navier–Stokes | **31.5** (−91%) | 1.019 (−54%) | 8.06 (+233%) | 4.03 (+205%) |
| GRH | **1869.4** | 27.827 | 60.66 | 21.13 |
| [openai/math](https://github.com/openai/math/tree/0a7d702ba75db81ba09de7600adeefcd637588c1/lean) | **527.9** (−85%) | 0.074 (−49%) | 2.41 (+617%) | 0.42 (+233%) |

Both builds tested 186 of 456 OpenAI exports. For the 179 both accepted, time is the total. Instructions and RAM are per-export means.

<details>
<summary>Measured builds, coverage and 95% confidence intervals</summary>

| Workload | Build | Result | Runs | Wall time (s) | Instructions (T) | Peak RAM (GiB) | Median RAM (GiB) |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| Arena | `17db52a` | 278/278 | 4 | 38.5 ± 0.5 | 1.765 ± 0.020 | 8.65 ± 0.71 | 4.91 ± 0.18 |
| Navier–Stokes | `17db52a` | accept | 4 | 31.5 ± 0.6 | 1.019 ± 0.004 | 8.06 ± 0.06 | 4.03 ± 0.10 |
| GRH | `17db52a` | accept | 1 | 1869.4 | 27.827 | 60.66 | 21.13 |
| [openai/math](https://github.com/openai/math/tree/0a7d702ba75db81ba09de7600adeefcd637588c1/lean) | `0d6f6db` | 179/186 accepted by both | 1 | 527.9 | 0.074 | 2.41 | 0.42 |

OpenAI source builds cover 158/449 solution modules and 113/512 additional library roots.

Values are means ± 95% CI. One run has no interval. Percentages compare unrounded means. GRH runs only on the branch with a two-hour limit and 96 GiB. Other checks use 16 GiB.

[Method](scripts/bench/README.md#zen-3-comparison) · [Arena, NS and GRH](scripts/bench/evidence/zen3.json) · [OpenAI math](scripts/bench/evidence/zen3-math.json)

</details>
<!-- zen3:end -->

### More Lean proof repositories

Zen 3 totals cover only exports both builds accepted. [Paired results and 95% intervals](scripts/bench/README.md#paired-branch-measurements)
compare `17db52a` with `05b7a34`. We restored the
parent’s comparison code after the candidate slowed down compact GRH.

<!-- paired-math:start -->
**OpenAI math** · 132 of 456 configurations tested (27 published, 105 built from source).
Both builds accepted **131 of 132**, including ERH, abc and Schanuel.
Total time for those checks was **361.76 → 361.83 s** (one pass).
<!-- paired-math:end -->

| Repository | Contents | Prebuilt exports | Paired | Parent → candidate |
|---|---|---|---:|---:|
| [anthropics/formal-math](https://github.com/anthropics/formal-math) | Six Lean projects with [separate builds](scripts/bench/README.md#additional-lean-projects) | — | 4 of 10 | 7.86 → 7.77 s |
| [anthropics/fermats-last-theorem](https://github.com/anthropics/fermats-last-theorem) | 13 million lines of Lean | [MIT](https://math.mit.edu/~drew/flt/) | 1 of 1 | Both declined |
| [lsernau/grh-lean](https://github.com/lsernau/grh-lean) | Shorter GRH proofs, 300k and 76k lines of code | [MIT](https://math.mit.edu/~drew/shortgrh/) | 2 of 2 | 42.58 → 59.44 s |
| [AndrewVSutherland/alpoge-anon-claude](https://github.com/AndrewVSutherland/alpoge-anon-claude) | 41 statements across 15 projects, 14.6 million original lines | [MIT](https://math.mit.edu/~drew/alpoge-anon-claude/) | 56 of 56 | 139.15 → 138.34 s (6 passed) |

<details>
<summary>Experimental schedulers, evaluators and follow-up checks</summary>

Both builds reached the 16 GiB managed storage limit at the same
[Fermat declaration](scripts/bench/PERFORMANCE-PARALLEL.md#where-did-the-fermat-check-stop).

Three [experimental builds](scripts/bench/PERFORMANCE-PARALLEL.md#can-a-compact-lookup-finish-grh-without-slowing-arena)
accepted all 1,468,418 GRH declarations on Zen 3 in 1,563–1,887 s
(one run each). The unguarded prototype took **1,562.6 s**, 32.646 T
instructions and 59.93 GiB peak (20.66 GiB median). The compact lookup
slowed NS by 1.16% [0.36%, 1.96%] in eight paired runs.

In a [separate Zen 3 rerun](scripts/bench/PERFORMANCE-MEMO.md#did-the-arithmetic-change-transfer-to-zen-3),
`c19d32b` accepted all four OpenAI proofs that hit the work limit on
`0d6f6db`. Each took 6.66–6.90 s in a single pass.
A [follow-up on Zen 3](scripts/bench/PERFORMANCE-STUDIES.md#which-calculation-exhausted-the-path)
with `3cba826` and `9c3af26` checked all 50,662 declarations in
`LogspaceEquality` and 53,582 in `PlanarL1` at the original reduction limit.

The [experimental evaluator](scripts/bench/PERFORMANCE-CLOSURES.md#comparing-heads-in-registers)
at `a5ab9f0` matched Arena and accepted NS. In four pairs against `0d6f6db`
it took 45.13 ± 0.99 s on Arena and 35.73 ± 0.43 s on NS. It reduced
NS peak memory by 4.88% (95% CI 4.01–5.74%) but ran slower on both.
The standard worker remains the default.

The [first prototype’s GRH run](scripts/bench/evidence/closure-grh.json)
(`8eef04f`) timed out after one hour at 96 GiB.

</details>

![Mathlib: peak memory against instructions for every checker on the Lean Kernel Arena](images/kefir-pareto-mathlib-public-20261208-0014.png)

On the [Lean Kernel Arena](https://arena.lean-lang.org) results of 2026-12-08
(arena `7ef9802f`, kefir `9c69e55`), kefir has the lowest peak memory of any checker
on Mathlib, Navier–Stokes, CSLib, Cedar, Std and Init, and is on the
memory–instruction Pareto frontier for each of them. On con-leche, gruszka uses both
less memory and fewer instructions. On Reachability, lazylean uses less memory and
more instructions. kefir is not the fastest: on Mathlib, alien, nano-lean and gruszka
execute about 5.3×, 4.8× and 3.8× fewer instructions, with 9.9×, 4.6× and 1.7×
kefir's peak memory. Current standings are on the Arena.

![Memory–instruction Pareto frontiers for the seven library inputs and Reachability](images/kefir-pareto-eight-inputs-public-20261208-0014.png)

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

- **An evaluator does most of the work.** Instead of substituting arguments
  into terms, kefir evaluates a term together with an environment of values,
  unfolds a definition only when its value is needed, and reuses the result of
  evaluating the same term in the same environment. This evaluator only ever
  confirms; when it cannot finish, the declaration is re-checked by a separate
  substitution-based checker, which can also reject.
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
- **Input streams through.** Each declaration is checked as soon as its record
  is read, and the working storage for checking it is released afterwards.
  The export's text is never held whole; each decoded expression is kept as
  one compact 16-byte row for the rest of the run.

## Build and run

Input is lean4export NDJSON, format 3.1.0. Requires Rust 1.95.0 or newer. Under
rustup, `rust-toolchain.toml` selects 1.95.0, the version kefir is tested and measured
with; the JSON report's build identity records the compiler actually used. Then:

```sh
cargo build --release --locked
IN=path/to/export.ndjson ./target/release/kefir
```

The native file checker uses the number of CPUs available to the process for
parallel proof verification. `--proof-threads=N` sets a smaller team, and
`--proof-threads=1` selects serial checking. Each proof sees the declarations
available at its original position. A failure that needs a serial diagnostic
restarts at the original input offset. Small files and detailed reports use the
serial reader. In serial mode, the ordinary Linux file reader can pre-scan
files of at least 640 MiB to release proof rows. `--single-pass` uses the
streaming reader. The Rust file entry points are `Run::check_file`,
`Run::check_file_single_pass` and `Run::check_file_parallel`.

When one expensive declaration remains, the checker can use the same
worker budget to [divide checks within the proof](scripts/bench/PERFORMANCE-PARALLEL.md#can-one-scheduler-handle-both-arguments-and-binders).
It assigns arguments and bindings automatically. Every worker must succeed
before the team can certify the declaration.

For a build tuned to the machine it runs on, use
`RUSTFLAGS="-C target-cpu=native" cargo build --release --locked`.
The Lean Kernel Arena uses this target-native command for its native entry.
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
command trains the serial and parallel paths on the same generated inputs.
The parallel pass uses the CPUs available to the process.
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
| 0 | Accept: the complete supported input checked successfully |
| 1 | Reject: an implemented check established invalidity |
| 2 | Decline: support, policy or resource limits prevented accepting or rejecting |
| 3 | Input error or internal failure, distinguished by the report's diagnostic code |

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
