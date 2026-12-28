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
Each export gets a fresh process. The timer includes checker startup, I/O,
proof checks, reporting and exit. The default schedule divides the available
CPUs between active files.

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

The current resource profile is revision 25. Each owner charges work
before an operation and posts it in blocks of 4,096 units or on a larger
charge. Joins include the last partial block. The logical limit is
independent of which thread runs the proof.

The reported `peak_live_capacity_bytes` is the capacity needed
to run the reader, keep its completed input and check one worker sequence
at a time. Take the larger of the reader peak and the retained input plus
the largest private graph peak. For nested premises, the parent keeps the
storage it holds at the fork while the child runs.

The physical counter covers all live allocations. While proof workers
are active, the reader can reuse returned capacity up to the size of
one input buffer per run. It reserves only the difference when it needs
more. It returns the spare before a blocking read or reconstruction.
Workers return every released byte immediately, including at nested forks.
On contention the reader has priority. A displaced owner
drops its graph. Once other graphs retire, the same checker rebuilds just
the affected sequences using the original immutable input and job slots.
Rebuilding from the start of that sequence reproduces its cache history.
An owner can be displaced only once. Its provisional work is replaced by
the exact charge for the completed sequence. Physical work may be higher.
Use [the profiling counters](#cache-efficiency) to measure overlap and rebuilds.

If the logical peak or total work exceeds the budget, `resource.concurrent` reports the
reader counters at the first publication and counts only declarations
verified before it. This excludes speculative charges from that report.
There is no unique failing declaration to attribute the shortage to.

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

Remove `--case init` for the full comparison. Check `suite.event_changes`
and `suite.case_reversals` to find a local win that moves work elsewhere.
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

Use `managed_storage.peak_bytes` for the high-water mark of physical
reservations, including brief overlaps and the reader's spare. The profiler reads the
balance returned by the reservation itself. This measurement varies with
scheduling and excludes unmanaged memory. In `managed_storage` and
`work_charges`, hits count successful local operations and misses count
successful updates to the shared counter. Storage counts nonzero reservations
only. Work includes partial blocks posted during joins. In `worker_graphs`,
hits count workers that finished without eviction and misses count sequences
reconstructed after memory contention.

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
  --results scripts/bench/evidence/arena-514.json --allow-accounting-changes
python3 -B scripts/bench/timeline.py render target/proof-before
```

Look for shortfalls in the **Global gap** track. Amber indicates ready
threads waiting to run. Red denotes capacity with no recorded runnable
checker work. Examine the reader and final worker over those intervals.
Keep raw traces local because they can contain paths and addresses.

### Scheduler observations

Use the cache profiler to find work held behind a lane owner or time spent
rebuilding a displaced graph. Use a separate uninstrumented build for timing.

```sh
cargo build --locked --release --features cache-stats --bin kefir
python3 -B scripts/bench/timeline.py record target/proof-schedule \
  --arena-514 --checker target/release/kefir --exports target/arena-514/exports \
  --case reachability --cache-stats --allow-accounting-changes
python3 -B scripts/bench/timeline.py render target/proof-schedule
```

In [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler#is-one-proof-holding-up-the-queue),
open **Proof scheduler**. Use **Inspect final** to see which threads were
running after the last publication. The interval ends at the last worker
judgment, before process exit. Missing endpoints give no interval.

The per-export `scheduler` entry in `summary.json` separates unique snapshots
from deliveries to individual lanes. Each delivery was picked up, replaced
or discarded. Queue depths sample the pending suffix and its independently
executable prefix at pickup. The two maxima can occur at different times.
Lock acquisition includes time off CPU and timer overhead. Reader intervals
count outermost proof tasks during admission, inline checking and pool drain.
The decoder currently runs inline. The stolen and inline counts refer to
proof branches.

Refusals record the amount requested from the shared pool, the balance at
the failed reservation and local spare credit. Storage uses bytes and work
uses charged units. A retry can still succeed. Rebuild time covers revisited
verified jobs on the executing thread, excluding first attempts. Thread CPU
time is absent when unavailable. These counters merge at task boundaries.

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

Measurements use a Ryzen 9 5900X on Windows. Train separate native PGO
builds with fat LTO for the 16 GiB profile and the 96 GiB GRH profile.
Require 104 GiB available before GRH, keep 8 GiB free during checking
and stop at two hours. Keep export production and training outside the
timed run. Use the ordinary [ETW collector](windows/instructions.cpp)
for instruction counts and a separate diagnostic build for timelines.

The [previous measurements and input inventory](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/README.md#zen-3-comparison)
describe the earlier images in the original comparison.

<details>
<summary>Earlier images and paired measurements</summary>

<!-- zen3:start -->
Ryzen 9 5900X · Windows · PGO + fat LTO · Percent change from `1f97d53` in parentheses

| Workload | Wall time (s) | Instructions (T) | Peak RAM (GiB) | Median RAM (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Arena (514, auto) | **25.1** | 1.038 | 5.14 | 2.69 |
| Arena (514, 8 workers) | **27.3** | 1.007 | 4.67 | 2.89 |
| Arena (278) | **21.7** (−93%) | 0.944 (−74%) | 8.48 (+228%) | 3.12 (+112%) |
| Navier–Stokes | **19.4** (−94%) | 0.538 (−76%) | 8.42 (+248%) | 2.55 (+93%) |
| GRH | **1,665.0** | 23.293 | 49.93 | 14.65 |
| [openai/math](https://github.com/openai/math/tree/0a7d702ba75db81ba09de7600adeefcd637588c1/lean) | **527.9** (−85%) | 0.074 (−49%) | 2.41 (+617%) | 0.42 (+233%) |

Both builds tested 186 of 456 OpenAI exports. For the 179 both accepted, time is the total. Instructions and RAM are per-export means.

<details>
<summary>Measured builds, coverage and 95% confidence intervals</summary>

| Workload | Build | Result | Runs | Wall time (s) | Instructions (T) | Peak RAM (GiB) | Median RAM (GiB) |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| Arena (514, auto) | `5d6894e` | 514/514 | 4 | 25.1 ± 0.2 | 1.038 ± 0.001 | 5.14 ± 0.10 | 2.69 ± 0.04 |
| Arena (514, 8 workers) | `5d6894e` | 514/514 | 4 | 27.3 ± 0.1 | 1.007 ± 0.001 | 4.67 ± 0.15 | 2.89 ± 0.04 |
| Arena (278) | `1b9a59a` | 278/278 | 4 | 21.7 ± 0.4 | 0.944 ± <0.001 | 8.48 ± 0.16 | 3.12 ± 0.13 |
| Navier–Stokes | `5d6894e` | accept | 4 | 19.4 ± 0.4 | 0.538 ± 0.007 | 8.42 ± 0.08 | 2.55 ± 0.06 |
| GRH | `5d6894e` | accept | 1 | 1,665.0 | 23.293 | 49.93 | 14.65 |
| [openai/math](https://github.com/openai/math/tree/0a7d702ba75db81ba09de7600adeefcd637588c1/lean) | `0d6f6db` | 179/186 accepted by both | 1 | 527.9 | 0.074 | 2.41 | 0.42 |

OpenAI source builds cover 185/449 solution modules and 120/512 additional library roots.

Values are means ± 95% CI. One run has no interval. Percentages compare unrounded means. GRH runs only on the branch with a two-hour limit and 96 GiB. Other checks use 16 GiB.

[Arena 514](evidence/zen3-arena-514-auto.json) · [Per-export counters](evidence/zen3-arena-514-auto.csv) · [Eight workers](evidence/zen3-arena-514.json) · [Per-export counters](evidence/zen3-arena-514.csv) · [Arena 278, NS and GRH](evidence/zen3.json) · [OpenAI math](evidence/zen3-math.json)

</details>
<!-- zen3:end -->

For the [value graph](evidence/graph-zen.csv), the parent is `17db52a` and the candidate is `2da6d19`.
These are fresh pairs on Windows with a 16 GiB budget. The run includes
both shorter GRH proofs. The main GRH benchmark was skipped. Its earlier result stays in
the [comparison with the original revision](#zen-3-comparison).
Rows appear as pairs finish. Each pass sums the checks both builds completed.

<!-- paired:start -->
**OpenAI math** · 137 of 456 configurations tested (27 published, 110 built from source).
Both builds accepted **136 of 137**, including ERH, abc and Schanuel.
Total time for those checks was **418.91 → 372.19 s** (one pass).

| Workload | Paired / total | Both passed | Passes | Parent → candidate (s) | Paired change [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| Arena | 1/1 | 1 | 4 | 37.87 → 28.42 | −24.96% [−25.81, −24.09] |
| Navier–Stokes | 1/1 | 1 | 4 | 31.09 → 24.58 | −20.95% [−21.89, −20.00] |
| openai/math | 137/456 | 136 | 1 | 418.91 → 372.19 | — |
| anthropics/formal-math | 10/10 | 9 | 4 | 195.84 → 47.11 | −75.94% [−76.58, −75.29] |
| lsernau/grh-lean | 2/2 | 2 | 2 | 43.04 → 39.85 | −7.41% [−16.53, +2.71] |
| anthropics/fermats-last-theorem | 1/1 | 0 | 0 | — | — |
| AndrewVSutherland/alpoge-anon-claude | 56/56 | 6 | 1 | 137.90 → 122.88 | — |

<details><summary>Changed outcomes (51)</summary>

- anthropics/formal-math / formal-lattices-papers2to4 (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 01-BombieriLangConjectureProvedB (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 01-LangSilvermanConjectureProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 01-ShafarevichVarietiesProvedA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 01-ShafarevichVarietiesProvedB (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 01-SzpiroConjectureSharpProvedF (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 01-TorsionConjectureProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 02-AbcInequalityRelativeProvedB (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 02-BogomolovMiyaokaYauProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 02-EffectiveFaltingsProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 02-EffectiveShafarevichProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 02-SharpMordellConjectureProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-EffectiveMordellProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-EffectiveMordellSharpProvedA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-EffectiveRidoutProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-ErdosSzemerediProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-FueterPolyaExplicitProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-HeightConjectureProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-SkolemPositivityProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-SkolemProblemProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 03-UniformMordellCountSharpProvedC (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 04-BombieriLangHeightsProvedA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 04-BombieriLangHypersurfaceProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 04-SerreUniformityQuestionProvedWB (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 04-UniformBombieriLangProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 05-BombieriLangConjectureProvedA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 05-BombieriLangHeightsProvedC (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 05-EffectiveFaltingsCosetsProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 05-FueterPolyaConjectureProvedB (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 05-SzpiroConjectureProvedA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 06-EffectiveMordellSharpProvedB (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 06-SerreUniformityQuestionProvedWA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 06-VojtaConjectureProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 07-FueterPolyaConjectureProvedA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 07-PolynomialValuesProvedA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 07-PolynomialValuesProvedB (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 07-SerreUniformityQuestionProvedWD (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 08-SerreUniformityQuestionProvedWC (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 08-UniformMordellCountProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 08-UniformMordellCountSharpProvedM (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 09-BombieriLangHeightsProvedD (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 10-SzpiroConjectureProvedB (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 10-SzpiroConjectureSharpProvedQ (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 11-AbcInequalityRationalsProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 11-ClassGroupsAndFieldsProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 11-EffectiveRothProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 11-EffectiveSubspaceProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 11-MordellPlaneCurvesProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 12-FourTermEquationProvedA (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 13-AbcInequalityFieldsProved (decline → accept)
- AndrewVSutherland/alpoge-anon-claude / 13-AbcInequalityRelativeProvedA (decline → accept)

</details>
<!-- paired:end -->

</details>

## Earlier experiments

The [study archive](https://github.com/SaveTheRbtz/kefir/tree/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench)
keeps the experiment notes, controls, raw tables and version-specific analysis
together. See [how to reproduce the original studies](PERFORMANCE.md#reproduce-the-decisions)
before rerunning a historical comparison.
