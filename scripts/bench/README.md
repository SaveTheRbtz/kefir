# Benchmarking Kefir

Use [Arena](#current-arena-suite) to check a build,
[Proofiler](#proof-timelines) to explain where time went and
[paired runs](#timing-variation) to measure a change. The
[performance guide](PERFORMANCE.md) covers experiment design and deciding
when the evidence supports a speedup.

## Current Arena suite

The [pinned publication](https://github.com/leanprover/lean-kernel-arena/actions/runs/52196526819)
has 514 exports. [The reference](evidence/arena-514.json) contains the input
hashes, exit statuses and upstream Kefir reports. A matching run accepts 273,
rejects 225 and reports 16 malformed inputs. Both kinds of negative case
must exit with status 1.

To reproduce the suite, check out [Lean Kernel Arena at
`e8b02c1f`](https://github.com/leanprover/lean-kernel-arena/tree/e8b02c1f3f76e789d8c0d0f0fde427a822c5d1a7)
next to Kefir. Follow its prerequisites and run `uv run lka.py build-test --cache`
there. The commands below use `target/arena-514/exports` for the resulting
NDJSON tree. From the Kefir checkout, run

```sh
mkdir -p target/arena-514
if [ ! -e target/arena-514/exports ]; then
  ln -s "$PWD/../lean-kernel-arena/_build/tests" target/arena-514/exports
fi
rustup component add llvm-tools-preview
CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 scripts/pgo/build.sh --synthetic
python3 -B scripts/bench/arena.py --checker target/pgo/kefir \
  --exports target/arena-514/exports --allow-accounting-changes --output target/wall.json
```

Add `--case std` to focus on one input. The runner validates the publication
before selecting cases and hashes the selected files outside the timer.
The runner passes all selected exports to one process. The timer includes
startup, I/O, proof checks, reporting and exit. Each report is checked in
argument order. Counters and wall time cover the entire invocation.
Use `--jobs=N` for an isolated process per file with up to N running at
once. PID tracing also uses isolated processes.

`--allow-accounting-changes` permits known resource profile transitions.
The runner records differences in charged work and peak managed capacity.
It still checks the exit, verdict, diagnostic, location, input length and
record count. Inspect ledger differences whenever changing the execution order.

### Intel Linux

On an i5-10210U with eight logical CPUs, all eight runs of `a2c696d` matched
all 514 expected reports and exits. The local accounting ledger for each
export was identical across runs. The four unwrapped runs took 73.34 ± 5.91 s
and 523.73 ± 8.70 CPU-seconds. Other activity accounted for approximately
21.75 ± 10.92 CPU-seconds per run. Treat this as a shared-host measurement.
The four separate counter runs retired 900.08 ± 0.04 billion user instructions.
These 95% intervals describe one native PGO and fat LTO binary.

[Individual runs](evidence/arena-514-intel-runs.csv) ·
[Per-export ledgers and counters](evidence/arena-514-intel-exports.csv)

Use a separate run for hardware counters. Check `minimum_coverage_percent`
and keep the raw JSON for each observation. `instructions:u` counts user-space
instructions. Use `instructions` for both user and kernel execution when
the host permits it.

```sh
python3 -B scripts/bench/arena.py --checker target/pgo/kefir \
  --exports target/arena-514/exports --allow-accounting-changes \
  --events instructions:u --output target/instructions.json
python3 -B scripts/bench/variation.py --run target/instructions.json --clocks
```

### Accounting

The [Arena runner](https://github.com/leanprover/lean-kernel-arena/blob/master/lka.py)
classifies a checker by exit status. Kefir measures work performed and
simultaneous managed capacity. Charging revision 31 reserves only new rows
when extending a mapping. Vector replacements charge for copying and keep
both allocations charged until the move succeeds. Large mapped graph
columns grow with at most 2 MiB of spare capacity each. Charging revision 32
starts the reader at 64 KiB. Each full logical chunk can double the
buffer up to 1 MiB when the new size fits within 1/256 of the input's
memory budget. Growth charges cover copying and initialization. The
decoder still retains at most 64 KiB of returned scratch.

Compare verdicts, assumptions, input progress and diagnostics across runs.
Keep `work_charged` and `peak_live_capacity_bytes` as measurements. Thread
placement, cache reuse and overlapping allocations can change both. Near a
resource limit a run can decline where another finishes.

The Intel runner passes `--memory=49152` (48 GiB). The Zen 3 runner passes
`--memory=98304` (96 GiB) on every workload. Both check the returned
`resource_profile`. The build identity stays fixed when the limit changes.
The CLI defaults to no managed storage cap, as does `--memory=0`.

The reported peak includes all outstanding
reservations, including the reader’s spare of up to one input buffer. A graph
released before the input grows contributes only while it is live. Resident
memory also depends on which pages are touched and on unmanaged allocations.

The reader and workers reclaim one source index at a time from idle graphs,
retrying the reservation after each release. Graph identities and verified
types survive. If necessary they retire whole idle graphs. Only the reader
waits for active workers. It can pause input and release its own caches.

The same workers retry unfinished proofs before the earliest failure.
The completion byte records a rounded estimate of the storage requested
at refusal. The scheduler admits the oldest gap first and fills available
space with other gaps. The shared budget checks every reservation.
Only a final isolated attempt disables recursive forks, so private branches
cannot duplicate the working set again. Verified proofs never run again.

All attempts count toward the work limit. Workers post work in blocks of
4,096 units or on larger charges. Joins include partial blocks.
A shared limit reports `resource.concurrent` with progress from just before
the current parallel interval. A proof that still cannot fit alone reports
`resource.storage` at its declaration.

## Arena virtual time and elapsed time

The [Lean Kernel Arena](https://arena.lean-lang.org/) ranks checkers by
[correctness, then instructions for an accepted Mathlib run](https://github.com/leanprover/lean-kernel-arena/blob/96ff7e274fc78b1f2c6947fc8475daf36b5915d4/lka.py#L2773-L2793).
Its [runner](https://github.com/leanprover/lean-kernel-arena/blob/96ff7e274fc78b1f2c6947fc8475daf36b5915d4/lka.py#L494-L515)
counts instructions across threads. The report converts each test at
[six billion instructions per virtual CPU-second](https://github.com/leanprover/lean-kernel-arena/blob/96ff7e274fc78b1f2c6947fc8475daf36b5915d4/lka.py#L2732-L2754).
With no instruction count, Arena can [display measured CPU time](https://github.com/leanprover/lean-kernel-arena/blob/96ff7e274fc78b1f2c6947fc8475daf36b5915d4/lka.py#L2360-L2366).
Kefir leaves the virtual clock blank in that case.

Two workers retiring 30 billion instructions each in five seconds use
ten virtual seconds. Only five seconds elapse. When two exports overlap,
sum their instructions and measure elapsed time across the entire suite.

## Confirm production wall time

For an unwrapped timing, run the optimized binary with the first Arena
command above. Omit perf, internal diagnostics and memory sampling. Record
host load alongside every observation. Keep runs on a quiet machine
separate from controlled contention.

[acceptance.py](acceptance.py) builds each revision with its own synthetic
PGO training run. Give it two clean checkouts. For a confirmation that
includes build variation, balance order within each load condition and
repeat independently. The following example runs each image once per
condition for each of four build pairs.

```sh
set -eu
runner=scripts/bench/acceptance.py
out=target/confirmation
for n in 1 2 3 4; do
  build_order=
  run_order=
  conditions="idle contention"
  case "$n" in 3|4) build_order=--candidate-first ;; esac
  case "$n" in 2|3) run_order=--candidate-first ;; esac
  case "$n" in 2|4) conditions="contention idle" ;; esac
  python3 "$runner" build --baseline ../kefir-base --candidate . \
    --output "$out/build$n" $build_order
  for load in $conditions; do
    python3 "$runner" measure --builds "$out/build$n" --population "$load" \
      --exports target/arena-514/exports --results scripts/bench/evidence/arena-514.json \
      --pairs 1 --max-other-cpus 0.2 $run_order \
      --output "$out/$load$n.json"
  done
done
for load in idle contention; do
  python3 "$runner" report "$out/$load"[1234].json
done
```

## Timing variation

For an initial screen, alternate the order of two fixed images. Use a
fixed pair count and select it before inspecting any differences.

```sh
python3 -B scripts/bench/arena.py --baseline target/before/kefir --checker target/after/kefir \
  --exports target/arena-514/exports --allow-accounting-changes \
  --case init --pairs 4 --events instructions:u --output target/paired-init.json
python3 -B scripts/bench/variation.py --batch target/paired-init.json
```

Remove `--case init` for the full comparison. For per-export diagnostics
such as `suite.event_changes` and `suite.case_reversals`, also set `--jobs`.
Report the interval on the paired change. Fixed-image repeats estimate
execution noise. Independently trained pairs measure build variation too.

## Cache efficiency

Build with the `cache-stats` Cargo feature and pass `--cache-stats` when running
the checker. The CLI writes one JSON line to stderr after the checker threads
join. The feature collects counters on every check. The flag requests their
output. The default build compiles out the probes. Stdout retains the usual
verdict, diagnostics, and resource ledger.

```sh
cargo build --release --features cache-stats
IN=export.ndjson target/release/kefir --cache-stats 2> cache.json
```

Use `managed_storage.peak_bytes` for the largest individual check's managed
reservations, including brief overlaps and the reader's spare. Concurrent
files have separate budgets. In `managed_storage` and
`work_charges`, hits count successful local operations and misses count
successful updates to the shared counter. Storage counts nonzero reservations
only. Work includes partial blocks posted during joins. Graph evictions count
released caches. `scheduler.storage_retries` counts additional attempts.
`scheduler.storage_isolated` counts final attempts that run alone with
one graph. Earlier attempts can split proof premises across workers.

## Proof timelines

Record with [timeline.py](timeline.py). View and compare recordings with
[Kefir Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler#readme).
Its repository contains the viewer, trace readers, symbolization, tests and an
illustrated guide. Install it beside the Kefir checkout once to use the commands
below. From Kefir’s root, run

```sh
git clone https://github.com/SaveTheRbtz/kefir-proofiler.git ../kefir-proofiler
```

If you keep it elsewhere, set `KEFIR_PROOFILER` to the directory containing
`proofiler.py`. Only `render` and `compare` invoke Proofiler. Recording a run and
opening an existing HTML timeline work without a separate checkout.

### Linux

```sh
python3 -B scripts/bench/timeline.py record target/proof-before \
  --checker target/pgo/kefir --exports target/arena-514/exports \
  --allow-accounting-changes
python3 -B scripts/bench/timeline.py render target/proof-before
```

Look for shortfalls in the **Global gap** track. Amber indicates ready
threads waiting to run. Red denotes capacity with no recorded runnable
checker work. Examine the reader and final worker over those intervals.
Keep raw traces local because they can contain paths and addresses.

### Scheduler observations

Use the cache profiler to inspect publication, graph reuse and storage
refusals. Use a separate uninstrumented build for timing.

```sh
cargo build --locked --release --features cache-stats --bin kefir
python3 -B scripts/bench/timeline.py record target/proof-schedule \
  --checker target/release/kefir --exports target/arena-514/exports \
  --case reachability --cache-stats --allow-accounting-changes
python3 -B scripts/bench/timeline.py render target/proof-schedule
```

In [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler#is-one-proof-holding-up-the-queue),
open **Proof scheduler**. Use **Inspect final** to see which threads were
running after the last publication. The interval ends at the last worker
judgment, before process exit. Missing endpoints give no interval.

In the process’s `scheduler` entry, `snapshots` counts publications and
`consumed` counts those used by at least one task. `tasks` counts consumer
activations, including those that find an empty queue. Compare `judgments` with `retained_graph`
misses to spot cold starts. Reader intervals count outermost proof tasks
during admission, inline checking and pool drain.

Refusals record the amount requested from the shared pool, the balance at
the failed reservation and local spare credit. Storage uses bytes and work
uses charged units. A retry can still succeed. These counters merge at task
boundaries.

On Linux hosts exposing the perf `cpu/mem-loads/` event, a cache profile
also samples load data sources unless you request a different hardware
event. Proofiler joins samples to column, view, slot and budget allocations
by PID, address and lifetime. HITM samples indicate modified lines in
another cache. They cannot distinguish necessary sharing from false sharing.
Keep `arena.json` and `perf.data` private. They contain raw addresses.

### Windows

Compile a separate diagnostic collector in an x64 developer prompt with ETW and instruction counters available. The collector shares the [Windows measurement code](windows/instructions.cpp) and adds dispatch events, thread wakeups and processor topology only to this build. Run the short diagnostic with the same optimized checker. Supply the paths of a checker and a selected input in `CHECKER` and `PROOF`.

```bat
cl /nologo /O2 /std:c++17 /EHsc /DKEFIR_TIMELINE /Fe:timeline.exe scripts\bench\windows\instructions.cpp advapi32.lib ole32.lib
py -3 -B scripts\bench\timeline.py record-windows target\proof-win --collector timeline.exe --checker "%CHECKER%" --input "%PROOF%" --expected accept
py -3 -B scripts\bench\timeline.py render target\proof-win
```

This checks a stream with all declared axioms allowed. The collector checks for lost events and caps event payload at 128 MiB before writing only the target's records. Its additional storage makes it suitable for a focused reproduction. Keep the ordinary collector for multi-hour runs. The platform checks and instruction counter selection are those of the [Zen 3 comparison](#zen-3-comparison).

## Zen 3 comparison

The sweep uses `8b66af3`. We retrained PGO on all 514 Arena inputs,
the twelve projects below, formal-math, Navier–Stokes and both short GRH
variants. This includes every workload that took at most 30 seconds in
the [previous table](https://github.com/SaveTheRbtz/kefir/blob/8b66af3/README.md#zen-3-benchmarks).
Alpoge took 274 seconds and stayed out of training. The same inputs occur
in training and timing, so changes from previous sweeps can reflect both
the profile and the implementation. Only the final executable was timed.

The [training procedure](#reproducing-the-measurements) combines 17
workload profiles and six synthetic profiles. The build receipt includes
hashes for the inputs, merged profile and executable.

The [measurements](evidence/zen3.json) use one Windows x64 binary on a
Ryzen 9 5900X with 24 logical CPUs. We trained PGO with Rust 1.101.0 for
MSVC (LLVM 23.1.8), `znver3`, O3, one codegen unit, fat LTO and static
mimalloc. Every check had one hour and 96 GiB (`--memory=98304`).

Each pass starts one checker process with all exports for the project.
The one-hour timeout covers the invocation. Each input has its own managed
memory limit. For Arena, success means agreement with the reference,
including rejections. Each row uses the same inputs throughout. Repeated
observations show the mean and a two-sided 95% Student interval. A single
observation has no interval.

Navier–Stokes checked the same 747,561 declarations and reported the same
assumptions in 18.80, 21.30, 15.68 and 24.06 seconds. Retired instructions
ranged from 763 to 933 billion. This variation makes a precise timing
comparison unreliable.

ETW counts instructions by PID and process lifetime. Lost events, gaps
and incomplete coverage invalidate a count. Peak RAM is the largest
process working set high-water mark across passes. The
[earlier multi-process table](https://github.com/SaveTheRbtz/kefir/blob/95797f2/README.md#zen-3-benchmarks)
used separate processes for each export. Its Arena peaks summed working
sets sampled every 50 ms. Other projects reported the largest individual
peak. The two schedules can give different times and memory use for
multi-export projects.

### Paired checks on identical inputs

The [control runs](evidence/zen3-paired.csv) compare the previous release
(A, `8b66af3`) with the refreshed release (B, `37c0613`), each with its own
PGO profile. Both checked the same original 514 Arena inputs and the same
Equational Theories export. We alternated the order in four pairs (AB,
BA, BA, AB). Times are arithmetic means. Changes use paired log ratios
with two-sided 95% Student intervals.

| Workload | A (s) | B (s) | Elapsed change | Instructions change |
| --- | ---: | ---: | ---: | ---: |
| Arena, 514 inputs | 15.73 | 15.70 | −0.15% [−2.06%, +1.80%] | +0.30% [−1.27%, +1.89%] |
| Equational Theories | 16.12 | 16.09 | −0.20% [−1.11%, +0.73%] | −1.15% [−1.89%, −0.40%] |

Neither interval for elapsed time resolves a difference. On Equational
Theories, other processes averaged 0.35 busy CPUs for both builds during
the paired checks. They used 1.36–1.60 CPUs during the four refresh passes.
The controls are separate from the README totals.

### Worker scheduling and graph retention

Workers now pull regular files from the pending batch as they finish checking.
Reports stay in input order. Blocking streams keep their external readers.
The next change divided the 1 GiB allowance for parked graphs by the number
of workers in the checker pool. Active proofs keep their existing memory limit.

| Revision | Wall (s) | CPU (s) | Mean peak RAM (GiB) | Instructions (billions) |
| --- | ---: | ---: | ---: | ---: |
| `681e25f` baseline | 23.99 ± 1.22 | 439.28 ± 7.49 | 23.90 ± 4.11 | 1,153.77 ± 16.34 |
| `1269229` worker pull | 20.89 ± 0.63 | 442.07 ± 9.74 | 23.35 ± 2.37 | 1,146.33 ± 22.93 |
| `7aab257` plus divided allowance | 18.26 ± 0.49 | 382.16 ± 4.53 | 7.82 ± 0.07 | 1,268.66 ± 39.04 |

Each [Zen 3 pass](evidence/arena-workers.csv) ran all 514 pinned Arena inputs
in one fresh process with 24 logical CPUs and the build settings above.
All reports matched (273 accepted, 225 rejected, 16 input errors).
Six blocks used all six orders of the three fixed PGO binaries.
The uninstrumented passes (`bare`) measured launch through output collection,
excluding input validation and report comparison. Peak RAM here averages the
six process high-water marks. Three separate blocks (`ins`) measured ETW
instructions. Intervals are two-sided 95% Student intervals across blocks.
Other processes used 0.55–1.10 CPUs on average during individual timed passes.

Together the changes reduced elapsed time by 23.8% (95% interval 18.9–28.4%)
and peak working set by 66.9% (60.3–72.4%). Recomputing discarded results
cost 10.0% more instructions (5.5–14.6%). These comparisons use paired log
ratios. Two Intel counter blocks (`perf`) also showed more instructions and
less memory. Their elapsed times varied too much to infer a speedup.

Two separate [scheduler traces](evidence/arena-occupancy.csv) from
[kefir-proofiler](https://github.com/SaveTheRbtz/kefir-proofiler) show where
capacity went unused. In each interval, running and ready threads fill up
to 24 slots. Empty slots fell from 122.8 to 42.5 CPU-seconds across the pass.
Time with fewer than two runnable threads fell from 4.06 to 0.32 s. The
newer trace still averaged only 14.2, 11.6 and 9.5 busy CPUs in its first
three seconds. Even perfect utilization at 382 CPU-seconds would take 15.9 s.

### Coverage

The [project pins](windows/projects.csv) fix the repository revisions and
uncompressed export hashes. Each export includes its transitive dependencies.
The counts in the table refer to exports. For Arena they count reports
matching the reference, including 225 rejections and 16 input errors.
The checker allows declared axioms, including `sorryAx` where present.

| Project | Measured scope | What it exercises |
| --- | --- | --- |
| Lean US Law | Six federal-law roots listed below | Streaming, names and declaration throughput |
| TensorLean | One FlashAttention backward kernel | Generated safety, termination, functional and numerical certificates |
| FloatLib | 27 roots including examples | Floating-point arithmetic reduction |
| Formalized Formal Logic | `Foundation`, `Zoo.Arithmetic`, `Zoo.ProvabilityLogic` | Binders, substitution and inductives |
| Physlib | `Physlib`, `PhyslibAlpha`, `QuantumInfo` | Large mathematical dependencies |
| Equational Theories | Five roots including generated laws | Repeated structures and memoization |
| Lean4Lean | Three compatible import groups | Kernel metatheory and dependent types |
| ThinMatMul | `ThinMatmul`, `ProofAudit`, `SectionThree` | Algorithmic proofs and separate dependencies |
| FormalChem | `FormalChem` | Scientific formalization |
| LeanBio | 13 roots across LeanBio, Delphi, DarwinLaws and ThompsonLaws | Scientific assumptions |
| PFR | `PFR` and `PFRPalomar.Solution`, plus `PFRPalomar.Challenge` separately | Independent statement and solution checking |
| DeepMind Formal Papers | Two PaperLib roots listed below | Declared axioms and cross-library imports |

Three rows measure selected parts of a repository.

- Lean US Law covers `UsLaw.Kernel.Fault`, `UsLaw.Kernel.Norm`,
  `UsLaw.Const.Text`, `UsLaw.Usc.T1`, `UsLaw.Stat.C119` and `UsLaw.Pres`.
- TensorLean uses `FA2.flash_bwd_convert_dq_kernel.sm90_0a3cf1ea0b.Goal`
  from its [pinned proofs submodule](https://github.com/TensorLean/TensorLean.proof/tree/948dc9e985b96bd908e6a716c627393b2a728504).
- DeepMind Formal Papers combines `PaperLib.KnotTheory.PDCode.TaitGraph.Invariance`
  with `PaperLib.Topology.Category.InverseLimit`. The former declares a
  megatheorem and the latter imports TauCeti and Mathlib.

We also checked these three exports with one worker on Linux and an 18 GiB
limit per input. Each Windows pass matched the Linux declaration counts
and axiom lists. Lean US Law reported 157,851 declarations and four assumed
axioms. TensorLean reported 418,310 and seven, including `Lean.trustCompiler`.
PaperLib reported 530,476 and five, including the private axiom for
`cwrPair_eq_of_reidemeisterEquiv`. All three listed `sorryAx`. These are
declarations in the exports. A listing alone does not establish that a
particular proof uses the axiom.

Separate exports avoid conflicting declarations in Lean4Lean and duplicate
`main` definitions in Foundation. For Equational Theories we removed the
UTF-8 byte order mark from `Generated/Z3GenNonImp.lean` in the build copy
so Lean could parse it. Alpoge comprises 56
[published solution exports](windows/mit-solutions.csv), including SharpMordell.

The [OpenAI/math catalog](windows/jobs.csv) at
[`a2bbc6f`](https://github.com/openai/math/tree/a2bbc6fd79ca59f967fa6599169d1e688ca75185/lean)
maps 505 configurations to 497 solution modules. Together with
[3,031 additional roots](windows/library-roots.txt) they reach 349,578
tracked proof modules. Lake generates five further imports during
[PlaneColoring builds](https://github.com/openai/math/blob/a2bbc6fd79ca59f967fa6599169d1e688ca75185/lean/scripts/plane-coloring/README.md).
Use the upstream Unix build for those certificates. The
[published subset](windows/published.json) omits ten solutions whose
sources or imports changed since the previous pin.

The [OpenAI/math benchmark sample](windows/math-sample.csv) groups 85 roots
into 20 exports. They reach 8,782 local modules, including 45 of the 497
solution modules. Export each group together in file order. The sample
retains 19 exports whose source closures and dependency versions stayed
the same and adds `NavierStokesViscosityPreparation`.

[TauCeti](https://github.com/TauCetiProject/TauCeti/tree/16d634309de641b138e0d1edf56c20e1435d608a)
has 112,810 tracked library modules and 22,429 roots with no local importers.
The benchmark sample combines `TauCeti.Algebra.Star.Jordan.Matrix` and
`TauCeti.KnotTheory.TorusKnot` in one export covering 1,615 local modules.

### Earlier resource declines

GRH, Fermat and Alpoge's `02-SharpMordellConjectureProved` completed on
[the previous release](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/README.md#zen-3-benchmarks).
All three returned `resource.concurrent` on `a2c696d` after reading their inputs.
Their working sets peaked at 78.38, 14.65 and 13.81 GiB respectively. The
[accounting rules](#accounting) distinguish these measurements from managed
capacity. The old Alpoge total covered 55 successful checks. A repository with
no completed checks has no timing or instruction total.

Separate Windows runs with cache counters and allocation logging found
the following refusals while reconstructing proof lanes. The job index
is zero-based. Each observation is from one diagnostic run.

| Input | Lanes retained | Job index | Requested bytes | Available bytes |
| --- | ---: | ---: | ---: | ---: |
| Fermat | 0/24 | 739,057 | 2,652,897,280 | 1,580,180,712 |
| SharpMordell | 23/24 | 197,004 | 5,337,251,840 | 3,630,156,141 |

Both requests matched consecutive doublings of the
[source evaluation cache at that revision](https://github.com/SaveTheRbtz/kefir/blob/a2c696d/src/check/environment/kernel/table.rs).
Intel diagnostics using 24 logical lanes confirmed the allocation site
for both inputs. Each request included space for replacing existing entries.

The [GRH process samples](evidence/zen3-grh.csv) show 10.58 active CPUs
on average until the read counter reached the input length, 1.55 afterward
and 1.00 over the final 28 minutes. The CSV aggregates one-second observations
in minute intervals from the end, splitting at the read boundary. Time starts
at the first sample. These observations establish a long serial tail.
They cannot identify which proof or allocation caused it.

### Runtime memory limits

The [Zen 3 runs](evidence/runtime-memory.csv) used one native PGO and
fat LTO binary with static mimalloc and `--memory=98304`. Its checker
source matches `19331a0`. The CSV identifies the staged source and executable
before the test and documentation updates. This focused check covers four
workloads from the [repository sweep](../../README.md#zen-3-benchmarks).

| Workload | Time (s) | Instructions (billions) | Peak RAM (GiB) | Median RAM (GiB) | Active CPUs of 24 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Arena | 17.24 ± 0.45 | 1,062.44 ± 14.41 | 8.96 ± 0.25 | 5.19 ± 0.39 | 17.05 ± 0.50 |
| Fermat | 424.55 | 20,645.01 | 66.68 | 29.61 | 11.85 |
| Navier–Stokes | 15.11 ± 0.25 | 553.73 ± 0.55 | 12.95 ± 0.03 | 6.28 ± 0.14 | 9.57 ± 0.48 |
| SharpMordell | 7.81 ± 0.20 | 372.74 ± 0.02 | 10.33 ± 0.10 | 4.89 ± 0.15 | 10.79 ± 0.25 |

Intervals are 95% Student intervals across three runs. Fermat ran once.
Active CPUs equal process CPU time divided by elapsed time. All 514 Arena
cases matched. Fermat accepted all 1,044,230 declarations. The reader
reached the end at 61 seconds, but the last 108 seconds averaged just
one active CPU. The run establishes completion, with limited parallelism
at the end.

A separate 16 GiB Fermat diagnostic stopped after two memory pauses.
The scheduler retried seven unfinished judgments together at the first
pause and four together at the second. All eleven finished without an
isolated retry. This partial check has no final verdict.

On Intel Linux we compared a fixed 48 GiB build with `--memory=49152`.
Both builds matched the 514 outcomes, exits and work charges in each of
two runs with full user instruction counter coverage. Mathlib went from
416.77 ± 0.03 to 417.24 ± 0.05 billion instructions and Arena from
907.13 ± 0.03 to 908.22 ± 0.04 billion (+0.12%). The 95% intervals
cover repeated executions. Independent PGO training and code layout may
contribute to the difference.

We retained the existing lane assignment. Choosing between two lanes by
outstanding work missed a required proof split in the heavy-lane test.
The experimental build matched the Arena verdicts but used 973.11 and
995.76 billion instructions in two runs.

### Sharing within a proof

Workers [claim one declaration at a time](../../src/check/environment/frozen/pipeline.rs).
The [checker](../../src/check/environment/kernel/dag/typing.rs) can offer an
independent argument to Rayon as soon as it knows its domain. It keeps
the newer expression local so a stolen earlier premise can release its
graph while the parent continues. Linear chains stay intact.
An unstolen argument uses the same graph. A thief borrows the immutable
input and releases its private graph before returning the verdict.

The checker first reuses exact judgments in its graph. When nested branches
can encounter the same premise, their enclosing join assigns it once per
term, checked prefix and argument position in the same lexical scope.
Equal domains in one graph can share a position. An assignment only records
who owes the check. The parent records success with its own IDs after the
entire join succeeds. Changing binders or needing a dependent result ends
that sharing scope.

[Production runs](evidence/recursive-proofs.csv) matched all 514 Arena
outcomes. Each revision used its own native PGO and fat LTO build.
The 95% Student intervals below cover four executions per binary. Intel
ran with eight logical CPUs and 48 GiB under varying load. Zen 3 used
24 logical CPUs and 96 GiB.

| Arena | Intel user instructions (billions) | Zen 3 instructions (billions) | Zen 3 time (s) |
| --- | ---: | ---: | ---: |
| Local reuse (`b693ce5`) | 905.86 ± 1.03 | 1,081.16 ± 5.28 | 17.30 ± 0.24 |
| Cross-worker reuse (`e07ecb6`) | 905.46 ± 0.64 | 1,080.79 ± 3.39 | 17.29 ± 0.20 |

The Arena difference was within run-to-run variation. We repeated the
[import experiment](evidence/graph-reuse.csv) on Intel at `45ed57c` with
lazy inherited binders. Each [stolen branch](evidence/paired-branches.csv)
ran twice in fresh graphs, with nested siblings kept local. All 729 pairs
succeeded. After the common scope was reopened, importing saved 281,996
of 289,182,304 evaluator steps. Preparing the transfers took 332,677 steps.
We removed the transfer code and kept local reuse.

On **full Fermat**, both builds accepted all 1,044,230 declarations.
We repeated the comparison in reverse order using the same two binaries.
Cross-worker reuse took longer both times (451.56 vs 324.58 s and
387.30 vs 368.27 s). The first comparison averaged 8.05 vs 12.52 active
CPUs, the second 9.32 vs 10.04. Other processes averaged under half a CPU.
The longest continuous interval below two active CPUs varied from 3 to
137 seconds on the same build. Two observations cannot isolate the cause.

For [Fermat declaration 873304](evidence/fermat-873304.csv), recursive checking
and reuse reduced graph construction from 147.25 million rows in the initial
trace to 34.20 million at `b693ce5`. Cross-worker reuse saved another 8,193
rows and 267,655 steps (0.02%). All 19 branches were stolen in both runs.
The workers used 24 of 35 transferred types. Reopening their scopes still
cost 21.27 million steps. These instrumented runs checked one declaration
against its original environment. Only the full runs establish acceptance.

### Recursive scheduling

At `f37f1b4` a recursive branch can offer another pair to Rayon even if
its siblings have already used every worker. The checker looks through
one level of overlapping arguments to check a common premise once. The
source and required domain must both agree.

In separate [Zen 3 diagnostics on declaration 873304](evidence/fermat-873304.csv),
removing fixed widths while keeping the wide plan (v26) increased stolen
branches from 19 to 89. Reopening scopes cost 113.38 million steps.
Planning pairs (v28) brought that down to 48 steals and 59.98 million
steps. Replacing the checked statement at every expensive lambda (v29)
lost reuse and took 30.50 s. Keeping the original statement and learning
one in a branch that lacked it (v32) took 10.24 s and 1.23 billion
steps, down from 12.79 s and 1.40 billion at `e07ecb6`. The first fork
still came about 8.17 s into v32. Each prototype ran once, before the
changes below.

At `2750235` a stolen branch gives each inherited lambda a distinct local
and remembers its domain expression and environment. The first lookup
evaluates that type. To isolate this cost we [forced every right branch
into a private graph](evidence/inherited-domains.csv) on Intel across
Std, Cedar, CSLib and Mathlib. All four reports agreed on verdicts,
declarations and assumptions. Reopening dropped from 235.18 to 102.59
million steps. Including subsequent checking, those graphs went from
3.884 to 3.794 billion steps (−2.31%). The runs created 18,040 and
18,030 branches respectively. The work done so far can change where a
proof splits.

At `2d52d60` inference can split an earlier pair in the function prefix.
Both checks must complete before the checker uses their values to form
the remaining signature. The [ordinary work-stealing diagnostic](evidence/early-inference.csv)
counts calls to the early join, fork attempts made by that join and
stolen right branches. A pair with a shared premise can produce several
attempts. Across the same four exports the checker found 2,521 pairs
and offered 2,909 branches. Other workers took 90 of them, including 53
on Mathlib. Those 90 graphs spent 456,752 steps opening scopes and
13,377,842 checking. These counts exclude work in other graphs and
depend on when workers were free.

The [single-proof control](evidence/recursive-proofs.csv) checks
`fun x => h F G x p` for `p : P` and
`h : (P → P) → (P → P) → P → P → P`. Each of `F` and `G` starts
with its own parameter and nests 1,152 lets. Each let applies its
branch's opaque function 1,152 times to the preceding binding. The local
`x` keeps the final pair inline, so only the earlier pair can split.

| Intel, seconds | Automatic at `f37f1b4` | Automatic at `2d52d60` | One thread at `2d52d60` |
| --- | ---: | ---: | ---: |
| Low external load | 0.490 ± 0.014 | 0.259 ± 0.011 | 0.502 ± 0.015 |
| About one other CPU busy | 0.655 ± 0.027 | 0.347 ± 0.014 | 0.682 ± 0.019 |

Each row repeats the three configurations in table order and then in
reverse, three times. The 95% Student intervals cover six fresh processes
per cell without profiling wrappers. At low load the automatic runs
averaged 1.00 and 1.95 active CPUs. Peak managed capacity grew from
189.5 to 211.4 MiB. This measures a balanced pair in one synthetic proof.

In single [Intel Arena
runs](evidence/recursive-proofs.csv), offering half a queue after a block
of input or work (v34) or enough new rows in the offered half (v37) used
957.37 and 952.67 billion instructions. The matching control (v30) used
909.30 billion.

Each production build and prototype matched the 514 reference reports
with variable resource charges allowed. Two runs per independently trained
binary averaged 913.04 billion user instructions at `f37f1b4`, 913.98
when splitting the first two inputs of constant heads (v39), 917.43
when splitting the last two inputs of the prefix (v40) and 918.75 at
`2d52d60` with shared-premise checks at both joins. The final build used
0.63% more instructions than `f37f1b4` and 1.47% more than `e07ecb6`.
Host contention varied during these runs.

For unwrapped library timings we alternated build order across four
pairs. From `f37f1b4` to `2d52d60` the mean paired time changes were
−5.2% on Std and +3.5% on Cedar. Both 95% Student intervals include
zero (−23.1% to +12.7% and −6.2% to +13.3%). These samples establish
no library speedup. Full Fermat timings above predate these changes.

### Reusing computed numerals

When arithmetic folds a chain of `Nat.succ` constructors, the
[evaluator](../../src/check/environment/kernel/dag/reduce.rs) saves the
number in the root's existing normalization slot. Later arithmetic can
reuse its digits. Type checking still examines the original application.

On Arena's `perf/gf3-matrix-product`, this reduced peak managed capacity
from **9.32 to 7.33 GiB**. At [8 GiB per input](evidence/numeral-limit.csv)
the previous checker declined that proof for storage. The new checker
verified all 370 declarations. The result held on Intel in isolation and
on Zen 3 in both orders of the full suite. On Zen 3 the other 513 reports
matched the reference in all four passes.

In [six Intel pairs](evidence/numeral-gf3.csv) on that one input at 48 GiB,
peak RSS fell by 1,174 ± 4 MiB and user instructions fell by
260.0 ± 2.8 million. These runs included `perf stat`.

| [Full Arena on Zen 3](evidence/arena-numerals.csv) | Wall (s) | CPU (s) | Mean peak RAM (GiB) | Instructions (billions) |
| --- | ---: | ---: | ---: | ---: |
| Before, `8c683ab` | 15.91 ± 0.22 | 323.19 ± 6.92 | 7.97 ± 0.13 | 1,099.28 ± 11.46 |
| Reuse, `274cf97` | 15.74 ± 0.25 | 318.60 ± 5.63 | 7.55 ± 0.30 | 1,099.52 ± 27.26 |

The baseline binary came from `8c683ab`. The intervening commit
`776370b` changed documentation and evidence only. Each fresh process
checked 514 inputs at 96 GiB per input with 24 logical CPUs. Every pass
matched 273 accepts, 225 rejects and 16 input errors. Six uninstrumented
pairs used the same fixed PGO binaries. Each binary ran first in three
pairs. Three separate pairs used ETW instruction counters.
Intervals are two-sided 95% Student intervals over runs of those binaries.
Peak RAM is the process high-water mark. The managed limit applies to
each input separately.

The paired savings were **0.42 ± 0.29 GiB** of peak RAM and
4.60 ± 4.05 CPU-seconds. The changes in elapsed time (−0.17 ± 0.35 s)
and instructions (+0.24 ± 34.34 billion) remain unresolved.
Other processes used 0.64–2.53 CPUs during individual timed passes.

On Intel, two full-suite counter pairs at 48 GiB showed peak RSS savings
of 1.50 and 1.51 GiB. The change in user instructions was
−1.19 ± 3.41 billion. Both direct timing batches exceeded the background
load allowance for the [ten-second target](PERFORMANCE.md). The CSV
retains those measurements as diagnostics. Its `other_cpus` column
includes the controlled competitor when present.

### Sharing a proof queue

Workers claim adjacent proofs in publication order. Each claim takes the
number of ready proofs divided by the worker count, rounded up. The proofs
share a snapshot and a warm evaluator graph. Ranges shrink to single
proofs as the queue drains. Only single claims offer parallel premises.
Each Rayon task checks one range, drops its snapshot and parks the graph
before offering another task. This lets a waiting reader reclaim storage
and gives a worker helping a nested join a chance to resume its proof.
Workers stop at the first failure in their range. Earlier claims still
resolve in declaration order.

In all four Equational Theories passes at `8b66af3`, the last six
one-second sampling intervals averaged one busy CPU. A separate
eight-worker Linux trace (`KEFIR_PROOF_SPANS=1`) showed one worker
finishing two consecutive generated `All4x4Tables` proofs after the
other workers' last recorded checks.
The Windows samples measure process CPU use and cannot identify which
proofs ran during those intervals.

#### Input buffer growth

The decoder starts with 64 KiB. After consuming a full chunk it can
double the buffer up to 1 MiB. The new size must fit in 1/256 of the
input budget. Across the 514 exports, the same 13,924,826,805 admitted
bytes fit into 13,975 logical chunks instead of 212,898. A pipe can
supply one chunk in many reads.

[Paired Arena runs](evidence/arena-reader.csv) compare fixed native
synthetic PGO builds of `77df881` and `21e832e`. All 514 reports matched.
On the shared 24-thread Zen 3 host with 96 GiB per input, we repeated
AB, BA, BA, AB three times for direct timings. Other work used
0.27–0.57 CPUs. Four separate ETW pairs measured instructions and
context switches. Intervals use paired log ratios and Student's t.
They cover run variation for these images.

| Metric | Fixed 64 KiB | Growing | Paired change (95% CI) |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 15.34 | 15.12 | −1.47% [−2.84%, −0.07%] |
| CPU (s) | 312.55 | 307.63 | −1.56% [−3.24%, +0.15%] |
| Peak working set (GiB) | 6.85 | 6.88 | +0.48% [−2.75%, +3.81%] |
| Instructions (billions) | 1,076.85 | 1,047.27 | −2.75% [−5.03%, −0.41%] |
| Context switches | 195,581 | 105,040 | −46.45% [−63.71%, −20.98%] |

[One scheduler trace per build](evidence/arena-reader-occupancy.csv)
placed most of the difference in switches after 12 seconds
(155,970 to 51,790). Time with no runnable checker thread for an
available CPU stayed close at 46.19 and 45.55 CPU-seconds. The first
three seconds still had substantial idle capacity.

Both builds matched all 514 reports twice at 8 GiB per input. The GF3
matrix product reached 7.33 GiB of managed capacity on both. In
[single-worker checks at tighter limits](evidence/arena-reader-pressure.csv)
we compared all inputs at 2 and 3 MiB and the 83 inputs over 64 KiB
at six more limits. Allowing growth without the budget fraction caused
39 extra declines at 2 MiB. The bounded version preserved all 1,526
outcomes. At 32 MiB five declines stopped at different input positions.

Two Intel `perf` pairs on eight logical CPUs measured **0.66% more**
user instructions [0.45%, 0.88%]. Both direct pairs and a pair with a
controlled CPU competitor exceeded the background load allowance of
0.2 CPUs for the [ten-second target](PERFORMANCE.md). The growing reader
took longer under contention, with more background work during that run,
including trace analysis. Those timings cannot isolate a reader effect.
The CSV includes the competitor in `other_cpus` and records its CPU time
separately in `rival_cpu_s`.

#### One range per task

Previously a consumer kept taking ranges until the queue drained or the
reader needed memory. A thread-local flag limited helpers in nested joins
to one proof. `77df881` removes that distinction.

[Full Arena measurements](evidence/arena-range.csv) compare fixed PGO
builds of `2e9df7c` and `77df881`. All 514 reports matched in every run.
On Windows Zen 3 with 24 logical CPUs and 96 GiB per input, each build
ran first in three of six direct pairs. Other work used 0.34–0.56 CPUs
per pass on average. Intervals below are two-sided
95% Student intervals on paired log ratios. They describe run variation
for these builds. Three separate ETW pairs measured instructions.

| Metric | Previous | One range | Paired change (95% CI) |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 15.49 | 15.28 | −1.32% [−2.56%, −0.06%] |
| CPU (s) | 321.84 | 313.21 | −2.69% [−4.20%, −1.15%] |
| Peak working set (GiB) | 7.10 | 6.94 | −2.43% [−5.76%, +1.02%] |
| Instructions (billions) | 1,089.11 | 1,077.53 | −1.07% [−4.19%, +2.15%] |

The CPU saving is clearer than the elapsed saving. Both memory and
instruction intervals include zero. In [two more pairs](evidence/arena-range-low.csv)
at 8 GiB per input, both builds verified the GF3 matrix product at the
same 7.33 GiB managed peak.

[One scheduler trace per build](evidence/arena-range-occupancy.csv)
showed fewer context switches (297,091 to 225,892). Almost all of the
difference came after 12 seconds. Time with no runnable checker thread
for an available CPU grew from 42.13 to 48.28 CPU-seconds. The largest
gap was still near startup, with about 11 CPUs running in the second
one-second window on both builds.

On eight Intel logical CPUs, two `perf` pairs measured a change in user
instructions of −0.31% [−2.31%, +1.72%]. Both direct pairs and a pair
with a controlled competitor exceeded the background load limit for the
[ten-second target](PERFORMANCE.md). Their timings are diagnostic only.
The CSV includes the competitor in `other_cpus` and records its CPU time
separately in `rival_cpu_s`.

#### Guided claims

The following experiment introduced guided ranges with the earlier
consumer and helper rules.

[Full Arena runs](evidence/arena-claims.csv) compared two fixed PGO images
on the shared Zen 3 host with 24 logical CPUs and 96 GiB per input.
Every completed process matched all 514 reference reports.

| Claim | Wall (s) | CPU (s) | Mean peak RAM (GiB) | Instructions (billions) |
| --- | ---: | ---: | ---: | ---: |
| Single `7aab257` | 17.96 ± 0.48 | 379.32 ± 5.72 | 7.90 ± 0.15 | 1,275.89 ± 14.56 |
| Guided `8c683ab` | **15.80 ± 0.28** | 321.02 ± 5.15 | 7.89 ± 0.08 | 1,101.13 ± 17.20 |

Each image ran first in three of six complete pairs. The direct timings
cover process launch through output collection. Background load averaged
0.26–1.53 CPUs per pass. The single-claim arm of the original second pair
timed out after 140 s. We kept both rows as `interrupted` in the CSV and
repeated the whole pair in the same order.
Three separate pairs counted instructions with lossless ETW traces.
Intervals are two-sided 95% Student intervals. Paired log ratios showed
12.04% less elapsed time (9.95–14.08%), 15.37% less CPU time (13.57–17.13%)
and 13.70% fewer instructions (12.29–15.08%).
The paired change in peak working set was −0.01 ± 0.20 GiB.

Two [scheduler traces](evidence/arena-claims-occupancy.csv), one per
binary, show a tradeoff. Empty slots with no runnable checker thread
increased from 44.3 to 49.7 CPU-seconds. The guided run averaged 13.9
busy CPUs in the first three seconds, 23.7 over the next nine, then
18.5 until exit. From 12 s to exit, it recorded 219,094 context
switches, up from 25,263. All three instruction pairs also showed more context
switches. The shorter run used less CPU time overall.

On eight Intel logical CPUs, two separate `perf` pairs measured 13.47%
fewer user instructions (11.20–15.68%) with full counter coverage. Both
direct timing batches exceeded the background load allowance, with and
without a dedicated CPU competitor. We kept these runs as diagnostics.
Neither batch qualifies for the [ten-second target](PERFORMANCE.md).
In the CSV, `other_cpus` includes the competitor when present.
`source_sha256` identifies the release manifest on Windows and the
[build inputs](acceptance.py) on Linux.

#### Earlier consumer experiment

[Zen 3 runs](evidence/consumers.csv) used one process per workload, a
96 GiB limit and one PGO build per revision. All 526 inputs agreed on
verdicts, assumptions and diagnostics. Times cover four passes per binary
with 95% Student intervals, except for one Dedekind pass.

| Workload | Inputs | Task per judgment `46abe55` (s) | Persistent consumers `f8951cd` (s) |
| --- | ---: | ---: | ---: |
| Arena | 514 | 19.2 ± 0.6 | 19.7 ± 0.6 |
| formal-math | 10 | 19.0 ± 0.6 | 18.8 ± 1.2 |
| Dedekind C and E | 2 | 8.49 | 8.57 |

There was no clear speedup. On Intel, two instrumented passes each
counted 1,480–3,616 consumer activations for Std and 5,631–5,684 for
Cedar, down from over 105,000 and 130,000. See also the earlier
[queue](evidence/proof-queue.csv) and [range](evidence/proof-ranges.csv) trials.

In separate single-claim runs we counted steps inside the former
`compile_signature` pass, including unsuccessful attempts. They accounted for 0.33% of evaluator
steps on Std, 0.37% on Cedar and 0.68% on CSLib. Programs stay with their
graph because closed operands and universe instances use its local IDs.

### Native graph storage

On Zen 3, `e02428b` checked all 514 Arena exports, all 747,561 declarations
in Navier–Stokes and all 253,363 in SharpMordell. This is a focused test
of [cache eviction and graph storage](#accounting), separate from the
[repository sweep](../../README.md#zen-3-benchmarks).

| Workload | Time at `f53045b` (s) | Time at `e02428b` (s) | Instructions (billions) | Peak RAM (GiB) | Median RAM (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Arena | 20.03 ± 0.11 | **16.69 ± 0.30** | 1,044.3 ± 1.3 | 9.08 ± 0.29 | 5.22 ± 0.35 |
| Navier–Stokes | 17.81 ± 0.54 | **15.08 ± 0.18** | 551.0 ± 0.7 | 12.94 ± 0.05 | 6.25 ± 0.04 |
| SharpMordell | 8.94 ± 0.12 | **7.70 ± 0.15** | 370.0 ± 0.1 | 10.31 ± 0.04 | 4.92 ± 0.12 |

[Run data](evidence/graph-storage.csv) cover three checks per workload
and build, with automatic parallelism, static mimalloc, PGO, fat LTO
and a 16 GiB budget. The final three columns describe `e02428b`.
Intervals are 95% Student intervals for repeated checks of fixed binaries.
The CSV gives memory in bytes. Each revision identifies the matching
production code. Source and binary digests identify the images measured
before the test and documentation updates.

The intermediate build `f53045b` solved a storage problem at a runtime
cost. Before the change to operand storage, `148efb0` checked Arena in
17.03 ± 0.36 seconds (two runs). On Intel Linux, `e02428b` used
906.21 ± 0.02 billion user instructions for Arena, **2.56% more** than
the old checkpoint build `4830594` at 883.61 ± 0.08 billion (two runs
each). All 514 verdicts, exit codes and work charges matched.

One full Fermat check at `e02428b` passed declaration 855,210 and
declined at 873,304. Peak managed capacity reached 17,179,869,180 bytes,
four bytes short of 16 GiB. The longest interval with one busy CPU and
no new input lasted 358 seconds. This run is excluded from timings of
successful checks.

### Follow-up on table growth

Each graph has one [source index](../../src/check/environment/kernel/dag.rs).
It maps an expression, its captured bindings and its universe instance
to a value ID or the verified type of an original application. A source
check can omit an operand's value when no later domain or result uses it.
The operand still has to check. A later value request builds the application
once and keeps its verified type.

The [application checker](../../src/check/environment/kernel/dag/typing.rs)
walks the same binders for source and graph arguments. On the first eligible
graph call it builds and executes [substitutions](../../src/check/environment/kernel/dag/program.rs)
as each binder is consumed. A program uses formal argument positions and
can end with a continuation in the original syntax. Only a successful walk
installs a program and its checked argument span. Source checks and
conversion can reuse a program. Conversion never certifies an argument.

Each [graph ID](../../src/check/environment/kernel/dag/heap.rs) indexes an
immutable node and a mutable annotation in separate contiguous columns.
[Private columns](../../src/syntax/column.rs) start as ordinary vectors.
On Linux and 64-bit Windows they move to stable storage when they grow
past 64 KiB. Published syntax always has a stable address.

A separate Zen 3 diagnostic isolated Fermat declaration 855,210. The
graph needed 9,813,611,000 managed bytes at `f53045b`. With sparse
annotations, bounded binding growth and a smaller index it needed
8,625,220,036. Storing a reduction directly in the [value row](../../src/check/environment/kernel/dag/heap.rs)
brought that to **8,457,447,916** at `aa164b3`. The last two runs created
the same 147,200,438 rows. Only 45,709,065 needed a separate annotation
at that revision. These single measurements exclude input storage.

[Earlier storage experiments](https://github.com/SaveTheRbtz/kefir/blob/f53045b/scripts/bench/README.md#follow-up-on-table-growth)
cover the original allocation refusals, forced evictions, checkpoints,
allocator choices and alternative row layouts.

### Reproducing the measurements

The [collector](windows/collect.py) expects a staged release on a quiet,
exclusive Windows host. Put one object in `spec.json` with the Git
`revision`, SHA-256 `manifest` of `release-manifest.json` and its first
12 characters as `key`. Keep the unmodified source in `kefir-workers-<key>`
beside its `.tar.gz` archive. The runner sets the budget at launch and
records a single `results/build.json` for all workloads.

Use the compiler pinned in `rust-toolchain.toml` and its bundled
`llvm-profdata`. Train and rebuild at `-Copt-level=3` with
`-Ctarget-cpu=znver3` on the 5900X and `-Ctarget-cpu=native` on Intel.
Prepare the three training files with
`python scripts/pgo/workload.py training.ndjson invalid.ndjson 2048 arithmetic.ndjson`.
The generator verifies the pinned arithmetic export before writing it.
Build with `-Cprofile-generate -Cllvm-args=--instrprof-atomic-counter-update-all`.
Run all three inputs with one worker and with all processors, excluding native-marked
axioms. For the Zen 3 sweep also run one process per training workload
listed [above](#zen-3-comparison) with all 24 logical CPUs. Use the same
options and input order as the measured passes. Flush the instrumented
MSVC driver with `__llvm_profile_write_file` before process exit.

Merge the six synthetic and 17 workload profiles with the matching
`llvm-profdata`. Give each generated valid and invalid profile weight 10
and all others weight 1. Record the three synthetic input hashes, the
`workloads` map of export hashes (Arena uses its reference file hash)
and the SHA-256 of `raw/merged.profdata` in the build receipt. Rebuild
the regular checker with `-Cprofile-use`. Keep the resulting
`bin/hostworkers-<key>-rust<version>-msvc-znver3-o3-fat-pgo.exe` and its
same-stem JSON build receipt together. Set the receipt's `allocator`
to `mimalloc 3.3.2 (static)` after checking the linked binary. The
archived system-heap builds use their original revision 25 receipts.

Place inputs under `exports/<group>/<case>.ndjson`. Stage the entire
[Arena publication](evidence/arena-514.json) in `exports/arena`.
Other groups can be added as exports become available. Verify the names
and digests against the [OpenAI catalog](windows/jobs.csv),
[prebuilt proofs](windows/published.json), [formal-math catalog](windows/formal-math.csv),
[source exports](windows/source-inputs.csv), [project pins](windows/projects.csv) and [MIT solutions](windows/mit-solutions.csv).
An OpenAI export outside the pinned set requires a matching JSON source receipt.

In an elevated x64 developer prompt, set `RELEASE` to the staged directory.
The runner requires 104 GiB available before each check and stops if
headroom falls below 8 GiB. Each check has a one-hour timeout. The runner
resumes completed measurements by identity.

For a single file the runner saves a `.service` trace every second.
Each row gives monotonic time, checker CPU seconds, bytes read, resident
bytes and total busy CPU seconds on the host. Divide changes in CPU
seconds by elapsed time to distinguish idle cores from competing load.

```bat
cd scripts\bench
cl /nologo /O2 /std:c++17 /EHsc /Fe:windows\instructions.exe windows\instructions.cpp advapi32.lib ole32.lib
py -3 -B -m windows.collect "%RELEASE%"
py -3 -B zen3.py "%RELEASE%\results"
```

For OpenAI source builds, use a scratch copy of `scripts/bench` on drive D
with Python 3.14. The [build driver](windows/math_suite.py) sends temporary
exports directly to the same collector. Only validated build receipts
count toward source coverage. Omitting the release path compiles the proofs
without measuring them.

```bat
set "PYTHONPATH=%CD%"
py -3 -B windows\math_prepare.py prepare --full
py -3 -B windows\math_suite.py --full "%RELEASE%"
```

Run `python3 -B scripts/bench/zen3.py` without arguments to verify the
committed table locally. [Earlier measurements](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/README.md#zen-3-comparison)
use different revisions and input sets.

## Earlier experiments

The [study archive](https://github.com/SaveTheRbtz/kefir/tree/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench)
keeps the experiment notes, controls, raw tables and version-specific analysis
together. See [how to reproduce the original studies](PERFORMANCE.md#reproduce-the-decisions)
before rerunning a historical comparison.
