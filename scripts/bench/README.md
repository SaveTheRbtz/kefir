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

Revision 26 charges temporary vectors as they grow and releases them
at the end of the operation. The retained graph header lives in its owner.
Each owner charges work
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
On contention the reader reclaims parked graphs first. If it still needs
capacity, it requests a release at a worker checkpoint. Displaced lanes
keep their assignments without scheduling more tasks. When a verified declaration
leaves no graph to reuse, the owner saves its next job, outstanding fork
range and resource counters. A displaced owner drops its graph and keeps
that checkpoint. Once the other graphs retire, the checker processes
displaced lanes in order, rebuilding only the suffix since each checkpoint.
If the first graph was still active, that suffix can be the entire lane.
The checkpoint preserves the earlier peak and work. The rebuilt suffix
is charged once even when it executes twice.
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

The [release measurements](evidence/zen3.json) record a single checker revision
on a Windows Ryzen 9 5900X. The two binaries were trained independently.
Both use Rust 1.95.0 for MSVC, `znver3`, optimization level 3, one codegen
unit, fat LTO, overflow checking and the Windows system allocator.
The final builds have no instrumentation features. Only GRH uses a
96 GiB managed budget and a two-hour timeout. Every other input uses 16 GiB.

The README adds elapsed time and retired instructions across successful
checks in each complete pass. For Arena, success means agreement with the
reference, including rejections. Each row uses the same inputs throughout.
A single observation has no interval. Repeated observations show the mean
and a two-sided 95% Student interval for repeat runs of those binaries.

Windows counts instructions at context switches with ETW. Each case is
identified by PID and process lifetime. Lost events, gaps and incomplete
process coverage invalidate a count. Arena memory is the largest simultaneous
sum of process working sets sampled at 50 ms intervals. Short peaks can fall
between samples. Single processes use the Windows working set high-water
mark. Peak RAM across a repository is the maximum over all completed checks.

### Coverage

The README counts the exports actually tested. Each of the 514 Arena cases,
ten formal-math exports, Navier–Stokes and two short GRH proofs has four
observations. The larger repository sweeps have one observation per input.

The OpenAI set covers 29 of [456 configurations](windows/jobs.csv), including
27 [prebuilt solutions](windows/published.json), `PartitionConsistency`
and a fresh export of `LogBrunnMinkowski`.
The catalog targets [`0a7d702`](https://github.com/openai/math/tree/0a7d702ba75db81ba09de7600adeefcd637588c1/lean).
The [published EffectiveZilberPink export](https://math.mit.edu/~drew/zilber-pink/)
now comes from `d8a83e9`. Both coverage and input bytes differ from the earlier
137-case sweep.

Across four runs, Arena averaged 15.90 ± 0.39 active logical CPUs and
4.56 ± 0.36 GiB median sampled working set. Navier–Stokes averaged
6.42 ± 0.10 CPUs and 6.82 ± 0.04 GiB. Its time rose from the earlier
19.4 ± 0.4 s to 25.3 ± 0.8 s and peak working set rose from 8.42 to
12.99 GiB. The two short GRH checks together rose from 28.9 ± 2.5 to
58.9 ± 15.9 s. These are separate release campaigns.

### Resource declines

GRH, Fermat and Alpoge's `02-SharpMordellConjectureProved` completed on
[the previous release](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/README.md#zen-3-benchmarks).
All three returned `resource.concurrent` on `a2c696d` after reading their inputs.
Their working sets peaked at 78.38, 14.65 and 13.81 GiB respectively. The
[accounting rules](#accounting) distinguish these measurements from managed
capacity. Alpoge's total covers the 55 successful checks. A repository with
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

### Follow-up on table growth

The [exact cache](../../src/check/environment/kernel/table.rs) grows its
directory and dense entries independently in place on Linux and 64-bit
Windows. At the two boundaries above, the directory alone needs another
256 and 512 MiB respectively. Each new block of entries adds at most
30 MiB. Rebuilding the directory visits every entry and preserves its ID.
Growing both columns together previously needed 1,216 and 2,432 MiB.

On Zen 3, two PGO + fat LTO checks of SharpMordell at `41cfceb` accepted all
253,363 declarations with identical accounting and a 2.19 GiB managed
peak. The decisive change was [cancelling a certified Nat successor
against an addition](../../src/check/environment/kernel/dag/compare.rs).
Limiting the cache alone still let the graph exceed 200 million rows.

The same binary still declined Fermat under 16 GiB. Separate diagnostics
on the same input isolated the remaining pressure.
Job 739,057 grew the directory to 134,217,728 buckets, then ran out of
room for another 512 MiB of application operands. A 1,024-partition
`hashbrown` table and an extendible Swiss table also declined, even with
requests of just 2,228,240 and 17,424 bytes respectively. Restricting
cache admission to costly evaluations and growing operands in 16 MiB
increments still left 88 million rows and 258 million operands at job
715,052 before an equality cache ran out of space. Each is a single
observation. Changing the table alone did not make this proof fit.

In one Fermat run all 24 lanes lost their graphs. Twelve had checkpoints
covering 260,235 jobs. Only the first lane resumed before the decline.
It skipped 14,696 of its 20,159 completed jobs and repeated 5,463.
These checks are separate from the [release table](../../README.md#zen-3-benchmarks).

Forcing eviction on all eight Intel lanes after checking Std and CSLib
preserved the verdict, assumptions, work and managed peak on both inputs.
CSLib kept 208,431 of 426,087 jobs across six lanes. Std had no checkpoint
past the start. Across all 514 Arena exports the checkpoint build used
903.56 ± 0.07 billion user instructions (two runs), compared with
903.53 ± 0.14 billion before checkpointing (three runs). These are
95% Student intervals for repeated runs of each optimized binary.

### Native graph storage

Across three pairs of full Arena runs on Zen 3, the combined allocator,
cache and graph changes cut check time from 18.57 ± 0.05 seconds on
`8276635` to **17.03 ± 0.40 seconds**, a paired reduction of 8.3% ± 2.4
percentage points. Both binaries matched all 514 reports and exits,
allowing for the accounting change. The new build checked Navier–Stokes
in 15.35 ± 0.56 seconds with a peak working set of 13.55 ± 0.15 GiB.
On Intel, Arena retired **883.67 ± 0.05 billion user instructions**
against 903.51 ± 0.37 billion on `8276635`. These comparisons use
automatic parallelism and a 16 GiB managed limit. They are separate
from the multi-repository release table.

Switching only the CLI allocator on `8276635` from the Windows system
heap to static mimalloc reduced Navier–Stokes from 24.80 ± 1.31 to
15.27 ± 0.11 seconds on Zen 3. Peak working set rose from 12.99 ± 0.01
to 13.57 ± 0.12 GiB. Disabling purging took 15.17 ± 0.21 seconds and
14.80 ± 0.05 GiB. Keep the default purge policy and ordinary
[`Vec<Group>` pages](../../src/check/environment/kernel/dag/directory.rs).

The isolated row layout prototypes kept mimalloc and worker policy
fixed. Each Intel run checked all 514 exports. Each
Windows run accepted all 747,561 Navier–Stokes declarations.

| Row storage | Intel Arena, billion user instructions | Zen 3 Navier–Stokes, seconds |
| --- | ---: | ---: |
| Separate first block and spill blocks | 905.36 ± 0.01 | 15.06 ± 0.06 |
| Single growing vector | 845.76 ± 0.16 | 23.60 ± 6.69 |
| Mapped column | 861.71 ± 1.77 | 19.08 ± 0.35 |
| Uniform 16 MiB blocks | 883.69 ± 0.13 | 15.22 ± 0.13 |

Intervals in this section are 95% Student intervals over two Intel or
three Windows repetitions of each PGO + fat LTO binary unless noted.
They exclude retraining variation. The growing vector added 192 MiB
to the Windows managed peak.
A separate mapped-column trace recorded 103,948 calls to `VirtualFree`
through resolution, totaling 3.18 seconds across threads. Uniform
blocks bound growth while keeping one lookup path for every row.

Fresh snapshots used 905.62 ± 0.05 billion instructions with the
original row layout. Across six Windows pairs they cost 0.24 ± 0.24
seconds more than reusing handles. Keep the bounded snapshot list.

Under 16 GiB, Fermat still declined with independent index growth.
In single diagnostics with the same table layout, time handling reader
shortages fell from 6.85 seconds to 11 milliseconds with cooperative
reclamation. The earlier ownership model finally refused a 128-byte
directory allocation. The new one refused 32 KiB. Both exhausted
capacity after decoding the input.

### Reproducing the measurements

The [collector](windows/collect.py) expects a staged release on a quiet,
exclusive Windows host. Each entry in `specs.json` gives the Git `revision`,
`budget` in GiB, SHA-256 `manifest` of `release-manifest.json` and its
12-character `key`. Keep the source in `kefir-workers-<key>` beside its
`.tar.gz` archive. For the 96 GiB image change only `MANAGED_LIVE_BYTES`
and refresh that source hash in the manifest.

Generate `training.ndjson` and `invalid.ndjson` with
[the synthetic generator](../pgo/workload.py) and scale 2048.
Build with `-Cprofile-generate -Cllvm-args=--instrprof-atomic-counter-update-all`.
Run both inputs with one worker and with all processors, excluding native-marked
axioms. Flush the instrumented MSVC training driver with
`__llvm_profile_write_file` before process exit. Merge the four profiles
using the matching `llvm-profdata` and rebuild the regular checker with
`-Cprofile-use`. Keep the resulting
`bin/hostworkers-<key>-rust1.95.0-msvc-znver3-o3-fat-pgo.exe` and its
same-stem JSON build receipt together. Set the receipt's `allocator`
to `mimalloc 3.3.2 (static)` after checking the linked binary. The
archived system-heap builds use their original revision 25 receipts.

Place inputs under `exports/<group>/<case>.ndjson`. Stage the entire
[Arena publication](evidence/arena-514.json) in `exports/arena`.
Other groups can be added as exports become available. Verify the names
and digests against the [OpenAI catalog](windows/jobs.csv),
[prebuilt proofs](windows/published.json), [formal-math catalog](windows/formal-math.csv),
[source exports](windows/source-inputs.csv) and [MIT solutions](windows/mit-solutions.csv).
An OpenAI export outside the pinned set requires a matching JSON source receipt.

In an elevated x64 developer prompt, set `RELEASE` to the staged directory.
The runner checks for at least 104 GiB free for GRH and 40 GiB elsewhere.
It records a timeout separately and resumes completed measurements by identity.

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
