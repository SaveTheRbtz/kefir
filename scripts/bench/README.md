# Fresh Arena benchmarks

`arena.py` starts a new checker process for every export. Give it the original
exports arranged as `<test name>.ndjson`, including subdirectories such as
`perf/`. It checks each exit status and JSON report against the published
Kefir result. Build and specification digests
identify the source snapshot and are excluded from comparison. An optional
accounting mode records each change in charged work or peak managed capacity.

## Current Arena suite

The [December 28, 2026 publication at 00:52 UTC](https://github.com/leanprover/lean-kernel-arena/actions/runs/52196526819)
contains **514 exports** at [`e8b02c1f`](https://github.com/leanprover/lean-kernel-arena/commit/e8b02c1f3f76e789d8c0d0f0fde427a822c5d1a7).
The [pinned reference](evidence/arena-514.json)
records each input hash, the upstream Kefir revision, expected reports
and exit codes.

<details>
<summary>Which earlier results are comparable?</summary>

All 514 inputs, exit codes and judgments match the December 27 suite.
Upstream Kefir changed from [`b1c5c6f`](https://github.com/dmitrykorolev/kefir/commit/b1c5c6f914f63ece694f7fd2178b4175ad4130a6)
to [`c6872b9`](https://github.com/dmitrykorolev/kefir/commit/c6872b9d46423ae1b7c4e3d22aab07bb970e36c0).
Charged work changed on 443 inputs and peak managed capacity on 73.
The runner verifies each publication against its own upstream reports.

The runs for `798d7e3` and `2535a1b` used the
[December 27 reference at 22:51](https://github.com/leanprover/lean-kernel-arena/actions/runs/52179805855).
The same reference data appeared at [21:58](https://github.com/leanprover/lean-kernel-arena/actions/runs/52176743319),
[18:50](https://github.com/leanprover/lean-kernel-arena/actions/runs/52151763506),
[17:58](https://github.com/leanprover/lean-kernel-arena/actions/runs/52146691278),
[16:32](https://github.com/leanprover/lean-kernel-arena/actions/runs/52136716990),
[13:21](https://github.com/leanprover/lean-kernel-arena/actions/runs/52110159764),
[08:48](https://github.com/leanprover/lean-kernel-arena/actions/runs/52081737079)
and [00:57 UTC](https://github.com/leanprover/lean-kernel-arena/actions/runs/52032793062).

The earlier three-build comparison and direct runs for
`812b181` used the 21:58 UTC reference. The 18:50 UTC reference covers
the earlier runs for `a71a382`, `9be461d`, `c437407` and `e11e3d9`, the
intermediate build `9168e46` and the direct runs for `7f7c63d`.
The counter runs and trace for `7f7c63d`
and the direct runs for `33253c9` used 17:58 UTC. The counter runs for
`0a727ac` and `33253c9` used 16:32 UTC. Earlier Intel comparisons from
`ac583b2` through `7d35fb9` used 13:21 UTC. Zen 3 used 00:57 UTC.

</details>

The [live suite](https://arena.lean-lang.org/) is labeled **In progress**.
Arena [tags rounds by date](https://github.com/leanprover/lean-kernel-arena/tags).
The latest closed round is [2026-12](https://arena.lean-lang.org/round/2026-12/).
The [input headers](evidence/arena-514-formals-exports.csv) specify format 3.2.0
in 505 files and 3.1.0 in nine. Use `meta.format.version` to select
the checking rules. For example, 36 files from exporters labeled 3.1.0
actually use format 3.2.0.
The 514 checks cover 273 accepted inputs and 241 negative cases. Of the latter, 16 have
an input error report and exit 1 under the Arena malformed-literal policy.
The runner checks the exact published result even for inputs where the
competition permits either verdict.

### Intel Linux

On an i5-10210U, both revisions matched all **514/514** results.
[Four direct runs per build](evidence/frontiers-direct.csv) used
each order twice. [Two separate counter runs per build](evidence/frontiers.csv)
measured instructions and sampled memory. Each build used native O3,
synthetic PGO, fat LTO, mimalloc and automatic workers.

| Build | Direct elapsed (s) | Direct CPU (s) | User instructions (billions) | Peak RSS (GiB) | Median RSS (GiB) |
|---|---:|---:|---:|---:|---:|
| [Before streaming](https://github.com/SaveTheRbtz/kefir/commit/627d6bf) | 61.96 ± 8.58 | 421.09 ± 30.03 | 722.44 ± 0.00 | 4.64 ± 6.17 | 3.18 ± 0.41 |
| [Streaming](https://github.com/SaveTheRbtz/kefir/commit/035ce75) | **67.06 ± 3.06** | 505.37 ± 4.72 | 875.72 ± 7.57 | 7.31 ± 2.89 | 3.90 ± 0.11 |

The direct checks used 6.82 ± 0.49 and 7.54 ± 0.30 of eight logical CPUs on
average. Other work used 0.60 ± 0.53 and 0.32 ± 0.29 respectively. The change
in elapsed time was 8.90 ± 16.59% across pairs. CPU time changed by
20.21 ± 9.24%. See the [streaming study](PERFORMANCE-SHARING.md#does-faster-publication-mean-less-work)
for the coverage tradeoff and placement tests.

Intervals are two-sided 95% Student intervals across repeated runs of
fixed binaries on a shared host. Peak and median RSS summarize the
simultaneous total across checker processes, sampled every 100 ms.
Only two samples of each peak make the interval particularly wide.
Direct runs timed fresh processes through the final report and exit.
Input hash verification ran before each timer.

<details>
<summary>Earlier measurements and controls</summary>

On an i5-10210U with eight logical CPUs, [`2535a1b`](https://github.com/SaveTheRbtz/kefir/commit/2535a1b03dcf224cd3957dbbcff58096dae53cce)
matched **514/514** published results on every run under the accounting
policy below. Both series used the same native O3 binary with synthetic
PGO, fat LTO and mimalloc.

| Four runs each | Elapsed (s) | User instructions (billions) | Peak RSS (GiB) | Median RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| [Direct](evidence/arena-514-formals-direct.csv) | **56.56 ± 1.46** | — | — | — |
| [perf and RSS sampling](evidence/arena-514-formals-runs.csv) | 59.14 ± 1.55 | 722.2292 ± 0.0004 | 5.19 ± 0.56 | 3.25 ± 0.04 |

[Reusing the universe summary](PERFORMANCE-TARGET.md#which-lookups-can-the-checker-skip)
saved **0.5691 ± 0.0018 billion** user instructions against `798d7e3`.
The paired change in time was 1.03 ± 2.56 s and in peak
RSS 0.46 ± 0.44 GiB. [Per-export counts](evidence/arena-514-formals-exports.csv)
include all negative cases.

Each process checked its proof from scratch. The direct runs spent
**18.52 ± 0.69 s** verifying input hashes before the timer started.
Verification and checking together took **75.08 ± 1.72 s**.
Other work occupied 0.26 ± 0.18 logical CPUs on average.
One of four runs met the [quiet-host limit](PERFORMANCE.md).

Trial 2 overlapped a scan of the Windows benchmark package.
We retained [that run](evidence/arena-514-formals-overlap.csv) separately and
repeated it as trial 5. The first four runs, including the scan, averaged
**57.89 ± 5.29 s**. The direct row uses trials 1, 3, 4 and 5.

Intervals are two-sided 95% Student intervals for fixed binaries on a
shared host. Direct runs selected workers automatically. Sampled runs
(arm B in the CSV) used eight workers per checker. The sampler summed
resident memory across concurrent processes every 100 ms when scheduled.
The [longest sampling gap](evidence/arena-514-formals-sampling.csv) lasted 1207.6 ms
in run 3, ending 5.79 s before the measured peak. The sampler can miss
short peaks. Linux and Windows instruction counters
differ in scope.

Previous direct runs include [`812b181`](evidence/arena-514-traversal-direct.csv),
[`a71a382`](evidence/arena-514-supports-direct.csv),
[`9be461d`](evidence/arena-514-fields-direct.csv),
[`c437407`](evidence/arena-514-maxima-direct.csv),
[`e11e3d9`](evidence/arena-514-data-results-direct.csv),
[`7f7c63d`](evidence/arena-514-binder-pairs-direct.csv),
[`33253c9`](evidence/arena-514-typed-arguments-direct.csv),
[`7d35fb9`](evidence/arena-514-binding-filter-direct.csv),
[`00fd5fc`](evidence/arena-514-natural-descent-direct.csv),
[`ac583b2`](evidence/arena-514-natural-window-direct.csv),
[`582b6e2`](evidence/arena-514-proof-majors-direct.csv),
[`1fde5c9`](evidence/arena-514-quotient-sequences-direct.csv)
and [`2d914db`](evidence/arena-514-universes-direct.csv).
Earlier `5d6894e` measurements include [direct runs](evidence/arena-514-intel-direct.csv),
[sampled runs](evidence/arena-514-intel-runs.csv) and [per-export results](evidence/arena-514-intel-exports.csv).

</details>

### Zen 3 Windows

The [README](../../README.md#zen-3-benchmarks) reports the default
worker setting on a Ryzen 9 5900X at [`5d6894e`](https://github.com/SaveTheRbtz/kefir/commit/5d6894e39bce59670d852ffaab47f2282c64ff7a).
Four runs with eight workers per file
and four with all 24 CPUs available used the same PGO binary and inputs.
Both groups matched the full reference on every run. ETW counted all
2,056 checker processes in each group without missing switch pairs.

| Workers per file | Elapsed (s) | Instructions (billions) | Peak RAM (GiB) | Mean active CPUs |
| --- | ---: | ---: | ---: | ---: |
| [Automatic](evidence/zen3-arena-514-auto.json) | **25.07 ± 0.18** | 1,037.79 ± 0.53 | 5.14 ± 0.10 | 11.82 ± 0.13 |
| [Eight](evidence/zen3-arena-514.json) | 27.31 ± 0.09 | 1,006.60 ± 0.62 | 4.67 ± 0.15 | 7.46 ± 0.05 |

Automatic scheduling finished 2.24 ± 0.20 s sooner and used 31.18 ± 0.82
billion more instructions. These were consecutive series. The intervals
for differences combine the two standard errors using the conservative
three-degree-of-freedom Student multiplier. They exclude changes in host
load between series. [Median RAM and details](#zen-3-comparison)

### Running the checks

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
python3 scripts/bench/arena.py --checker target/pgo/kefir \
  --exports target/arena-514/exports \
  --allow-accounting-changes \
  --events instructions:u,cycles:u --output target/arena-514.json
```

For the measured build use the [synthetic PGO instructions](../../README.md)
with fat LTO and both graph features. The Intel runs used mimalloc through
`--allocator-env LD_PRELOAD=/path/to/libmimalloc.so` and three more
`--allocator-env` settings, `MIMALLOC_PURGE_DELAY=-1`,
`MIMALLOC_ARENA_EAGER_COMMIT=1` and `MIMALLOC_ALLOW_THP=2`.

The timer excludes SHA-256 verification. The runner starts a fresh process
per export. Kefir chooses its proof team from the CPUs available to the process.
The pinned results are the default. To check another copy of this publication,
pass `--arena-514 --results PATH`. The runner checks all reference hashes
and reports before selecting cases, even when you pass `--case`.
Use `--events ''` for a separate wall-time run without perf.

### Accounting

The accounting switch compares published revision 21 with local revision
21–25. For the earlier revision 17 oracle it permits local 18 and 21–25.
All use the 16 GiB standard limit. Revision 18 charges expression growth
by chunk. Revision 21 raises expression and context depth to 98,304 and
refines the cost of wide arithmetic. Revision 22 charges a single graph
evaluator. Staged inductive and quotient checks count fresh head rewrites
within a query and carry the count through the telescope. Reusing a cached
head charges lookup work. Independent proof graphs use the global work
bound. Revision 23 gives active proof lanes disjoint allowances, returns
unused capacity under reader pressure and combines overlapping peaks.
Revision 24 removes these loans. The reader and proof workers reserve
space from one live counter and return it on release. Each owner charges
work locally before the operation. It posts updates after 4,096 units
or a larger single charge, leaving at most 4,095 units per owner unposted
between updates. Joins check the exact sum, including every partial block.
Revision 24 also checks the sum of independent peak capacities at joins.

Revision 25 separates the reproducible limit from the running allocation
counter. The reported `peak_live_capacity_bytes` is the capacity needed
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
Compare charges for repeatability within a revision. Keep outcomes,
locations, diagnostics and all remaining report fields fixed across revisions,
apart from the build and specification identifiers.

<details>
<summary>How did the format upgrade affect the older 278 exports?</summary>

Only six exports have identical names and hashes in both suites.
Mathlib and CSLib changed. These [separate Intel runs](evidence/arena-278-format-transition.csv)
all use the same historical bytes at `0dd08822` with automatic workers.

| Revision | Change | Runs | Mathlib instructions (billions) | Suite instructions (billions) | Peak RSS (GiB) |
| --- | --- | ---: | ---: | ---: | ---: |
| `791dd14` | Before the upgrade | 4 | 398.4529 ± 0.0014 | 814.2663 ± 0.0026 | 5.59 ± 0.30 |
| `c49d86c` | Deeper terms and revised arithmetic charges | 3 | 400.0827 ± 0.0018 | 817.5256 ± 0.0032 | 5.67 ± 0.62 |
| `4773dac` | Scoped universe handling and wide shifts | 3 | 400.0763 ± 0.0011 | 817.5045 ± 0.0012 | 5.56 ± 0.33 |
| `5d6894e` | 3.2 rules and proof repair | 3 | 401.0760 ± 0.0030 | 819.7999 ± 0.0031 | 5.54 ± 0.34 |

The upgrade cost 5.534 ± 0.005 billion user instructions (0.68%).
The difference uses independent standard errors with two degrees of
freedom. Intervals describe repeated execution of these binaries. Outside
CPU service ranged from 27 to 639 seconds across group means, so the
elapsed times do not establish a speedup.

The new checker agreed with 277 historical outcomes. On `corner-cases/eta-ctor`,
Arena allowed either verdict. The historical checker rejected declaration
six. Both the branch and [the upstream build tested then](https://github.com/dmitrykorolev/kefir/tree/b1c5c6f914f63ece694f7fd2178b4175ad4130a6)
accepted all six declarations with no axioms on the original 9,234 bytes
and rejected `bugs/eta-ctor-alias`. For these three runs only, we checked
that one case against the upstream acceptance report. The standard runner
still requires exact agreement with its supplied reference. The new suite
includes [positive and negative constructor eta tests](https://github.com/leanprover/lean-kernel-arena/blob/a159e694f30351fd951c10bf65782698e3edbd1c/renovation/Renovation.lean#L812-L848).

</details>

For choosing experiments, interpreting profiles and deciding whether a change
improves a fresh full check, see the [performance engineering guide](PERFORMANCE.md).
Use [production timing](#confirm-production-wall-time) to confirm elapsed gains.
The [review of 40 proposals](PERFORMANCE-EXPERIMENTS.md) links each reader,
evaluator and scheduling change to its measurements and remaining questions.
The [temporary expression study](PERFORMANCE-REGIONS.md) shows how to test
reclamation on inputs that reach the collector and on the full suite.
The [evaluation cache study](PERFORMANCE-MEMO.md) tests which lookups and
initialization writes can be avoided and how changes affect later requests.
The [application spine study](PERFORMANCE-SPINES.md) measures how smaller
argument cells affect cache traffic, memory peaks and graph retention.
The [argument replay study](PERFORMANCE-REPLAY.md) tests when a short
application can skip a temporary buffer and when its result will be reused.

```sh
python3 scripts/bench/arena.py --checker target/pgo/kefir \
  --exports target/arena-514/exports --results scripts/bench/evidence/arena-514.json \
  --allow-accounting-changes --jobs 4 \
  --events instructions:u,l2_lines_in.all:u,l2_lines_out.non_silent:u \
  --output target/arena.json
```

Python 3.11 or later is required. `--case cedar` selects a local comparison.
The runner starts one file slot per available CPU, up to the number of files.
Every free slot can take the next file in descending size order. A checker
can start its own proof workers, so the number of runnable threads can exceed
the CPU count. Use `--jobs N` for a controlled process count.

Omit `--case` for the entire suite. `--events` uses Linux `perf stat` on each
checker and its threads. Choose events available on the host. The JSON includes
per-case counts and counter coverage. `elapsed_seconds` covers all process
launches, checking and report comparisons. After timing, the runner checks the
size and SHA-256 digest of each export. It verifies files in parallel using the
available CPUs and reports the duration in `verification_seconds`. Each run starts
with an empty result set. Pass `--single-pass` to measure the resident, one-pass
file reader and record the selected mode in the JSON.

On systems with POSIX child resource accounting, `child_cpu_seconds` sums user
and kernel CPU service for children reaped during the timed file pool. An
ordinary run measures the checkers. Per-file `perf stat` wrappers also contribute
when events are enabled. The runner reads the OS counter twice for the suite.
The variation report divides each run's child CPU-seconds by its own elapsed
time to give `process_pool.mean_busy_cpus`. This counts busy logical processors
across overlapping checks. `mean_active_checkers` counts live checker processes.
Use the same wrapper settings in both arms. [Child CPU accounting](https://man7.org/linux/man-pages/man2/getrusage.2.html)

On Linux the runner also reads [host CPU counters](https://man7.org/linux/man-pages/man5/proc_stat.5.html)
before and after the timed pool. `host_busy_cpu_seconds` covers user, nice,
system and interrupt time. In `process_pool`, `other_cpu_seconds` subtracts
child service from this total on each run. Divide by elapsed time to get
`mean_other_busy_cpus`. Both estimates include the runner, interrupts and
work outside the checker's CPU mask. Tick rounding can give small negative
values on short runs. Check these figures for differences in background
load before attributing a speedup. Keep the measured wall time unchanged.
The estimates are omitted if any run lacks either counter.

Use `--system-events uncore_imc/data_reads/,uncore_imc/data_writes/` on
hosts exposing these Intel memory-controller events. The runner enables
them before starting the checker pool and disables them before verifying
the input hashes. The `system_counters` object gives each event's total,
perf unit and coverage percentage. For a total in MiB, divide by 1,024
and by `elapsed_seconds` to obtain GiB/s. Memory-controller totals include
traffic from every process on the monitored host.

## Arena virtual time and elapsed time

The [Lean Kernel Arena](https://arena.lean-lang.org/) ranks checkers by
[correctness, then instructions for an accepted Mathlib run](https://github.com/leanprover/lean-kernel-arena/blob/96ff7e274fc78b1f2c6947fc8475daf36b5915d4/lka.py#L2773-L2793).
Its [runner](https://github.com/leanprover/lean-kernel-arena/blob/96ff7e274fc78b1f2c6947fc8475daf36b5915d4/lka.py#L494-L515)
counts instructions across threads. The report converts each test at
[six billion instructions per virtual CPU-second](https://github.com/leanprover/lean-kernel-arena/blob/96ff7e274fc78b1f2c6947fc8475daf36b5915d4/lka.py#L2732-L2754).
With no instruction count, Arena can [display measured CPU time](https://github.com/leanprover/lean-kernel-arena/blob/96ff7e274fc78b1f2c6947fc8475daf36b5915d4/lka.py#L2360-L2366).
Kefir leaves the virtual clock blank in that case.

If two workers each retire 30 billion instructions in five seconds,
the check takes five elapsed seconds and ten virtual seconds. We report
both clocks for Mathlib and for the full suite. The historical series uses
278 exports. Keep elapsed times for each corpus separate when tracking the
[ten-second Intel target](PERFORMANCE-TARGET.md).

```sh
python3 scripts/bench/arena.py --checker target/pgo/kefir \
  --exports target/arena-514/exports --results scripts/bench/evidence/arena-514.json \
  --allow-accounting-changes --events instructions,instructions:u,task-clock \
  --output target/arena-clocks.json
python3 scripts/bench/variation.py --run target/arena-clocks.json --clocks
```

The table shows elapsed and virtual seconds for the suite and Mathlib.
Pick other exports with repeated `--case NAME` options. `Virtual` uses all
counted instructions. `Virtual (user)` excludes kernel instructions and
`Task CPU` sums CPU time across threads. For paired runs the last column
gives the change within each pair, averaged across pairs. Use `--output PATH`
to keep the complete JSON alongside the table.

Use `selected_cases.virtual_cpu_seconds.instructions` for the Arena convention
and `suite.virtual_cpu_seconds.instructions` for the sum across all checked
exports. `instructions:u` gives a separate user-mode series for comparison
with older runs. Check counter permissions, coverage and wrapper differences
before comparing machines. Each series requires a positive count in every
observation. We omit missing clocks so CPU time never enters an instruction
comparison. Add one `--run` per repeat or use `--batch` for paired intervals.

Keep **`suite.elapsed_seconds`** as the completion criterion. Parallel checks
overlap. Summing their wall times would count that overlap repeatedly. If
virtual time falls and elapsed time rises, inspect `suite.elapsed_change_seconds`
to separate changes in CPU time per instruction from gaps in CPU use.
Check [Proofiler](#proof-timelines) for runnable threads waiting on other
work, blocked tasks and late starts. A spin loop can raise both clocks.

### Where did the work happen?

Add `--interval-ms 250` to the Arena command above for a diagnostic
recording. It enables `instructions,instructions:u,task-clock` unless
you choose other events. Each check has its own clock. In
`results[].intervals`, subtract consecutive `end_seconds` (starting at
zero) to get the duration of each window. Counts and times belong to
that window alone. The last window can be short.

Divide `task_clock_seconds` by the window length to estimate how many
logical CPUs ran the check. Divide `virtual_cpu_seconds.instructions`
by the same length to see its instruction rate in Arena units. When
both are low, use [Proofiler](#proof-timelines) to distinguish serial
work from a wait. Window boundaries are relative to perf's timer.
Process launch and teardown make its span shorter than the outer timer.

Check `coverage_percent` per window. The runner requires counts to
reconcile with perf's final summary, allowing for task-clock rounding.
An `idle` window means all requested events, including `task-clock`,
reported no scheduled time. Partial counter loss fails the recording.
Use plain `--events` for paired speed claims. On this Intel machine
with perf 7.3.10, interval reporting left only 0.010 ± 0.001 CPU-s
in the launcher's child accounting for a process that measured
0.743 ± 0.024 CPU-s internally (four trials, 95% Student intervals).
Interval reports omit `child_cpu_seconds` and the estimates derived
from it. On the same machine, `perf stat -I` also returned zero for
a failing command. Interval mode uses a small `sh` wrapper to capture
and verify the checker's own exit code. The counters include this extra
process, which can dominate tiny checks. The comparison tool checks
that interval settings match.

## Cache efficiency

Build with the `cache-stats` Cargo feature and pass `--cache-stats` when running
the checker. The CLI writes one JSON line to stderr after the checker threads
join. The feature collects counters on every check. The flag requests their
output. The default build compiles out the probes. Stdout retains the usual
verdict, diagnostics, and resource ledger.

```sh
cargo build --release --features short-graph-hash,cache-stats
IN=export.ndjson target/release/kefir --single-pass --cache-stats 2> cache.json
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

Use `independent_attempt` to count declaration attempts. A hit means
the graph completed the verification. A miss can be a contradiction or
an incomplete attempt. One declaration can require another attempt with a
fresh graph or a quotient signature.
`independent_steps` counts the parent graph's steps and `independent_ns`
includes time spent joining its branches. Both distinguish successful
from unsuccessful attempts. Add both columns of `independent_argument_steps`
to the parent steps for total graph work. Hits are steps in stolen branches,
misses are steps in branches run inline. Nested branches count once.
These counters exclude private formation queries. Use a separate build
without `cache-stats` for timing.

Look up `committed_producers` for repeated declaration checks. Since
`9d396ee` this counter includes the judgments previously recorded in
`completed_theorems`. The [index comparison](PERFORMANCE-TARGET.md#which-repeated-checks-could-we-delete)
explains why the lookup count changed.

For applications, `adjacent_applications` counts a hit when the row
after the newest child matches the entire call. A miss includes a new
row that needs no index entry. `interned_graph_nodes` counts only
directory probes, including those for other nodes and bindings.
The [graph comparison](PERFORMANCE-TARGET.md#which-graph-operations-can-we-skip)
separates these counts from timing.

Each named cache reports hits and misses. Compute its hit rate as
`hits / (hits + misses)` when the denominator is positive. A zero denominator
means this input made no eligible probes. Full-key caches count a hit only
after key comparison. The computed-natural store counts observations of an
existing result and excludes the initial touch when arithmetic creates it.
The proof-donor index counts a matching formation, including complete body reuse.
An inference hit must supply the requested checked or inferred judgment.
Universe instances must match their owner and complete level vector.

For caches with measured insertions, the report includes admissions,
evictions, and the largest observed entry count and slot capacity of one
instance. An eviction displaces a resident entry inside a live table.
Attempt teardown and generation resets end the instance. Byte peaks are
reported where the checker owns a measured entry, payload or graph allocation.
The retained graph also counts admissions refused by its capacity limit.
The feature uses thread-local writes and merges the counters once per
worker, including on unwind.

In an introspection build, normalization counters track direct weak-head
requests, immediate hits and completed insertions. The reductions counter
tracks new head rewrites, including unfolds during comparison. Inference
counts graph derivations. These measures describe work inside the evaluator.
Use process counters to measure the full cost of a check.

Use `scripts/bench/arena.py --cache-stats` to keep per-export counters and
whole-corpus totals. The variation report weights each probe equally and
reports a hit-rate interval when every repetition in that arm observed
requests. Compare `hits_plus_misses` alongside `hit_percent`. Repeating a
cheap lookup can raise the hit rate while doing more work. The sum keeps
the original units, including steps or nanoseconds for evaluator counters
that split work by attempt outcome. A counter introduced in a newer
build gets an estimate for that build alone.

## Confirm production wall time

For the daily baseline run the optimized binary directly. Use the same
allocator, file schedule and proof thread settings as the comparison.
Keep the host load in the report even when the machine seems quiet.

```sh
python3 scripts/bench/arena.py --checker target/pgo/kefir \
  --exports target/arena-514/exports --results scripts/bench/evidence/arena-514.json \
  --allow-accounting-changes --events '' --output target/direct.json
python3 scripts/bench/variation.py --run target/direct.json
```

The default comparison covers the full 514-export publication. The report
verifies the exit code and outcome for each case before combining builds.
Historical 278-case batches remain readable. Keep each publication in a
separate report.

For [periodic acceptance](PERFORMANCE.md#what-evidence-supports-a-speedup),
use two source directories on Linux. The example below uses four independent
build pairs and one fresh timing pair per condition per build, or 16 complete
checks. Use two pairs per condition if you also want an execution interval
for each fixed pair of images. Freeze the count before running. Reserve the
host for the timed checks. Keep compilation, profiling, RSS sampling and
other benchmarks outside those windows.

Cross the order of the two conditions with the order of the two checkers.
The first run after compilation can have different page residency and
temperature from the first run after input verification. Each checker
should occupy both positions equally often in each condition.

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

Each build uses a fresh Cargo target, native O3, fat LTO, the short graph
hash and large graph cache, and a new profile trained on synthetic inputs.
The runner records the source, recipe, generated data, merged profile and
executable digests in `builds.json`. Run on the same host with the same
compiler. Supply `--allocator-env KEY=VALUE` to both the daily command and
`measure` for each allocator setting. The latter applies it to both arms.
The example uses the inherited allocator. To reproduce the [Intel mimalloc
settings](#library-independent-pgo-and-allocator-tuning), check
`environment.allocator` in each receipt.

Both conditions use direct checker launches, full report comparisons and
post-timing hash verification. **Idle** adds no competing work. **Contention**
adds one unpinned process doing integer sums. The process reports its own
CPU time and exits after the runner reads child CPU service. This tests CPU
competition. It does not simulate a memory-intensive build or I/O load.

The default allowance for unrelated work is 0.2 logical CPUs, or 2.5% of
eight CPUs. The runner checks three seconds before the batch. During each
run it subtracts checker and competitor CPU service from host busy time,
then divides by elapsed seconds. This residual includes launcher work,
interrupts and rounding. The competitor must receive 0.5 to 1.01 CPUs on
average. The lower limit flags a starved competitor and the upper limit
allows for the edges of the timer. These bounds are experimental controls.
Set them before looking at the results. A busy preflight starts no checks.
A later violation saves the entire batch with `eligible: false` and exits
with an error. Retain it and repeat the entire block in a new file.

Read `across_builds.elapsed_seconds` separately for each condition.
`candidate_mean_ci95` estimates the absolute mean and `difference_ci95`
covers candidate minus baseline. Each build contributes one paired mean.
`fixed_image_seconds` describes execution noise inside each pair of builds.
With a single build pair the across-build interval is absent, however many
times the executables ran. Check `distinct_profiles` and `distinct_images`
before attributing a difference to retraining. An ordinary `arena.py` run
has no controlled load label. Keep those runs in their own series.

## Timing variation

For a short comparison, select an export and a fixed number of pairs.
Each pair runs both checkers on the same inputs. Successive pairs reverse
their order to balance warm-up and roughly linear host drift.

```sh
python3 scripts/bench/arena.py --baseline target/before/kefir --checker target/after/kefir \
  --exports target/arena-514/exports --results scripts/bench/evidence/arena-514.json \
  --case init --pairs 4 --proof-threads 8 --single-pass --allow-accounting-changes \
  --events instructions:u,l2_lines_in.all:u --output target/paired-init.json
```

An ordinary single run keeps its usual cost. A paired batch verifies every
exit and report, then hashes the fixed corpus once. Every trial starts fresh
checker processes. The JSON retains the measurements, execution order,
per-arm sample standard deviations, and approximate two-sided 95% intervals
for the mean paired difference and the geometric mean percentage change.
Intervals for counts per second use each trial's own elapsed time. With a
single pair the interval is `null`. Counts that include zero have an
absolute difference only. To assess an elapsed-time target, use
`suite.elapsed_seconds.candidate_mean_ci95`. This two-sided interval
estimates the candidate's mean from the same timed runs. The paired
difference answers how much the change saved.

When several builds share a control, append `--also NAME CHECKER` for
each extra build. For example, add `--also fat-lto target/fat-lto/kefir`
to the command above. Each block measures the control once and each
candidate once. The first two blocks run in opposite orders. Later block
pairs rotate the starting configuration. With two candidates and two
blocks, this gives six fresh suite runs, saving two control runs.
Each interval pairs a candidate with the control from its own block.
Comparisons that share that control are correlated. Each interval covers
one comparison. Selecting the fastest of several builds can overstate
its gain, so confirm a selected change in a fresh comparison with its parent.
An extra build inherits the host environment and can take its own
allocator settings after the executable path, as `KEY=VALUE` arguments.

To compare scheduling on one executable, pass it as both `--baseline`
and `--checker`. Use `--concurrency NAME FILES THREADS` to override the
process and proof worker counts for one arm, including an `--also` arm.
Keep controlled runs separate from measurements of the default policy.
Reproducing the [older two-queue experiment](PERFORMANCE-RETROSPECTIVE.md#what-did-a-third-reader-change)
requires the [archived runner](https://github.com/SaveTheRbtz/kefir/blob/8efc8e5/scripts/bench/arena.py).

Omit `--case` to measure the whole suite. Its wall-time interval uses
independent repetitions of the entire concurrent pool. Per-export intervals
describe those exports under the selected concurrency. Choose the number of
pairs before timing. The paired Student intervals assume independent blocks
and approximately normal differences (log ratios for percentages). With
few pairs they can be wide. Local repeats can screen a change cheaply. A
claim about the full-suite timing effect needs full-suite measurements.
[NIST paired confidence intervals](https://www.itl.nist.gov/div898/handbook/prc/section3/prc312.htm)

`suite.process_pool` reports the mean number of concurrent checker commands
and the integral of unused process slots in slot-seconds. Both use the
export durations already present in saved reports. New reports also record
each command's start relative to the pool and give the time the last checker
ran alone after its peers finished. These intervals cover process launches
and waits, including the per-checker perf wrapper when enabled. They measure
process overlap. A single checker may itself use several proof workers.
`seconds_from_last_finisher_start` measures from the launch of the last
checker to return until all reports are verified. This bounds the saving
from changing only that invocation once it starts. Equal return times use
the later start. Work that delayed the launch belongs to an earlier interval.

When child CPU time and the runner’s list of logical CPU IDs are available,
`cpu_service_floor_seconds` divides that service by the number of distinct
IDs. `elapsed_minus_cpu_floor_seconds` gives the most that perfect occupancy
could recover at fixed service under that CPU grant. A negative difference
points to a clock, service-population or CPU-grant mismatch to investigate.
Each block uses its own clocks before the runner estimates uncertainty.
These calculations also work on saved runs.

For paired runs with the same CPU mask and positive `instructions:u` or
`instructions` totals, `suite.elapsed_change_seconds` splits the mean wall
change into seconds from instruction count, CPU time per counted instruction
and elapsed time outside the CPU service floor. Negative values save time.
The three means add to the paired difference in seconds. Their 95% intervals
are correlated and cannot be added. The last term includes competing work.
Use the [timeline](#proof-timelines) to investigate it.

Did each proof get cheaper, or did the costly proofs account for less
of the work? In paired runs, `suite.event_changes` divides each change in
total events into three contributions, in the event's own units (ms for
`task-clock`).

* `instruction_count` measures the effect of changing the total instruction count.
* `instruction_mix` measures the shift in each export's share of those instructions.
* `within_case_rate` measures changes in events per instruction on the same exports.

For example, if a change removes work mostly from cache-friendly proofs,
the remaining instructions can average more cache misses even when every
proof's miss rate stays fixed. In that case only the first two terms move.
`pooled_rate` sums the last two contributions. Each product difference
uses the average of one factor times the change
in the other, in both directions. Sum within each pair before estimating
95% intervals. Missing case counts, totals that fail to reconcile or
zero instruction counts on an export disable the split for that event.

To check whether a change also helps outside Mathlib, pass `--case mathlib`
when analyzing complete paired runs. Under each event, `selected_cases`
and `other_cases` report how much each group contributed to those same
three terms. Both use the whole suite's instruction count. The group means
add to the suite means. Their confidence limits need not add. Compare
`within_case_rate` for the two groups before attributing a faster suite
to cheaper operations across proofs. The split requires at least one
export in each group.

To pool independently collected batches or reanalyze saved single runs,
use `python3 scripts/bench/variation.py --batch target/paired-init.json`
or pass `--pair before.json after.json` once per measured pair. Supply each
observation once. Keep hardware, allocator, affinity, flags and counter
sets consistent within each arm. Earlier reports may omit host metadata.
Pass `--arm fat-lto` to reanalyze that named candidate from a saved batch.
For successive builds in the same batch, pass both names, for example
`--reference-arm finite --arm fat-lto`. The estimate uses their measured
ratio within each block and includes a confidence interval for that change.

An executable used in several campaigns can contribute more observations
to its absolute time, instruction and bandwidth estimates. Select its arm
in each batch, even when the other checkers in those batches differ.

```sh
python3 scripts/bench/variation.py \
  --repeat-arm candidate target/first-batch.json \
  --repeat-arm baseline target/second-batch.json
```

Add `--run path/to/run.json` for a standalone observation. The executable
hash, checker settings, reported environment, export order and counters
must agree. Older reports list any missing configuration fields in
`unrecorded_settings`. Check those settings against the launch records
before interpreting a pooled interval. Supply each independent run once.
The 95% interval for absolute time is `suite.elapsed_seconds.mean_ci95`.
Estimating the effect of a change still uses both builds from each matched block.

To check whether two edits save the same work, include all four builds in
each block. Vary the execution order. Pass the reports in the same logical
order every time, with neither edit, the first alone, the second alone and
both together.

```sh
python3 scripts/bench/variation.py --case mathlib \
  --cross 1/base.json 1/first.json 1/second.json 1/both.json \
  --cross 2/base.json 2/first.json 2/second.json 2/both.json
```

For a saved batch use `--batch runs.json --cross-arms baseline first second both`
with the four actual arm names. `without_second` and `with_second` give the first edit's effect in the
metric's original units. `interaction` subtracts the former from the latter
within each block. For example, saving 5 seconds alone and 2 seconds with
the second edit gives +3 seconds. The interval uses variation across
blocks and is absent with one block. See the [Arena examples](PERFORMANCE-RETROSPECTIVE.md#do-independent-choices-save-independent-amounts-of-work).

To see whether an improvement travels to other proofs, choose the exports
that motivated it. Run the entire suite and select the group during analysis.
Include `task-clock` in the runner's `--events` list for CPU time by export.

```sh
python3 scripts/bench/variation.py --batch target/paired.json \
  --case init --case perf/grind-ring-5
```

`selected_cases` covers the named exports. `other_cases` covers the rest
when the selection leaves any. Each group sums the counters inside each
run before estimating variation across runs. Both groups share the machine
and the scheduler. Use an independent workload to check generalization.

* `task_clock_seconds` measures CPU time across all checker threads.
  Linux perf supplies the raw `task-clock` count in milliseconds. The
  suite's child CPU time also includes the profiler processes.
* `summed_checker_seconds` adds durations, including overlap between
  exports. Use `suite.elapsed_seconds` for wall time.
* When start times are available, `timeline_seconds` splits suite wall
  time into four parts. `before_first_start` precedes the group's first
  check. `in_flight` counts time with one or more checks in the group
  open, including waits. `between_checks` counts gaps and
  `after_last_finish` measures the remaining tail. For example, two
  10-second checks that overlap by 6 seconds occupy 14 seconds. Each
  group partitions the same run, so read the groups separately.

For paired runs, `suite.case_reversals` lists exports whose omission alone
would reverse the sign of the mean change in instructions or CPU time.
An empty list means no reversal. A missing event means the per-export
counts could not be reconciled with the suite. This is a sensitivity check.
Keep all exports in the result and use `--case` to inspect both intervals.

To test whether a change closes a meaningful part of the gap, choose the
target and fraction **before** measuring. For example, to ask for a quarter
of the distance from the baseline to 60 seconds, run

```sh
python3 scripts/bench/variation.py --batch target/paired.json --target 60 0.25
```

`suite.target_margin` reports seconds ahead of that mark. At 100 s baseline
the mark is 90 s, so 88 s gives +2 s. A wholly negative interval means the
candidate fell short, even if it got faster. The mark interpolates between
the two times, so use a fraction of 1 to check the absolute target when
the baseline already meets it. With the same recorded CPU mask and child
CPU time in both arms, the report also tests the CPU service floor at
full occupancy. The elapsed result determines whether the goal was met.

Three full runs of the same eight-worker PGO checker at `5b3eac3`
used two concurrent processes on CPUs 0–7 with tuned mimalloc. The
following values are means ± sample standard deviations across those runs.

| Measurement | Full Arena (278 exports) |
| --- | ---: |
| Wall time | 269.1 ± 16.5 s |
| Retired user instructions | 2,552.030 ± 0.014 billion |
| L2 fills | 5,616.8 ± 42.3 GiB |
| Dirty L2 evictions | 2,213.5 ± 21.9 GiB |
| Local DRAM demand reads | 402.6 ± 15.8 GiB |
| Local DRAM demand reads per second | 1.498 ± 0.034 GiB/s |

The historical comparisons below give individual full-suite observations
unless a repeat count is specified. A single observation per configuration
leaves its run-to-run uncertainty unknown.

## Evaluator hash

Build with `--features short-graph-hash` to use a shorter integer hash in
the evaluator’s exact maps. In a two-worker full Arena run this reduced
instructions by 1.76% and increased L2 fills by 12.11%. Same-core Cedar
repeats measured 1.78% fewer instructions and 5.11% more L2 fills. The
default uses the original hash. On SSE4.2 targets this feature also uses
CRC32C for evaluator tuple keys. In a separate 278-export A/B run this
removed 30.40 billion retired instructions (1.08%), including 16.87
billion on Mathlib. Every hash hit requires exact key equality.

## Evaluator memory budget

A worker retains a completed graph only when its allocated storage,
generated levels and header fit the cache limit in the resource profile
and leave enough room for a second working set of equal size. This is
an admission check. Only allocated bytes count against the budget.
Earlier measurements that specify `large-graph-cache` used a fixed
512 MiB quota. Current builds use the same policy in every configuration.

To measure parallel proofs, add `--proof-threads 4` to the benchmark
command. Each checker process uses that many proof workers on eligible
files. The report records both the process and proof-worker settings.

## Library-independent PGO and allocator tuning

At checker revision `0861e9d`, three serial-checker configurations freshly
checked all 278 exports at Arena revision `0dd088221d2a`. Two processes
ran concurrently on the Core i5-10210U with `--single-pass` and the
allow-all axiom policy. Both builds used Rust 1.95.0, native release code
and the `short-graph-hash,large-graph-cache` features.
`scripts/pgo/build.sh --synthetic` trained the compiler on generated proof
terms. The allocator comparison used the same PGO executable for both runs.
All three produced identical verdicts, diagnostics and resource accounting.

| Input | Native + mimalloc (B instructions) | PGO + mimalloc (B instructions) | PGO + jemalloc (B instructions) |
| --- | ---: | ---: | ---: |
| Init | 51.563 | 49.673 | 49.818 |
| Cedar | 137.667 | 133.302 | 133.719 |
| Mathlib | 1,386.128 | 1,344.699 | 1,350.063 |
| All 278 | 2,656.921 | 2,581.247 | 2,591.824 |

| All 278 exports | Native + mimalloc | PGO + mimalloc | PGO + jemalloc |
| --- | ---: | ---: | ---: |
| L2 fills (GiB) | 4,267.40 | 4,651.70 | 4,606.48 |
| Dirty L2 evictions (GiB) | 1,908.36 | 1,824.76 | 1,812.33 |
| Local DRAM demand reads (GiB) | 324.28 | 288.80 | 294.32 |
| Local DRAM demand reads (GiB/s) | 0.557 | 0.590 | 0.582 |
| Elapsed on the shared host (s) | 582.2 | 489.3 | 505.3 |

The four perf events ran at 100% coverage on every export. Each cache-line
event counts 64 bytes. The DRAM event measures demand data reads served
by local memory. Input hash verification took another 37.0, 36.2 and
33.8 seconds. The native baseline below gives both allocator configurations.

Training checks each input in serial mode and again with as many proof
workers as the process can use. Set `KEFIR_PGO_PROOF_THREADS=N` to limit
the second pass, or set it to `1` for serial-only training. The parallel
training build uses atomic profile counters.
The generated training uses the selected axiom policy in both passes. With multiple
proof workers, the generated valid input has 2,048 rounds, 10,122,180 bytes
and 21,539 checked declarations, which exercises the 8 MiB worker threshold.
The serial-only profile uses 900 rounds, 4,446,778 bytes and 9,485
checked declarations. Both configurations also check a 26,244-byte input
that rejects after 56 checked declarations.

With four workers per checker at `bd98e28`, serial-only training retired
2,683.332B instructions across all 278 fresh checks. Adding the four-worker
training pass reduced that to 2,667.227B. L2 fills fell from 5,381.61 to
5,280.24 GiB, dirty L2 evictions from 2,142.78 to 2,124.99 GiB, and local
DRAM demand reads from 389.55 to 381.36 GiB. Mathlib retired 1,402.090B
and 1,393.527B instructions respectively. Both runs used the same generated
inputs, native release features, two checker processes and tuned mimalloc.
Their verdicts, diagnostics and resource accounting matched on every export.

### Compiler and CPU selection

`KEFIR_PGO_TARGET_CPU` selects the instruction set for both PGO passes.
Its default is `native`. Use `rustc --print target-cpus` to list targets.
On nightly, `KEFIR_PGO_TUNE_CPU` selects the processor used for instruction
scheduling. For example, the tested pair was `x86-64-v3` and `skylake` on
`nightly-2026-12-10`. The training host must support the selected instruction
set. [rustc target CPU](https://doc.rust-lang.org/rustc/codegen-options/index.html#target-cpu) · [nightly CPU tuning](https://doc.rust-lang.org/nightly/unstable-book/compiler-flags/tune-cpu.html)

The following command reproduces the native Rust 1.100.1 level-2 build
configuration used on the i5-10210U. Install its `llvm-tools-preview`
component alongside the toolchain.

```sh
RUSTUP_TOOLCHAIN=1.100.1 CARGO_PROFILE_RELEASE_OPT_LEVEL=2 \
  KEFIR_PGO_PROOF_THREADS=8 KEFIR_PGO_FEATURES=short-graph-hash \
  sh scripts/pgo/build.sh --synthetic
```

At checker revision `45c862d`, each compiler trained on the generated inputs
with fat LTO and one codegen unit. Changes below are relative to native Rust
1.95.0 at level 3, with paired 95% intervals. Local measurements used four
blocks of Init and grind-ring-5. The full Arena used two counterbalanced
blocks of all 278 exports, two checker processes and eight proof workers.
Each full run matched all 162 accepts and 116 rejects.

| Native build | Local retired instructions | Full retired instructions | Full elapsed time |
| --- | ---: | ---: | ---: |
| 1.100.1 level 3 | +0.243% [+0.237, +0.249] | +0.024% [+0.023, +0.025] | +0.09% [−0.46, +0.64] |
| 1.100.1 level 2 | −0.226% [−0.232, −0.220] | −0.411% [−0.414, −0.407] | −1.21% [−3.64, +1.28] |

## Proof workers and SMT

The Core i5-10210U has four physical cores and two hardware threads per
core. At checker revision `dae2a30`, two concurrent checker processes
each requested four proof workers. The PGO build trained on generated
exports with `KEFIR_PGO_PROOF_THREADS=4`. Each run freshly checked all
278 Arena exports at `0dd088221d2a` with tuned mimalloc and the native
features above. The two PGO runs used the same executable.

| Full Arena measurement | Native, four physical cores | PGO, four physical cores | PGO, all eight logical CPUs |
| --- | ---: | ---: | ---: |
| Retired user instructions (billions) | 2,645.037 | 2,573.242 | 2,573.272 |
| L2 fills (GiB) | 4,800.48 | 5,024.46 | 5,525.53 |
| Dirty L2 evictions (GiB) | 1,990.74 | 2,045.28 | 2,185.75 |
| Local DRAM demand reads (GiB) | 373.64 | 375.24 | 394.06 |
| Local DRAM demand reads (GiB/s) | 0.985 | 1.029 | 1.292 |
| Elapsed on the shared host (s) | 379.4 | 364.7 | 305.1 |
| Subsequent input hash verification (s) | 37.2 | 48.6 | 32.1 |

To reproduce the affinity comparison on this CPU topology, prefix the
Arena runner with `taskset -c 0,2,4,6` or `taskset -c 0-7` and pass
`--single-pass --jobs 2 --proof-threads 4 --allow-accounting-changes`.
All three runs agreed on all 278 verdicts and their resource accounting.
Every hardware counter ran at 100% coverage on every export.

On the same PGO executable, changing to `--proof-threads 8` on CPUs 0–7
took 251.02 and 249.85 seconds (250.43 ± 0.83 s, mean ± sample SD,
two full runs). Mathlib took 240.97 and
240.98 seconds. The first eight-worker run retired 2,585.957B instructions
and read 386.86 GiB of demand data from local DRAM. Compared with four
workers on the same CPUs, all verdicts and diagnostics matched and 11
exports changed their charged work and peak capacity. Both eight-worker
runs agreed on the full reports, including accounting.

During the 249.85-second run the memory controller counted
2,261.51 GiB read and 776.34 GiB written
(9.05 and 3.11 GiB/s). These totals cover the socket during checking.

Two counterbalanced pairs compared the two fixed declaration ranges per
worker with a shared queue. The queue let a worker claim its next contiguous
range after completing the previous one. Both builds used four proof workers
per process, two checker processes, native code and tuned mimalloc. Each
run freshly checked all 278 exports. The intervals are paired 95% Student
intervals on log ratios. Each per-export time includes contention from the
other checker process.

| Input | Fixed ranges, mean s | Shared queue, mean s | Wall time change (95% CI) | Instruction change (95% CI) |
| --- | ---: | ---: | ---: | ---: |
| Cedar | 29.87 | 27.49 | −7.97% [−26.53%, +15.29%] | +0.113% [+0.106%, +0.119%] |
| Mathlib | 245.93 | 247.58 | +0.67% [−1.04%, +2.41%] | +0.0082% [+0.0079%, +0.0086%] |
| All 278 | 253.76 | 253.16 | −0.23% [−3.23%, +2.85%] | +0.1168% [+0.1166%, +0.1169%] |

Across the suite, whole-socket read bandwidth changed by +0.45%
[−14.03%, +17.38%] and write bandwidth by +0.40% [−6.09%, +7.34%].
Both intervals span gains and losses. All four runs agreed with the
published 162 accepts and 116 rejects and had 100% counter coverage.

With eight proof workers, a second experiment used two bounded Crossbeam
queues. Workers claimed a pair of original proof ranges from the first
queue. A worker that found the queue empty could retry a range's unresolved
declarations from the second queue. Each pair kept its own evaluator state.
The control assigned the same ranges directly. Both checkers used native
fat-LTO PGO and tuned mimalloc on the i5-10210U.

| Input | Matched pairs | Fixed ranges, mean s | Two queues, mean s | Wall change (95% CI) | Instruction change (95% CI) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Init and grind-ring-5 | 4 | 5.144 | 5.307 | +3.05% [−3.87%, +10.48%] | +0.481% [+0.478%, +0.483%] |
| All 278 exports | 2 | 234.995 | 235.937 | +0.40% [−4.81%, +5.89%] | +0.3463% [+0.3461%, +0.3465%] |

Batch size mattered in a separate dispatch test with 262,144 items and
eight consumers. A shared queue delivering one item per claim took 7.69
times the dispatch time of static assignment (95% CI 4.00–14.77). With
256 items per packet the ratio was 1.34 (1.01–1.79). Per-worker deques
stealing up to eight of those packets at once gave a ratio of 1.06
(0.81–1.38). Each of the eight matched blocks checked that every packet
was consumed once. [Crossbeam ArrayQueue](https://docs.rs/crossbeam-queue/0.3.14/crossbeam_queue/struct.ArrayQueue.html) · [Crossbeam batch stealing](https://docs.rs/crossbeam-deque/0.8.8/crossbeam_deque/struct.Stealer.html#method.steal_batch_with_limit_and_pop)

For cache-line contention on the i5-10210U, collect
`--events instructions:u,mem_inst_retired.lock_loads:u,mem_load_l3_hit_retired.xsnp_hitm:u`.
The `counts_per_1000_instructions` field gives locked loads and loads that hit
a modified line in another core's cache per thousand retired instructions.
The report divides each run's counters before estimating its mean and paired
confidence interval. For a group of exports it sums both counters before
dividing. The instruction counter must have the same PMU and event modifiers,
and a positive count in each observation. Reanalyzing saved runs with
`variation.py` uses their original counters.

## Native baseline

The December 2026 run used the Intel Core i5-10210U, Rust 1.95.0, glibc 2.44
and 13,036,233,018 bytes of original input. All 278 checks matched the reference,
including accounting, with 162 accepts and 116 rejects. The PGO build trained
on Init.Data.List and two small Arena cases, `gf3-matrix-product` and
`grind-field-kernel-cancel`. The eight complete library and application exports
were held out. [Pinned Arena revision](https://github.com/leanprover/lean-kernel-arena/tree/0dd088221d2a36ce0479ee4652ca35a09a16cb97)

| Release build and allocator | User instructions (trillions) | Sum of checker times (s) | Largest peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| Native, glibc | 3.50241 | 956.9 | 2,143 |
| PGO and bounded AVX2, glibc | 3.26174 | 934.5 | 2,140 |
| PGO and bounded AVX2, jemalloc | 3.27307 | 864.2 | 2,680 |
| PGO and bounded AVX2, mimalloc | 3.25559 | 853.3 | 2,963 |

These measurements ran one checker at a time. For the eight largest workloads
the table uses the first sample where sibling CPU load stayed under 10% and
mean load on the other cores stayed under 15%. The first-pass time sums were
956.9, 934.5, 879.3 and 948.0 seconds, respectively. The mimalloc Mathlib
check alone took 438.4 seconds. Commit messages give the instruction-count
delta against each change's parent.

A second full run used four independent PGO checkers with tuned mimalloc on
the shared host. All 278 reports matched, including accounting. It retired
3,255,458,300,657 user instructions in 1,363.7 seconds of elapsed time.
Per-checker counters totaled 7,549.6 GiB of L2 fills, 2,633.5 GiB of modified
L2 evictions and 503.1 GiB of demand data reads served by local DRAM, at
100% counter coverage. These correspond to 5.54, 1.93 and 0.37 GiB/s over
the suite. The DRAM event excludes prefetches and writes. This measurement
verified the input hashes before timing. The current runner verifies them
afterward.

The jemalloc 5.4.0 run set `MALLOC_CONF=abort_conf:true,background_thread:true,metadata_thp:auto,dirty_decay_ms:30000,muzzy_decay_ms:30000`
with `LD_PRELOAD` pointing to `libjemalloc.so.2`. The mimalloc 3.7.1 run set
`MIMALLOC_PURGE_DELAY=-1 MIMALLOC_ALLOW_THP=2 MIMALLOC_ARENA_EAGER_COMMIT=1`
with `LD_PRELOAD` pointing to `libmimalloc.so`. [jemalloc tuning](https://github.com/jemalloc/jemalloc/blob/5.4.0/TUNING.md) · [mimalloc environment options](https://github.com/microsoft/mimalloc/blob/v3.7.1/readme.md#environment-options)

For a paired allocator comparison, pass the same executable to both
`--baseline` and `--checker`. Add the following options to the paired
command above, using the installed library paths on the measurement host.
Each arm inherits the runner's environment, then applies its own overrides.
The report records the effective allocator settings for both arms.

```sh
--baseline-allocator-env LD_PRELOAD=/path/to/libmimalloc.so \
--baseline-allocator-env MIMALLOC_PURGE_DELAY=-1 \
--baseline-allocator-env MIMALLOC_ALLOW_THP=2 \
--baseline-allocator-env MIMALLOC_ARENA_EAGER_COMMIT=1 \
--allocator-env LD_PRELOAD=/path/to/libjemalloc.so.2 \
--allocator-env MALLOC_CONF=abort_conf:true,background_thread:true,metadata_thp:auto,dirty_decay_ms:30000,muzzy_decay_ms:30000
```

The same eight-worker PGO executable checked Init in four pairs and
all 278 original exports in two pairs on the i5-10210U. Each pair used
both allocator configurations above. The full suite ran two checker
processes concurrently. Entries show the change from mimalloc to jemalloc
and its paired 95% interval.

| Measurement | Init | Full Arena |
| --- | ---: | ---: |
| Wall time | +1.14% [−1.61%, +3.97%] | +0.31% [−0.15%, +0.77%] |
| Retired instructions | +0.272% [+0.265%, +0.278%] | +0.463% [+0.354%, +0.573%] |
| L2 fills | +0.20% [−0.75%, +1.15%] | +0.93% [−1.86%, +3.80%] |
| Dirty L2 evictions | −0.97% [−1.34%, −0.60%] | −1.69% [−3.12%, −0.24%] |
| Local DRAM demand reads | −1.59% [−2.58%, −0.60%] | −1.29% [−3.27%, +0.75%] |
| Socket read bandwidth | −2.11% [−3.45%, −0.75%] | −3.59% [−13.83%, +7.87%] |
| Socket write bandwidth | −5.42% [−7.44%, −3.35%] | −5.80% [−9.91%, −1.51%] |

The same observations give these 95% intervals for each allocator's mean wall time.

| Workload | Tuned mimalloc | Tuned jemalloc |
| --- | ---: | ---: |
| Init, four runs per allocator | 5.46 s [4.71, 6.21] | 5.52 s [4.85, 6.19] |
| Full Arena, two runs per allocator | 248.36 s [234.05, 262.66] | 249.12 s [235.92, 262.32] |

All four full runs matched 162 accepts and 116 rejects. Socket events include other host traffic.

### Top-down CPU analysis

Collect the four Intel top-down categories together during a fresh check.
Repeat the command on the same executable and export to estimate variation.

```sh
IN=target/arena-514/exports/mathlib.ndjson perf stat --metric-no-group \
  --metric-no-threshold -M tma_frontend_bound,tma_bad_speculation,tma_retiring,tma_backend_bound \
  -- target/pgo/kefir --single-pass --proof-threads=8 --axiom-policy=allow-all-declared-axioms
```

The eight-worker generated PGO checker before fat LTO became the default
ran each export alone on the i5-10210U with tuned mimalloc. Entries show
mean percent of pipeline slots and two-sided 95% Student intervals across
fresh runs. Minimum event coverage was 57% on both workloads.

| Category | Init, four runs | Mathlib, two runs |
| --- | ---: | ---: |
| Front-end bound | 32.94 [32.58, 33.29] | 33.46 [33.05, 33.87] |
| Bad speculation | 16.55 [16.45, 16.65] | 16.051 [16.049, 16.054] |
| Retiring | 31.62 [31.46, 31.77] | 33.90 [33.50, 34.30] |
| Back-end bound | 18.89 [18.67, 19.12] | 16.59 [15.77, 17.40] |

Three 30-second Mathlib `perf c2c` samples across the allocators recorded
365,290 memory samples with zero local or remote HITM loads. The run-owned
atomic lookup already uses relaxed ordering.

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

The [worked examples](PERFORMANCE-TIMELINE.md) trace an early gap to the export queue and a late one to proof scheduling. They include the separate timing and counter runs used to decide whether to change either policy.

Start each performance investigation with a fresh scheduler trace. Repeat it for the proposed change. Use the same checker, input set, worker policy and allocator as the ordinary measurement. Measure the primary endpoint again without recording. The tracer consumes CPU and the act of recording can change scheduling.

After rendering both directories, create a side-by-side report with links to the busiest threads during gaps.

```sh
python3 -B scripts/bench/timeline.py compare target/proof-before target/proof-after \
  --html target/comparison.html
```

Keep the page beside its recording directories. The links use the time range of each gap within its own run. The report checks the recorded workload, results and CPUs before writing a new file. Use the same build of the renderer for both inputs. To reconcile elapsed seconds, divide scheduled CPU-seconds, gaps with visibly ready work and the remaining shortfall by the logical CPU count. The three terms sum to elapsed time apart from rounding. The physical-core gap and last-worker shares overlap those terms and should never be added to them.

### Linux

```sh
python3 -B scripts/bench/timeline.py record target/proof-before \
  --checker target/pgo/kefir --exports target/arena-514/exports \
  --results scripts/bench/evidence/arena-514.json --allow-accounting-changes
python3 -B scripts/bench/timeline.py render target/proof-before
```

Use a fresh directory for each capture. Append `--case std` to the recording command for a short check. The command accepts the single-run options from [arena.py](arena.py), including repeated `--allocator-env` options. It records just that command and its descendants. Linux perf needs permission to sample context switches and the user CPU clock. Keep symbols in the optimized executable and leave it in place until rendering finishes. Kernel symbol restrictions can hide wait sites. Keep raw traces local, as they can include paths and addresses.

Look first at **Global gap**. Red shows the shortfall. Amber shows gaps with visibly ready work. Hover to see both counts. At each scheduler transition, subtract the running checker threads from the logical CPU count. Attribute up to the number of ready threads to amber and the remainder to red. Average those values over each displayed bin. The lane stays global when you select one export. A gap in the selected threads with a flat zero in this lane is covered by other checker work. Other processes, missing wakeups and the recorder itself can affect the interpretation.

On Linux, click a **Last worker** button to zoom to the interval between the final two worker finishes for that export. The first number measures elapsed time. The second ranks the workers by their share of global shortfall during actual dispatches, including any migrations. Divide each instant's shortfall equally among running threads. Ignore time waiting for I/O, locks or dispatch. Treat the result as a clue about where spare capacity overlaps a worker. The command `python3 -B scripts/bench/timeline.py compare target/proof-before target/proof-after` shows the two measures separately. The Windows collector lacks worker roles, so it reports global shortfall only.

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

### Do the waits overlap a shortage of work?

Expand **Waits across the full run**. Compare thread time with empty CPU time that coincided with the wait. The latter counts at most one waiting thread per unfilled slot, after allowing for visible ready work. Exclude time before the first dispatch. The combined overlap uses all waiters together. Adding individual rows could count the same slot several times.

Each button selects the export and zooms to the wait that spent the most time overlapping a shortfall in that row. Hover for the thread ID, site and interval. Check what the other threads were doing during the wait. For example, a parent can be waiting for a child to finish the only remaining proof. Waking that parent would give it nothing useful to do.

The renderer writes `wait_overlap` to `summary.json`. Windows reports one thread class. Linux infers roles from the thread that created each task. A blocking stack can include wake-to-dispatch delay on Linux. Unknown sites stay separate. A thread spinning on a lock appears as running, so examine CPU samples too. See the [wait study](PERFORMANCE-TIMELINE.md#how-much-worker-synchronization-coincides-with-empty-slots).

### What runs when every CPU is busy?

Use the sample filter to see **All CPUs running**, **Gap covered by ready work** or **Unfilled gap**. The last choice includes mixed intervals where ready work covers only part of the deficit. The filter changes the dots and symbol counts. It leaves the scheduling lanes and utilization totals in view. The classification uses all checker processes even when you select one export. Copy **Link to interval** to revisit the same time range in the local HTML file.

The renderer writes the same breakdown to `samples_by_occupancy` in `summary.json`. It joins sorted sample timestamps to scheduler intervals before drawing, taking the state at the inclusive start and excluding the end. Points outside the recorded window stay separate. A high share of samples at full occupancy suggests a place to reduce CPU demand. During a shortfall, ask whether work on the remaining thread could start sooner or split across idle cores. Inspect the call path and test the hypothesis with independent timing and counter runs.

### Which path called the evaluator?

On hardware with [perf last branch record support](https://man7.org/linux/man-pages/man1/perf-record.1.html), append `--lbr-cycle-period 37000009` to the Linux recording command. This replaces the CPU clock dots with samples of user cycles. Keep the scheduler trace and the same optimized checker. Use a separate run for L3 misses. The supplied period is an example for this Intel host. Check `perf evlist -v -i target/proof-before/perf.data` for the cycle period and branch stack. Rendering checks that the samples have the requested period and that some have resolved Kefir callers.

Select **Matched stacks** in the caller menu to check coverage. Pick a function to see every sample where it is a visible caller, including through intervening frames. **Nearest of two kernel callers** answers a different question. Starting just above the sampled instruction, find the first resolved caller from `kernel::infer` or `kernel::defeq`. Classify the point once. **Neither visible** includes truncated and unresolved histories. These three options partition the current selection. Use the occupancy filter and zoom without changing the caller choice.

Leave **All callers** selected to see both counts for each hot location. The first row looks through three resolved Kefir callers. The second uses all visible callers. Amber flags a reversal between inference and comparison. Hover the location for the five most frequent nearest callers. Zoom or select an export to see if the reversal persists.

The last branch history is finite. Inlining, tail calls and unresolved addresses can hide frames. Retain unknown leaf samples in the denominator. Treat a visible caller as a lead and compare against a [shorter history](PERFORMANCE-STUDIES.md#would-a-shorter-trace-change-the-proposed-rewrite) before choosing which code to change.

### Which loads coincide with a busy interval?

On Intel hosts with the `mem_load_retired.l3_miss` event, append `--l3-miss-period 65537` to the Linux recording command. This requests one sample every 65,537 qualifying user loads. Select **L3 misses** in the viewer to keep the export, thread and time selection fixed while switching the dots, histograms and location list. Each histogram scales to its own busiest bin in this mode. Hover a dot for its CPU, symbol and offset. Keep the same executable for disassembly. Other machines may require a different event.

The [perf precision modifier](https://man7.org/linux/man-pages/man1/perf-list.1.html#EVENT_MODIFIERS) `pp` requests zero skid. Verify the instruction at the reported offset. Disable the call chain on just this event. In a calibration capture, the first stack frame pointed at the test at `small_application+0x8f4` while the event IP pointed at the load at `+0x8f1`. The viewer uses the event IP and keeps CPU-clock and wait stacks separate.

Check `throttle_events` in the summary. This is a recording-wide count for all event types, including the runner. A missing count means the installed perf did not report usable statistics. Even the clock alone can trigger throttling. Choose a period using a separate event count and CPU time, increase it if necessary, and check the sample totals against those counters. Treat dots as locations to investigate. Never infer stall time, bandwidth or exact event counts by multiplying by the period.

In [two traces](evidence/timeline-loads.csv) of Std, Init and Reachability on the i5-10210U, a sequence-table load in `small_application` accounted for 136 of 1,883 L3 miss samples in the control and 139 of 1,877 in the experiment. The second build treated an empty bucket as a zero tag and compared the tag once. Disassembly confirmed that the separate emptiness branch disappeared. The load remained. On Std the control produced 1,101 samples against about 1,125 expected from separate counters. The original estimate of 1,716 used a requested period of 65,537. The event actually used 100,007.

Always compare `requested_load_period` and `load_period`. The event name can retain the request even when the processor event alias applies a different default. Pass [the explicit count](https://man7.org/linux/man-pages/man1/perf-record.1.html) as well, then read [the period field](https://man7.org/linux/man-pages/man1/perf-script.1.html) of the recorded samples. The viewer displays the effective value and flags differences. To check even an event with no samples, run `perf evlist -v -i target/proof-before/perf.data` and inspect `sample_period` for each event.

In the [calibration checks](evidence/timeline-period.csv) on Std and Init, requesting 262,147 through the event name alone also recorded 100,007. With the explicit count, `perf evlist` and the samples agreed at both 65,537 and 262,147. The switch period remained 1 and the CPU-clock period remained 10,000,000 ns. The two new captures produced 2,619 and 654 load samples. Each number describes one recording. This checks the rate setting. Sampling can still be biased.

Use [four separate counter pairs](evidence/timeline-bucket.csv) per file to check the hypothesis. In order AB, BA, BA, AB, with B the single tag comparison, branch misses fell 0.89% [0.75%, 1.03%] on Std and 1.07% [0.63%, 1.50%] on Init. User instructions rose 0.097% [0.095%, 0.098%] and 0.120% [0.115%, 0.125%]. L3 misses changed by −0.09% [−1.14%, +0.97%] and +0.04% [−1.34%, +1.43%]. Elapsed time with counters changed by −1.34% [−3.43%, +0.81%] and −0.10% [−3.96%, +3.91%]. Intervals use paired log ratios and Student's t at 95%. Keep the common lookup until there is stronger evidence that a specialization saves time.

### Which declaration kept a thread busy?

If a gap points to a worker, repeat the recording on that export using the optional `introspection` build on 64-bit Linux. Use the same features, allocator and thread policy as the original recording. For example, the native synthetic PGO experiment uses

```sh
KEFIR_PGO_FEATURES=short-graph-hash,introspection \
  KEFIR_PGO_PROOF_THREADS=auto CARGO_TARGET_DIR="$PWD/target/probe" \
  sh scripts/pgo/build.sh --synthetic
KEFIR_PROOF_SPANS=1 python3 -B scripts/bench/timeline.py record target/attempts \
  --checker target/probe/pgo/kefir --case reachability \
  --exports target/arena-514/exports --results scripts/bench/evidence/arena-514.json \
  --allow-accounting-changes
python3 -B scripts/bench/timeline.py render target/attempts
```

The [marker](../../src/check/environment/kernel/markers.rs) reads the same monotonic clock as perf. It reports value-kernel attempts lasting at least one CPU sampling period (10 ms of elapsed time), including unsuccessful attempts. Click a declaration to select its export and zoom to that attempt. The strip below a thread tracks the full attempt. Hover for its mode, name ID, number of prior entries, steps, elapsed time and **scheduled time** on that thread. The renderer intersects the attempt with dispatch slices across migrations. A slow attempt can have little scheduled time. Check both values before changing the algorithm.

The label is a single-line suffix of at most 192 bytes read from the active name table. Name IDs are internal to one run. Multiple workers can try parts of the same declaration, and a miss can be followed by a successful retry. These are partial observations of checking, so never use them to count completed declarations. The environment variable has no effect on ordinary checker builds. Keep introspection builds out of release comparisons.

Use **share of shortfall** to find attempts that run when little other work is visible. With `C` logical CPUs, `R` checker threads running and `Q` visibly ready, divide `max(0, C − R − Q)` equally among the running threads. Integrate each attempt's share while it runs. Leave time with no running threads unassigned. The units are spare CPU-seconds. This is a ranking heuristic. A high share can point to a serial predecessor, uneven partitions or an empty queue. It cannot predict time saved. Switch to **scheduled time** to look for large amounts of work even when other threads cover the interval.

For example, among the [six busiest attempts per export](evidence/lanes-named-longest.csv) in one three-file trace, a 3.804 s con-leche attempt overlapped just 0.0009 CPU-s of shortfall by this measure. Four Reachability attempts lasting 0.47–0.92 s each accounted for 14.50 CPU-s together. Three ran on the same worker. Look at the surrounding core and queue lanes before changing the partitioner.

Measure the observer too. On the Intel host, [four pairs per export](evidence/timeline-observer.csv) switched markers off (A) and on (B) within the same optimized introspection image, without perf. Paired log ratios gave −0.48% [−1.88%, +0.95%] on Reachability and +0.22% [−5.07%, +5.80%] on Std (95% Student intervals). Both modes returned identical reports. These intervals cover only the incremental cost of the markers in that build.

### Windows

Compile a separate diagnostic collector in an x64 developer prompt with ETW and instruction counters available. The collector shares the [Windows measurement code](windows/instructions.cpp) and adds dispatch events, thread wakeups and processor topology only to this build. Run the short diagnostic with the same optimized checker. Supply the paths of a checker and a selected input in `CHECKER` and `PROOF`.

```bat
cl /nologo /O2 /std:c++17 /EHsc /DKEFIR_TIMELINE /Fe:timeline.exe scripts\bench\windows\instructions.cpp advapi32.lib ole32.lib
py -3 -B scripts\bench\timeline.py record-windows target\proof-win --collector timeline.exe --checker "%CHECKER%" --input "%PROOF%" --expected accept
py -3 -B scripts\bench\timeline.py render target\proof-win
```

This is a single-pass check with all declared axioms allowed. The collector checks for lost events and caps event payload at 128 MiB before writing only the target's records. Its additional storage makes it suitable for a focused reproduction. Keep the ordinary collector for multi-hour runs. The platform checks and instruction counter selection are those of the [Zen 3 comparison](#zen-3-comparison).

### Inspect a running Windows checker

When a long check settles into a stable set of threads, sample it in place. In a developer PowerShell session with ETW privileges, supply the process ID, full path to its checker executable and matching `kefir.pdb`. Use a new output directory. This [live collector](windows/live.cpp) starts and stops its own short ETW session. It does not change the checker or request instruction counters.

```powershell
cl.exe /nologo /O2 /std:c++17 /EHsc /Fe:live.exe scripts\bench\windows\live.cpp advapi32.lib ole32.lib
scripts\bench\windows\live.ps1 -ProcessId $checkerPid -Checker $exe -Symbols $pdb -Directory target\live -Collector .\live.exe
```

Render on a machine with `llvm-symbolizer` on the path. Put the captured image and its `kefir.pdb` together, then run `python3 -B scripts/bench/timeline.py render target/live --image path/to/kefir.exe`. Only the small recording directory and those two build artifacts need to move. [Symbolization](https://github.com/SaveTheRbtz/kefir-proofiler/blob/main/live.py) checks both file digests. Switch between **CPU time** for the first Kefir inline frame and **Enclosing function** for the outermost frame at the same sample IP. This groups inlined helpers without unwinding a call stack. Offsets outside the checker image are recorded as zero. See the [five live GRH captures](PERFORMANCE-PARALLEL.md#where-does-the-full-grh-run-spend-its-serial-time).

To identify a serial retry while it is still in progress, launch a separate `introspection` build with `KEFIR_PROOF_SPANS=1`. Redirect that checker's standard error to a fresh UTF-8 log, for example with `cmd.exe` redirection. Add `-RepairLog D:\traces\checker.stderr` to the live command. The [marker](../../src/check/environment/kernel/markers.rs) brackets ordinary verification of a missed frozen declaration. The log can include declaration names, so keep it private.

The collector looks at the most recent repair record in the last 64 lines before and after the ETW window. It uses the ordinal and bounded name suffix as a label only when both records match, the PID matches, the start is within this process lifetime and there is no visible end record. The label is a diagnostic hint. ETW supplies the times. A missing label can also mean another phase, a busy log or an uninstrumented build. This option cannot recover names from earlier recordings. Leave it out of benchmark runs.

The default window is eight seconds. Use `-Milliseconds` for 100–30,000 ms. The collector filters [sampled profile events](https://learn.microsoft.com/en-us/windows/win32/etw/sampledprofile) and switches to selected threads. It fails on buffer loss or a change in the observed thread set. A first switch out establishes where the thread was running at the start. A last switch in can extend to the end. An unobserved sleeper has no lane. A sample without a corresponding dispatch, including a thread running throughout with no switch, prevents rendering. Try a longer capture in that case. A live window carries neither a verdict nor whole-run counter data. Record the extra profiling when reporting the run.

### Which caller reached the hot instruction?

Add `-Stacks` to the live command for a short diagnostic. This enables [stack walks for profile events](https://learn.microsoft.com/en-us/windows/win32/api/evntrace/nf-evntrace-tracesetinformation) in that ETW session. It can cost CPU on the rest of the machine too. Only checker image offsets for the requested PID and threads are retained. Leave this off for timing.

Match each [StackWalk event](https://learn.microsoft.com/en-us/windows/win32/etw/stackwalk-event) to its sample by original timestamp, thread ID and first retained instruction pointer. A kernel sample can come with a separate user stack. Reject ambiguous matches and keep unmatched points in the complete sample count. Resolve one byte before each return address to identify the call site. Symbols after an arrow indicate an inline location within the enclosing function.

Select **Matched stacks** to see coverage or pick a caller to filter the CPU samples. The menu counts each call site at most once per stack, including recursive calls. The counts cover the complete recording. The location list below the lanes follows the selected interval and occupancy filter. Hover a dot to see its nearest callers. Missing, truncated or inlined frames can hide calls. See the [GRH result](PERFORMANCE-PARALLEL.md#which-comparison-is-running).

### Read the result

Open `timeline.html` locally. No server or external assets are needed. Keep `summary.json` with the experiment. The ranked worker windows group the gaps between team changes. Use `python3 -B scripts/bench/timeline.py compare target/proof-before target/proof-after` for side-by-side totals and the interval between the last two worker finishes in each large export. The comparison checks that both traces cover the same workload and CPU set. Compare the scheduled seconds to OS CPU service when available. Clock boundaries, interrupts and sampling affect this cross-check.

1. In the overview, **look for a gap on all siblings of a core**. Each CPU lane shows scheduled checker threads. Colors identify exports. A blank may contain other system activity. The gap buttons jump to the five longest uncovered physical-core intervals in the current selection. Drag to zoom, wheel to change scale, hover for evidence and double-click to reset the range.
2. Select an export to see its threads. Follow the last finishing worker backwards. Compare the start of worker service, the last two finishes, actual CPU service per worker and elapsed time in the file. The Linux labels follow the process, the checker thread it starts and that thread's children. They describe ancestry. The CPU sample rows show locations observed during user-mode sampling, grouped by the first visible Kefir symbol in each stack. The samples can miss inlined and short operations.
3. Distinguish **preemption, blocking and missing work**. Linux preemption marks a ready thread. On a voluntary switch, the kernel call chain can identify a futex, page wait or timer. Its interval ends at dispatch, so it includes any delay after wakeup. A read syscall alone does not establish an I/O wait. Windows can split the off-CPU interval at a ReadyThread event. Unattributed waits remain visible. A long join on a coordinator can overlap useful service on every worker.
4. `capacity_gap_s` counts unoccupied logical CPU-seconds. `gap_with_ready_s` integrates the smaller of unoccupied lanes and observed ready threads at each instant. They may have different priorities or eligibility. `full_core_gap_s` counts a physical core only while **all** its logical CPUs lack checker work. Thread-seconds can overlap. None of these sums is a wall-time prediction. Change one scheduling decision, repeat the trace and check both the gap and the verified finish.
5. Look at **shortfalls** to find periods when even dispatching every visibly ready thread would leave CPUs unoccupied. For each interval between events, multiply its duration by the positive part of CPU count minus running and visibly ready threads. Add adjacent intervals until the deficit disappears. The twelve largest intervals in `summary.json` include the busiest threads and sampled functions. Click a ranked interval to inspect it across the entire run. A migration takes no time if its two edges share a timestamp. Wakeups missed by the recorder can exaggerate this measure. A thread running through a gap can be useful work, even when the gap is caused by a different thread.

The layout follows [Nsight Systems](https://docs.nvidia.com/nsight-systems/UserGuide/index.html) in lining up work queues and CPU activity on one time axis. The distinction between waking up and actually running follows [Perfetto's scheduling analysis](https://perfetto.dev/docs/data-sources/cpu-scheduling). The event sources are [Linux perf scheduling records](https://man7.org/linux/man-pages/man2/perf_event_open.2.html), [ETW CSwitch](https://learn.microsoft.com/en-us/windows/win32/etw/cswitch) and [ETW ReadyThread](https://learn.microsoft.com/en-us/windows/win32/etw/readythread).

### Check collection cost

In [four Std pairs and one full Arena trace](evidence/proof-timeline.json) on the Intel i5-10210U, run the same uninstrumented native O3, fat LTO, synthetic PGO checker with mimalloc and all eight logical CPUs. Compare a direct check with a recording in the orders AB, BA, BA and AB. The clock covers the file pool. Rendering and input digest verification run afterwards.

* Std wall time went from 6.614 to 6.439 s, a paired change of −2.58% [−9.58%, +4.95%]. Child CPU changed by −0.08% [−9.03%, +9.74%]. These are 95% Student intervals on log ratios. The data allow measurable overhead. The first worker ran at 1.562 s [1.555, 1.570] across the four recordings.
* On Arena the trace covered 278 processes, 644 threads and 94,720 user CPU samples. All 162 expected accepts and 116 expected rejects matched. The 147.807 s recording included 1,095.950 scheduled seconds versus 1,084.935 seconds of child CPU service. A scheduled thread can be interrupted. The CPU service figure counts time charged by the OS. Use that figure for the service budget.
* Of 86.503 logical CPU-seconds with no scheduled checker, 39.622 occurred before the first proof workers ran at 11.176 s. Only 1.178 of those missing seconds coincided with an observed ready thread. Those numbers suggest testing which work could start sooner.
* Proof workers accumulated 0.038 s of synchronization-related waits. Process and checker threads accumulated 536.556 s, including overlapping joins. The total alone would send the investigation towards locks. Looking at the roles shows why the wakeup or completion that releases the join matters.

These Arena totals come from one trace. Recheck the gap on a second execution before treating it as persistent. The machine, compiler flags and allocation settings are part of the comparison. Report gaps alongside wall time, memory and work, since keeping more jobs resident may hide a gap while delaying the finish.

## Zen 3 comparison

The [overview](../../README.md#zen-3-benchmarks) counts completed checks
out of those tested. Arena counts matching verdicts, including expected
rejections. The header names the Arena build. Other rows name their
build when it differs. During a refresh, a project keeps its last
complete set until one revision covers at least the same inputs.
Other Lean projects sums the [two short GRH proofs](evidence/zen3-short-grh.json)
in each of two passes. The full GRH row is measured separately.

All ten [formal-math exports](evidence/zen3-formal.csv) passed on both
`f052539` and `1b9a59a` in four paired passes. Summing check times within
each pass gave 64.61 ± 0.11 s and 64.02 ± 0.19 s respectively. The paired
change was −0.59 ± 0.18 s and −12.93 ± 0.93 billion instructions.

All [56 Alpoge exports](evidence/zen3-alpoge.json) passed on `5d6894e`.
Adding the checks gives 487.66 s and 13,620.70 billion instructions.
The largest working set was 8.07 GiB. This was one complete pass,
so there is no estimate of run-to-run variation.

[Fermat’s Last Theorem](evidence/zen3-fermat.json) passed on `5d6894e`.
One run checked 1,044,230 declarations in 797.23 s. Peak and median
working sets were 13.88 and 9.11 GiB. Managed capacity peaked just
1,321,654 bytes below the 16 GiB limit. The earlier [paired checks](evidence/zen3-refresh.csv)
on `83add0d` and `f052539` both declined for storage on the same
input. There is no paired time to acceptance. See the [full-file
investigation](PERFORMANCE-EXPERIMENTS.md#can-an-earlier-repair-use-the-memory-of-later-proofs).

The [metered Arena pairs](evidence/zen3-refresh.csv) use separate
synthetic PGO builds, fat LTO and the system allocator. Their
[per-export counters](evidence/zen3-arena-members.csv) use the same
block numbers. The timed window includes direct launches, report
checks, ETW instruction counting and 50 ms working-set polling.
Stack sampling runs separately. Treat the reported intervals as
execution variation for those two binaries. Keep direct runs without
the meter and poller in a separate series.

For each pass, sum the times and retired instructions of completed checks
and take their largest working set. A missing counter leaves the instruction
total blank. The overview averages complete passes and orders projects by
decreasing check time between Arena and Other. Lean compilation and export
time are excluded.

The original revision could not complete the same set of proofs.
The table below keeps its earlier OpenAI comparison on common successes.
Full GRH passed once on `5d6894e` with the 96 GiB budget. The
[run](evidence/zen3.json) used 6,096.86 CPU-seconds in 1,664.96 seconds,
averaging 3.66 of 24 logical CPUs. There is no repeat interval for GRH.

<details>
<summary>Does a larger proof team help on Zen 3?</summary>

[Four balanced blocks](evidence/zen3-worker-scaling.csv) compared
`cda1627` with `83add0d`. Each policy could use all 24 logical
CPUs across the suite. The cap limits workers on one proof. The
table shows paired changes ± 95% Student intervals.

| Zen 3 | Elapsed (s) | Instructions (billions) | CPU time (s) | Peak RAM (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Arena, automatic | −0.055 ± 0.267 | −2.41 ± 0.63 | −1.64 ± 3.65 | +0.071 ± 0.318 |
| Arena, eight per proof | −0.139 ± 0.249 | −2.76 ± 0.27 | −3.62 ± 5.08 | +0.133 ± 0.328 |
| Navier–Stokes, automatic | −0.154 ± 0.506 | −1.19 ± 0.22 | −2.94 ± 9.11 | +0.005 ± 0.068 |
| Arena, eight to automatic on the new build | −1.828 ± 0.143 | +30.26 ± 1.36 | +100.57 ± 4.27 | +2.479 ± 0.474 |

On `83add0d`, Arena averaged 13.77 ± 0.16 busy logical CPUs with
automatic teams and 8.86 ± 0.05 with eight workers per proof.

</details>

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

Run `python3 scripts/bench/zen3.py --write --import-task ns /path/to/zen3.json`
to publish the completed NS series independently. Repeat with `arena` or
`grh` as those results arrive. Each update keeps the other workloads and
any arm without new data at their last measured revision. Import the whole
snapshot from a given queue so blocks from separate builds stay separate.
The snapshot includes timeouts. Import them with the same command for `grh`.
Running the command without `--write` checks for stale generated text.

Each GRH check has a **two-hour wall limit**. The limit excludes building,
hashing the input and waiting for memory. On timeout the runner stops the
checker, closes the counter session and cancels the remaining repeats.
The table gives a lower bound in whole seconds from the last live sample.
Only completed runs count toward means and intervals. The memory safety
stop still interrupts the experiment.

Each GRH attempt also saves external process samples in `service/` under
the same filename as its receipt. Every twentieth 50 ms memory poll reads
the checker’s cumulative CPU time and transfer count. The four columns
are monotonic time in seconds, CPU seconds, bytes read and working set in
bytes. Missing readings leave longer intervals. Both completed checks and
timeouts can have samples. Only the receipt supplies scored measurements.

To explore the [two-hour attempt](PERFORMANCE-PARALLEL.md#what-did-the-second-hour-show)
with [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler#follow-a-long-check-on-windows),
run the following from the Kefir checkout. For a new recording, supply the
raw JSON path and the logical CPU count available to that checker.

```sh
python3 ../kefir-proofiler/proofiler.py service scripts/bench/evidence/grh-service.csv --cpus 24 --html grh.html
```

### OpenAI math

Count one fresh solution export per [Comparator configuration](windows/jobs.csv).
The [pinned release](https://github.com/openai/math/tree/0a7d702ba75db81ba09de7600adeefcd637588c1/lean)
has 456 configurations in 449 solution modules. Two configurations name
the same theorem. The catalog keeps both and includes the nested Hodge
challenge and the one additional definition. Regenerate it from an upstream
checkout with `python3 scripts/bench/windows/math_catalog.py CHECKOUT -o jobs.csv`.

The README combines every tested configuration in one `openai/math` row,
including [ERH](https://math.mit.edu/~drew/erh/),
[classical abc](https://math.mit.edu/~drew/abc/) and
[Schanuel](https://math.mit.edu/~drew/schanuel/). ERH includes
the RH, GRH and ERH targets together. The older [Alpöge GRH
benchmark](https://math.mit.edu/~drew/grh/) has different inputs and a
different budget. Each OpenAI check has a 16 GiB managed limit.
Acceptance means Kefir checked the exported solution under the stated
axiom policy. The benchmark does not run Comparator's statement comparison.

In a fresh benchmark directory on D, copy the Python and data files under
[`windows/`](windows/), the benchmark's `arena.py`, `instructions.exe` and
the build descriptions in `revs.json` (`original16` and `current16`).
Use the same parent directory as the other Windows suites. With the host's
benchmark lease held, run `py -3.14 -B math_suite.py ExtendedRiemannHypothesis`
or omit the names to request all 27 [published solutions](windows/published.json).
The runner downloads each compressed solution from MIT and checks its
uncompressed SHA-256 before starting Kefir and again after both builds.
It verifies that each requested declaration has a body. Only the compressed
archive and measurements need to stay on D after a published pair.
Restart in the same directory to resume. Changed inputs or builds require
a new directory.

**Building the full proof library on Windows.** Use an empty
`D:\kfm-0a7d` reserved for this suite and keep the benchmark lease.
From the run directory, use 64-bit Python 3.14 with Git and curl on PATH.

```powershell
py -3.14 -B math_prepare.py prepare
py -3.14 -B math_suite.py --first
py -3.14 -B math_suite.py --mathlib
py -3.14 -B math_prepare.py prepare --full
py -3.14 -B math_suite.py --all --full --batch-size 4
```

The first two commands test one pending solution using Mathlib and
its dependencies. The third checks all remaining solutions that need
only those packages, including transitive imports. The full pass
reuses completed pairs and builds shared modules only as needed.
To start with all 59 pinned packages, use just the last two commands.
Preparation checks out the Lean sources, installs Lean 4.34.1 locally,
builds [lean4export](https://github.com/leanprover/lean4export/tree/076e8e57707e813375e8f9da8bf989799ace9680)
and obtains Mathlib's build cache. Full mode applies the upstream
compatibility patches. The full pass compiles the sources of the 27
published solutions too. Those 23 modules use the same Lake build as
the other 426 modules. The published files remain the measured inputs,
so compiling a module never replaces a completed pair. Supply individual
configuration names instead of `--all` for a smaller batch.

The 449 distinct solutions import 194,497 local modules including themselves.
The full pass also builds [512 additional roots](windows/library-roots.txt)
to cover the remaining 16,687 modules. They have no Comparator configuration
and contribute no benchmark times. Run `py -3.14 -B math_library.py` to
verify the list from the pinned checkout. It asks Lean for the imports of
every tracked source under `OAI/` and `ComparatorChallenges/` except the
456 challenge statements. It checks that all 211,184 sources are reachable
from the combined roots. The top-level `OAI.lean` only imports a subset.

**Source updates.** The [next revision of openai/math](https://github.com/openai/math/tree/d8a83e95f2784780115951f4e26343f0de305676/lean)
adds Beal and FermatLastTheorem. It also edits three modules used by
EffectiveZilberPink. All 458 configurations now reach 451 distinct
solution modules. With the same 512 additional roots the build covers
211,843 proof sources. The timed comparison stays on `0a7d702`.

Keep the first checkout, its compiler and the run directory. Reserve
`D:\kfm-d8a8` for the second checkout. Under the same benchmark lease,
run these commands in the original benchmark directory.

```powershell
py -3.14 -B math_update.py plan
py -3.14 -B math_update.py prepare
py -3.14 -B math_update.py changes
py -3.14 -B math_update.py audit
```

`plan` checks both Git trees and asks Lean for the new import graph.
`changes` builds the three affected solutions with Mathlib. The two new
solutions together require 925 modules, including both roots. The union
with EffectiveZilberPink has 14,520 modules. The runner stores these
receipts under the new revision, separate from the timing data.

`audit` requires a successful source build for every root. A previous
build counts only if the root and all transitive local imports have the
same Git contents and the toolchain, package pins and patches agree.
A downloaded export alone gives no credit. If older builds are missing,
run `py -3.14 -B math_update.py complete` to prepare the full dependency
set and build the remaining roots on the new revision. Append
`--single` to retry failed builds one module at a time.

The pinned AINTLIB tree has an empty file named `2026-07-16T07:39:08Z`.
Windows cannot create it. The runner verifies the tree without that file
and leaves its deletion staged against the pinned commit. Lake rechecks
the compatibility patches on disk. The runner compares each patch with
the pinned Git blob and reverses an exact LF-to-CRLF checkout conversion
before Git or Lake reads it. Other local changes stop preparation.

Lean parses the imports before the runner builds each solution module.
The runner passes all targets from one configuration to the exporter,
checks their declarations are present and keeps the file through both
checks. Export and compilation time stay outside the measured interval.
The file is temporary. The runner releases generated module artifacts
after their last dependent build and records build failures for retry.
A source build needs 32 GiB free disk at entry. A disk reading below
16 GiB or available host memory below 8 GiB interrupts the build.
After a confirmed stop the queue releases the group's setup files and
compiled modules whose last scheduled use has passed. An unfinished
root stays pending. If stopping the compiler fails, cleanup is skipped.
Keep `runs/`, `source-logs/` and the preparation receipts on D.

An interrupted queue can leave enough temporary files to block a restart.
If free space is below 32 GiB, hold the same benchmark lease and confirm
that Lake, Lean and the exporter have exited. Run
`py -3.14 -B math_prepare.py recover-setups` in the prepared workspace.
Add `--full` for a full preparation receipt. Recovery checks the recorded
project and pinned Git tree, releases only compiler setup files for those
modules and checks the disk floor again. Compiled imports and build
receipts survive. Resume the queue after the disk check passes.

If many Lean compilers start together and the memory guard stops a build,
resume the same queue with smaller batches. The commands below limit each
Lake invocation to four new local modules, including subsequent solutions.
Dependencies come first. After each successful batch the runner releases
its compiler setup JSON. Later roots can use imports verified in the same
queue without launching another batch for those imports. Lake still checks
the dependencies of every requested root. Releasing a module or restarting
the queue clears its record. Choose the command for the original
workspace.

```powershell
py -3.14 -B math_suite.py --mathlib --batch-size 4
py -3.14 -B math_suite.py --all --full --batch-size 4
```

The batch size leaves checker parallelism and memory limits unchanged.
It does not bound compiler threads or external dependency builds.

**Group dependent compilations.** For the full queue on Zen 3 use
`py -3.14 -B math_suite.py --all --full --batch-size 32 --batch-width 4`.
This retains setup files for at most 32 newly scheduled modules per call.
The planner starts up to four chains. Each successive module must directly
import a different tip of the previous wave. Two siblings cannot both take
their parent's place. End a batch early if other ready modules could fill
an otherwise short wave.

The runner requests the outermost targets because [Lake waits for imported
artifacts](https://github.com/leanprover/lean4/blob/5045d0056413266e57c625dcd7c365b10e377c52/src/lake/Lake/Build/Module.lean#L392-L484).
It verifies every scheduled `.olean` before releasing the setup files.
The width bounds independent new local modules while earlier imports
remain valid. Keep the memory and disk guards for external builds and
compiler threads. To retry one module at a time, omit `--batch-width`
and set `--batch-size 1`.

**Check source coverage independently.** From the benchmark directory,
run `py -3.14 -B math_builds.py .`. The command counts solutions, configurations
and additional library roots separately. It exits unsuccessfully until
every root has build evidence. It accepts a local export from the pinned
toolchain or a receipt in `source-builds/` or `library-builds/` with the
compiled module's SHA-256. Downloading
an export alone gives no build credit. Keep the receipts when releasing
temporary artifacts.

To finish an older queue or compile without benchmarking, use
`py -3.14 -B math_suite.py --build-only --full --batch-size 4` under the
same lease after full preparation. The command skips modules with evidence.
Multiple configurations for one module need only one compilation.

Use the same optimized fork and standard images as for NS. Across the three
major cases, run four pairs each in current/fork, fork/current, fork/current,
current/fork order. Track the other 453 cases by configuration. The first
24 published minor pairs and the source pilot ran current first. For
subsequent cases, the low bit of the first SHA-256 byte of the configuration
path chooses the first build (one selects the fork). This varies the order
even when each proof runs once and stays stable on restart. For each
complete pass, the README sums the wall times of the exports both builds
accepted. It averages instructions, OS peak RAM and sampled median RAM
across those same exports. Each pass includes one check of each export
on both builds. Extra repetitions of individual proofs stay in the evidence.
Only repeated complete passes provide a mean and 95% interval for total time.
An unpaired input waits
for its second result. Paired declines or rejections count as exclusions and stay in the
[run records](evidence/zen3-math.json).

The `CriticalStripMass` pair at `0d6f6db` overlapped a test of setup
recovery in a separate directory on the same host. Both builds accepted
the proof. The table includes this pair in the total. Its single timing
per build cannot isolate the effect of that background work.

Copy `images.json`, `runs/*.json` and any `source-builds/*.json` and
`library-builds/*.json` from the math run directory to a local directory,
keeping the subdirectories. The README counts each compiled root once
in the expanded details. Only measured exports contribute to the table.
Run `python3 scripts/bench/windows/math_snapshot.py DIRECTORY SNAPSHOT`
then `python3 scripts/bench/zen3.py --write --import-math SNAPSHOT`.
Supply the whole series as it grows. The importer checks the published
solution hashes, refuses a changed or missing run from the same build,
and keeps the existing Arena, NS and GRH results.

### Evaluator cleanup on Zen 3

[These checks](evidence/cleanup-zen.csv) compare `17db52a` with
`d3663fd` on the same 16 GiB profile. The new build includes the large-power
fixes. Both builds matched all 278 Arena reports and accepted Navier–Stokes
in four paired passes. Brackets give paired 95% confidence intervals.

| Workload | Seconds | Time change | Instructions | Peak RAM | Median RAM |
| --- | ---: | ---: | ---: | ---: | ---: |
| Arena | 37.79 → 28.29 | −25.1% [−25.5, −24.8] | −26.30% [−26.31, −26.28] | −0.5% [−10.2, +10.1] | −38.1% [−42.0, −34.1] |
| Navier–Stokes | 30.83 → 24.56 | −20.3% [−21.7, −18.9] | −27.45% [−27.48, −27.42] | +6.6% [+5.4, +7.9] | −39.2% [−39.6, −38.8] |

**The export for Lattices papers 2–4 now passes.** All four runs checked
192,870 declarations in 26.79 ± 0.22 s with peak RAM of 4.94 ± 0.08 GiB
(95% confidence). The control declined at declaration 101,436 every
time. We exclude this proof from speed comparisons.

Both shorter GRH proofs passed twice per build. Their combined time fell
from 43.12 to 39.53 s (−8.34% [−10.19, −6.45], two pairs). Both builds
also passed all 27 published OpenAI exports, totaling 164.52 and 132.35 s.
One complete pass gives no interval for that total.

#### What the short proofs caught

The [next comparison](evidence/cleanup-zen-9527903.csv) used the same
parent, `17db52a`, with `9527903`. Both shorter GRH proofs passed. Their
**combined time rose from 43.04 to 56.56 s** despite 4.70% fewer
instructions [4.64, 4.76]. Splitting the two paired passes by input
explains why we investigated the compact proof.

| Workload | Pairs | Seconds | Time change [95% CI] | Instruction change [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Compact GRH | 2 | 23.33 → 39.82 | +70.67% [+52.98, +90.40] | +8.08% [+7.98, +8.18] |
| Readable GRH | 2 | 19.71 → 16.74 | −15.07% [−17.88, −12.17] | −20.71% [−20.97, −20.44] |
| Arena | 4 | 37.83 → 28.60 | −24.38% [−25.21, −23.53] | −26.76% [−26.77, −26.76] |
| Navier–Stokes | 4 | 30.90 → 24.51 | −20.68% [−21.12, −20.24] | −28.29% [−28.32, −28.25] |

Navier–Stokes peak RAM rose 8.78% [7.48, 10.10] to 8.75 GiB while
median RAM fell 39.51% [38.52, 40.48]. All 27 published OpenAI exports
passed in one complete pass, totaling 165.57 → 132.60 s. Lattices
papers 2–4 passed four times on `9527903` in 26.92 ± 0.08 s.

### Paired branch measurements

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

All eight Arena passes matched 162 accepts and 116 rejections. The table
below reports paired changes for the same builds with 95% intervals.

| Workload | Instructions | Peak RAM | Median RAM |
| --- | ---: | ---: | ---: |
| Arena | −26.31% [−26.35, −26.28] | −1.85% [−9.93, +6.94] | −39.39% [−42.89, −35.67] |
| Navier–Stokes | −27.44% [−27.50, −27.39] | +6.64% [+5.31, +7.99] | −39.91% [−40.36, −39.45] |

On Navier–Stokes median RAM fell from 3.94 to 2.37 GiB and peak RAM
rose from 8.05 to 8.58 GiB. After [removing the shortcut](PERFORMANCE-TARGET.md#why-did-fewer-graph-misses-make-a-later-proof-slower)
that pushed compact GRH to 39.82 s, the corrected build took 22.70 s
against the parent's 23.33 s (−2.73% [−8.03, +2.88]). Each short GRH
interval uses two pairs.

Both builds declined PartitionConsistency at inductive declaration 20,969
(`support.semantic`). The totals exclude it. Five completed
[OpenAI proofs](evidence/graph-zen.csv) used more instructions on
`2da6d19`. Each has one pair, so timing uncertainty is unknown.

- SnakyTwentyOne took 15.44 → 21.54 s with 69.7% more instructions.
- LogspaceEquality took 17.62 → 21.99 s with 52.8% more instructions.
- SnakyCertificate took 12.10 → 12.25 s with 37.8% more instructions.
- SidorenkoCounterexample took 2.84 → 3.07 s with 18.9% more instructions.
- RandomizedMeanPayoff took 36.58 → 37.31 s with 6.5% more instructions.

**All 56 [Alpoge exports](evidence/graph-zen.csv) passed on `2da6d19`**
in 623.59 s total (one pass). The parent reached its reduction limit on
50 exports. The table compares the six that both finished. Both Fermat
runs reached the 16 GiB managed limit after 1,042,834 declarations.

**All ten formal-math exports passed on `2da6d19`.** The speed comparison
uses the nine both revisions accepted. The overview includes Lattices
papers 2–4 as well. All four runs checked 192,870 declarations, averaging
26.84 ± 0.26 s with peak RAM of 4.97 ± 0.09 GiB.

Lattices paper 1 accounts for most of the time saved, falling from
177.06 to 29.78 s (−83.18% [−83.65, −82.69]). Its peak RAM increased
4.22% [1.23, 7.30]. The 3SUM end statement slowed from 2.81 to 3.21 s
(+14.57% [12.09, 17.11]). The [Intel traces](PERFORMANCE-TARGET.md#how-can-a-proof-take-longer-with-less-cpu-work)
show one worker finishing well after the others.

<details>
<summary>Previous graph build at <code>e392267</code></summary>

[Earlier paired checks](evidence/graph-zen-e392267.csv) compared `17db52a` with `e392267`.

Arena matched all 278 reports on every pass. The graph cut instructions
by 26.38% [26.35, 26.41] on Arena and 27.73% [26.92, 28.53] on Navier–Stokes.
Median RAM fell by 40.0% [38.1, 41.8] and 41.2% [37.0, 45.2] respectively.
Peak RAM changed by +1.6% [−1.4, +4.6] on Arena and rose 7.4% [3.9, 11.0]
on Navier–Stokes. Brackets give paired 95% confidence intervals.

All 27 published OpenAI proofs passed. Their combined time fell from
165.17 to 133.36 s in one complete pass. Four pairs on ERH, abc and
Schanuel together took 16.39 → 13.28 s (−19.0% [−20.0, −18.0]).
The other 429 configurations require source exports. The two shorter
GRH proofs passed twice per build. The timing interval for their sum
includes both a speedup and a slowdown.

Both builds accepted nine of ten Anthropic formal-math exports.
Lattices paper 1 accounted for 145 of the 147 seconds saved per pass.
It fell from 174.87 to 29.73 s (−83.00% [−83.07, −82.94]).
Its peak working set rose from 6.07 to 6.34 GiB (+4.52% [2.65, 6.42]).
Both builds declined Lattices papers 2–4 at declaration 101,436 with
`resource.counter` in all four pairs. Its time is excluded. The later
[arithmetic fix](#evaluator-cleanup-on-zen-3) resolved this decline.
Both Fermat runs stopped at the 16 GiB managed limit after 1,042,834
checked declarations. Neither contributes to total time.

On the 3SUM end statement, elapsed
time rose 9.02% [5.99, 12.14] despite a 7.47% [7.41, 7.53] reduction
in instructions. All four pairs agreed on the checked declarations
and assumed axioms.

</details>

<details>
<summary>Earlier rigid type comparison on the same parent</summary>

The [rigid type comparison](PERFORMANCE-APPLICATIONS.md#can-we-compare-a-type-before-reducing-it)
tested `17db52a` against `05b7a34`. The parent’s comparison code was
restored after compact GRH slowed down.

**OpenAI math** · 175 of 456 configurations tested (27 published, 148 built from source).
Both builds accepted **174 of 175**, including ERH, abc and Schanuel.
Total time for those checks was **587.19 → 586.12 s** (one pass).

| Workload | Paired / total | Both passed | Passes | Parent → candidate (s) | Paired change [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| Arena | 1/1 | 1 | 4 | 38.52 → 38.38 | −0.36% [−1.61, +0.92] |
| Navier–Stokes | 1/1 | 1 | 4 | 31.50 → 31.23 | −0.86% [−3.50, +1.84] |
| GRH | 1/1 | 1 | 1 | 1869.39 → 1872.94 | — |
| openai/math | 175/456 | 174 | 1 | 587.19 → 586.12 | — |
| anthropics/formal-math | 4/10 | 4 | 4 | 7.86 → 7.77 | −1.18% [−2.78, +0.45] |
| lsernau/grh-lean | 2/2 | 2 | 2 | 42.58 → 59.44 | +39.58% [+36.28, +42.96] |
| anthropics/fermats-last-theorem | 1/1 | 0 | 0 | — | — |
| AndrewVSutherland/alpoge-anon-claude | 56/56 | 6 | 1 | 139.15 → 138.34 | — |

Arena counts one suite of 278 exports per pass. The [GRH profile](PERFORMANCE-PARALLEL.md#did-the-rigid-type-comparison-help-the-serial-part-of-grh)
shows where parallelism falls. On the 27 published
exports alone, including ERH, abc and Schanuel, four passes averaged
165.74 → 165.22 s (−0.31%, 95% CI −0.83% to +0.20%).

The four formal-math checks cover 89 theorem bodies across ISP, Lattices
Machine and the two Zeta23 configurations. Both [Fermat checks](PERFORMANCE-PARALLEL.md#where-did-the-fermat-check-stop)
declined at declaration 1,042,835. A dash in the last column means fewer
than two complete passes.

**Alpoge.** Both builds accepted the same six exports. For each of the
remaining 50, both hit the reduction path limit at the same declaration.
We recorded worker activity on [six declines from the first project](evidence/rigid-alpoge.csv). After
the last interval above 1.5 busy CPUs, each process averaged 0.995–1.006
CPUs for another 38.5–68.9 seconds. These are ranges across twelve
recordings, one per input and build. Sample intervals were at most 1.38 s.
The final process read count exceeded the file size plus the reported
failure prefix by 2,267–95,950 bytes. That fits the [serial retry](../../src/run.rs#L433)
after a parallel attempt. The read counter alone cannot identify the
reason for retrying. For `01-BombieriLangConjectureProvedB`, the Intel
checker also stopped at declaration 121,132 when given just the first
1,628,828,481 bytes.

A [later Intel experiment](PERFORMANCE-MEMO.md#when-can-a-product-stay-open)
avoided forcing an operand of an open product. That checker accepted
the complete Bombieri–Lang export and one ABC export. The table above
keeps the results of the two Windows builds.

</details>

Reproduce the table and check coverage against the pinned inventories.
Omit `--coverage` to see instructions, memory and exclusions. Run
`python3 -B scripts/bench/zen3.py --write` after importing a batch to
update the overview and both comparisons together.

```sh
python3 -B scripts/bench/zen3_pairs.py scripts/bench/evidence/graph-zen.csv 17db52a 2da6d19 --coverage
python3 -B scripts/bench/zen3_pairs.py scripts/bench/evidence/graph-wrapper-zen.csv 2da6d19 8b77ab3
```

To regenerate [one row per run](evidence/graph-zen.csv), copy the Windows
comparison directory's JSON receipts, preserving `revs.json`,
`native-images.json`, the suite results and the `runs`, `repeats`, `formal`
and `extra` subdirectories. With both commits available locally, run

```sh
python3 -B scripts/bench/zen3_receipts.py DIRECTORY 17db52a 2da6d19 >pairs.csv
```

This checks both source manifests against Git, verifies the native image
receipts, input digests, budgets, reports and counter coverage, then orders
each pair by timestamp. Unpaired runs appear on stderr until their matching
block arrives. Timeouts count towards coverage only.
Merge complete pairs in batches when publishing a checker update.

Use the same uncompressed solution on each side. The Arena case is one
complete 278-export run. Every other case represents one solution.
Only the main GRH input gets 96 GiB. The shorter GRH editions use 16 GiB.

The report sums time and instructions and averages per-export working
sets. Only blocks covering every included case on **both** builds count
as repetitions. Each percentage uses paired log ratios of those blocks
with a 95% Student interval. A single block shows observations alone.
Declines, rejections and timeouts exclude that solution from both totals.
A missing counter suppresses the instruction total. Compare coverage
with the input inventories below before treating a subtotal as complete.

**Why repeat the published OpenAI set?** In the first pair the candidate
retired 607.54 billion instructions on `EffectiveZilberPink`, versus
591.54 billion for the parent. The other three candidate runs used
586.12–586.29 billion. All eight checks accepted. Retaining all four
pairs gives +0.43% [−1.93%, +2.85%] for that input. Across all 27
published solutions, total instructions changed by −0.16% [−0.57%, +0.24%]
and summed time by −0.31% [−0.83%, +0.20%]. These 95% intervals describe
repeats of the same set. They do not cover the other 429 solutions.

**The two shorter GRH proofs separated the builds.** Both passed twice
on both executables at 16 GiB. In each case the candidate ran first and
then last. The [four paired checks](evidence/rigid-zen.csv) give these
95% intervals. With two pairs per input the estimates have just one
degree of freedom.

| Solution | Declarations | Parent → candidate (s) | Paired time change | Paired instruction change |
| --- | ---: | ---: | ---: | ---: |
| Readable | 216,571 | 19.41 → 19.62 | +1.05% [−0.10, +2.22] | −0.28% [−0.58, +0.02] |
| Compact | 204,583 | 23.17 → 39.82 | +71.87% [+61.57, +82.83] | +9.87% [+9.51, +10.24] |

On Compact the extra 16.65 s per check outweighs the 0.52 s difference
in the opposite direction across 27 OpenAI exports. This rules out shipping
this version of the shortcut. The receipts alone cannot say whether it
caused a worker to retry a proof or increased time within a single attempt.

### Additional Lean projects

| Repository | Contents | Prebuilt exports |
| --- | --- | --- |
| [anthropics/formal-math](https://github.com/anthropics/formal-math) | Six Lean projects | — |
| [anthropics/fermats-last-theorem](https://github.com/anthropics/fermats-last-theorem) | 13 million lines of Lean | [MIT](https://math.mit.edu/~drew/flt/) |
| [lsernau/grh-lean](https://github.com/lsernau/grh-lean) | Shorter GRH proofs, 300k and 76k lines of code | [MIT](https://math.mit.edu/~drew/shortgrh/) |
| [AndrewVSutherland/alpoge-anon-claude](https://github.com/AndrewVSutherland/alpoge-anon-claude) | 41 statements across 15 projects, 14.6 million original lines | [MIT](https://math.mit.edu/~drew/alpoge-anon-claude/) |

<details>
<summary>Experimental schedulers, evaluators and follow-up checks</summary>

Both builds reached the 16 GiB managed storage limit at the same
[Fermat declaration](PERFORMANCE-PARALLEL.md#where-did-the-fermat-check-stop).

Three [experimental builds](PERFORMANCE-PARALLEL.md#can-a-compact-lookup-finish-grh-without-slowing-arena)
accepted all 1,468,418 GRH declarations on Zen 3 in 1,563–1,887 s
(one run each). The unguarded prototype took **1,562.6 s**, 32.646 T
instructions and 59.93 GiB peak (20.66 GiB median). The compact lookup
slowed NS by 1.16% [0.36%, 1.96%] in eight paired runs.

In a [separate Zen 3 rerun](PERFORMANCE-MEMO.md#did-the-arithmetic-change-transfer-to-zen-3),
`c19d32b` accepted all four OpenAI proofs that hit the work limit on
`0d6f6db`. Each took 6.66–6.90 s in a single pass.
A [follow-up on Zen 3](PERFORMANCE-STUDIES.md#which-calculation-exhausted-the-path)
with `3cba826` and `9c3af26` checked all 50,662 declarations in
`LogspaceEquality` and 53,582 in `PlanarL1` at the original reduction limit.

The [retired closure evaluator](PERFORMANCE-CLOSURES.md#comparing-heads-in-registers)
at `a5ab9f0` matched Arena and accepted NS. In four pairs against `0d6f6db`
it took 45.13 ± 0.99 s on Arena and 35.73 ± 0.43 s on NS. It reduced
NS peak memory by 4.88% (95% CI 4.01–5.74%) but ran slower on both.

The [first prototype’s GRH run](evidence/closure-grh.json)
(`8eef04f`) timed out after one hour at 96 GiB.

</details>

Each project in [Anthropic’s formal-math](https://github.com/anthropics/formal-math/tree/6bb031d7ecd6f25331359cd20e5d4333f389da9b)
pins its own toolchain and Lake dependencies. Run `lake build` inside the
individual project directory. Upstream build logs are available for
[zeta23](https://github.com/anthropics/formal-math/actions/runs/33177803274),
[3sum-apsp](https://github.com/anthropics/formal-math/actions/runs/37411656515),
[eth](https://github.com/anthropics/formal-math/actions/runs/40442388505),
[vp-vnp](https://github.com/anthropics/formal-math/actions/runs/45272623486),
[lattices](https://github.com/anthropics/formal-math/actions/runs/46534464019)
and [isp-hilbert-spaces](https://github.com/anthropics/formal-math/actions/runs/46938503872).
The lattices build runs manually in upstream CI.

The [ten comparator configurations](windows/formal-math.csv) cover 555
roots. Verify the SHA-256 of each configuration, then build its solution
module with the project's toolchain. Run the listed revision of lean4export
under `lake env` with the module, `--`, all `theorem_names` and then any
`definition_names` in order. Check the Lean revision in the export header
and use a single digest of the uncompressed bytes for both builds.

The `inputs_sha256` column pins the ordered list of roots as well as the
project tree, Lean, Mathlib and the Lake manifest. The [receipt importer](zen3_receipts.py)
checks this digest with `formal_inputs` so a different proof set of the
same size cannot enter a pair.

For the other [listed repositories](#additional-lean-projects),
use the [59 solution exports and hashes](windows/mit-solutions.csv).
Alpoge has 56 solutions for 41 statements. Decompress each with
`zstd -d` and check the SHA-256 of the uncompressed file against the published
hash. Keep the two shorter GRH editions distinct from the timed GRH input.
Upstream builds and published exports do not count as Kefir measurements.

### What to compare

- Use the Ryzen 9 5900X on Windows, with all 24 logical CPUs available. Give
  one benchmark exclusive use of the checker queue. Keep GRH and the full
  Alpöge–Buckmaster Navier–Stokes export on that host.
- Build each revision with Rust 1.95.0 for x86-64 MSVC, the system allocator,
  `target-cpu=znver3`, O3, fat LTO, one codegen unit and checked overflow.
  The fork has a serial checker. The branch enables `short-graph-hash`
  and `large-graph-cache`. Neither uses diagnostic features.
- Generate an independent profile per build on the same generated valid
  and invalid inputs. Train each at one and all available workers, both
  serial on the fork. A training-only executable flushes LLVM counters
  before process exit. Merge those profiles and rebuild the normal CLI
  with only `-Cprofile-use`. Confirm the executable, input and source hashes.
- Leave the standard 16 GiB managed limit in force except for the branch's
  96 GiB GRH build. Change `MANAGED_LIVE_BYTES` in the staged
  profile and refresh the release inventory. The branch checks each
  level store before its length reaches 2³¹ when the budget permits
  that many rows. Older branch revisions with a static assertion need
  this guard in place of the assertion for GRH. Require 104 GiB of
  available physical and commit headroom to start GRH. Stop a trial if
  either falls below 8 GiB and exclude that interrupted attempt.
- For the [current 514 exports](#current-arena-suite), run the optimized
  branch four times. Verify every exit code and report, including the
  input errors. Let every file slot take any export and leave proof worker
  selection automatic. Keep the older split-queue measurements separate.
- The historical comparison checked all 278 exports in Arena revision
  `0dd088221d2a36ce0479ee4652ca35a09a16cb97` with two foreground slots
  and 22 background slots. Check the published Kefir reports, including the
  30 cases where Arena allows either verdict. Permit only build, specification,
  resource profile and work or capacity differences as described above.
- Use `--axiom-policy=allow-all-declared-axioms` throughout. Run each
  standalone proof in its own process. Select `--single-pass` on the
  branch. The fork has only the serial path. NS is the 7,856,803,652-byte
  export, distinct from Arena's Euler input. GRH is the 61,570,595,788-byte
  export. Check terminal status, exit code and all input bytes on acceptance.
  Keep declines separate from successful checks.

### What the numbers measure

For historical Arena and NS pairs, alternate current/fork, fork/current, fork/current,
current/fork. Run up to four branch checks for GRH, stopping at the first
timeout. Verify inputs before the block. Time from dispatch through the last report and
process exit, excluding builds, file verification, starting the counter
session and draining its buffers. Count Arena as one batch. Each column
reports the arithmetic mean of per-run statistics and a two-sided 95%
[Student interval](variation.py). A single observation has no error bar.
Intervals cover repeat variation on this host. They exclude systematic
counter or sampling error and variation across rebuilds.

Sample the sum of the active checkers' Windows working sets every 50 ms.
Use the median sum over time. For Arena take the largest sampled sum
as the peak. A short peak can fall between samples. For each standalone
proof, read the OS [PeakWorkingSetSize](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters)
from the process handle at exit. Shared resident pages can count
once per process. Peak managed charges and disk sizes are separate quantities.

Use Windows [hardware counter events](https://learn.microsoft.com/en-us/windows-hardware/test/wpt/counters)
for retired instructions. The [external collector](windows/instructions.cpp)
subtracts readings on consecutive [context switches](https://learn.microsoft.com/en-us/windows/win32/etw/cswitch)
on the same logical CPU. Match the outgoing thread to its process and
check process creation times to handle PID reuse. Exclude the launcher,
sampler and unrelated processes. Include system and interrupt work during
the scheduled intervals. Report no instruction total for lost buffers,
missing processes or incomplete switch pairs. This count has a different
scope from Linux `instructions:u`.

The Windows runner also reads each checker's final CPU time and read
transfer count through the open process handle. Read transfers include
cached I/O. If any read fails, the batch omits both process totals.
Arena keeps these measurements and the instruction counts by export.
Each breakdown must cover the full pinned suite and sum to its batch total.
Missing ETW coverage suppresses the entire instruction breakdown.
Collect detailed thread schedules and sampled stacks in [separate
diagnostic passes](#inspect-a-running-windows-checker).

As a calibration, extend a native decrement-and-branch loop from 100 million
to 600 million iterations. Four paired increases were 1,011,494,957,
1,006,315,905, 1,006,225,167 and 1,004,661,945 instructions. The mean
increase was 1.0072 ± 0.0047 billion versus one billion loop instructions
added. Keep the raw counts. This check does not provide a correction factor
for a different workload.

### Recording or refreshing a comparison

Stage [the runner](windows/collect.py), [receipt exporter](windows/snapshot.py),
[hardware counter collector](windows/instructions.cpp) and a copy of
[arena.py](arena.py) together in a dedicated directory on drive D. Compile
the collector from a Windows x64 developer prompt with the command at the
top of the file. The counter ID in this implementation is specific to this
machine. Confirm that source 25 is InstructionRetired on the test host.
The collector needs permission to run a real-time ETW kernel session.
It writes aggregate counts for checker processes only.

For the current suite, stage `current16` as described below, the full 514
exports in `exports/` and the [reference](evidence/arena-514.json). With the
host lease, run `python -B collect.py --arena-514 arena-514.json`.
This records four complete runs with the default worker count. The older fork
cannot read the new export format.

For a separate CPU diagnostic build [the timeline collector](windows/instructions.cpp)
with its [header](windows/timeline.h) in the same directory as `collect.py`.
Use a new output directory for each capture.

```bat
cl /nologo /O2 /std:c++17 /EHsc /DKEFIR_TIMELINE /Fe:timeline.exe instructions.cpp advapi32.lib ole32.lib
py -3 -B collect.py --arena-514 arena-514.json --timeline schedule
py -3 -B occupancy.py schedule\switches.txt schedule\cases.json > schedule\occupancy.json
```

The [analyzer](windows/occupancy.py) integrates checker dispatches from the
first launch through the last report. A physical core counts once whenever
one or both siblings run the checker. Look at `by_cpu`, `by_core` and the
time spent at each concurrency level. The gap includes service given to
other programs. Compare against the separate timed runs and check elapsed
time and instructions before attributing gains to higher occupancy.

Keep the following files with the runner for the historical comparison.

- `exports/` contains the Arena NDJSON tree. `cases.json` lists cases
  in decreasing size order with their name, size, SHA-256, expected outcome
  and reference report after removing the fields allowed to differ above.
- `revs.json` maps `original16`, `current16` and `current96` to
  revision, budget in GiB, full source manifest digest and its 12-digit
  prefix in `key`. Use the exact source and binary digests in
  [the published receipts](evidence/zen3.json).
- The parent directory holds `inputs/` with the two full proofs,
  `training.ndjson`, `invalid.ndjson`, source trees and archives named
  `kefir-workers-<key>` and `kefir-workers-<key>.tar.gz`. Its `bin/` holds
  the three executables and matching build receipts checked by
  [image](windows/collect.py).

For a [comparison of PGO generators](PERFORMANCE-MEMO.md#does-training-on-larger-proofs-transfer-to-a-fresh-check),
generate the two NDJSON files with each revision's `scripts/pgo/workload.py`
at 2,048 rounds. Keep each pair under `training/<key>/` beside the runner.
Before building, add a `training` object to each corresponding entry in
`revs.json`. Map `training.ndjson` and `invalid.ndjson` to their lowercase
SHA-256 digests. Train each binary on its own pair. The runner checks both
files against the build receipt and the pinned digests. A missing file in
this directory fails verification even if the parent has a copy. Omit
`training` for the shared inputs used by the original comparison.

After acquiring the host benchmark lease, run `python -B collect.py` once.
It resumes from receipts whose source, image and input still match.
Use `python -B snapshot.py` to collect completed runs. Review the individual
outcomes, lost events and maximum sampling gaps before importing the resulting
`zen3.json` into [evidence](evidence/zen3.json) and refreshing the README.
Keep the measured revision visible until its replacement has its own data.
