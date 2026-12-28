# Historical results for the closure evaluator

Kefir has retired the `closure-machine` prototype and its diagnostic
counters. The [reproduction instructions](#run-it) use the checker and
benchmark runner from the measured revisions. For current worker
measurements, see [Cache efficiency](README.md#cache-efficiency).

The prototype used a new typing loop to check the declared type and
value of ordinary theorems and definitions on proof workers. Small exports
and serial retries used the standard checker. The final prototype still
took over two minutes on Intel and used more instructions and peak memory
than the standard worker.

## Comparing heads in registers

With `closure-machine` at `a5ab9f0`, [conversion](https://github.com/SaveTheRbtz/kefir/blob/a5ab9f03f655346f789b68b22315de256f65f0ad/src/check/environment/kernel/machine/conversion.rs)
retains a fixed operand while unfolding the other. It consults the
existing reduction policy when either head needs arithmetic or both
sides can move. Recursive term comparisons retain proof irrelevance.
When a definition begins with up to eight lambdas, the evaluator can
read its arguments directly from the checked spine. It charges the
whole application before executing the body and applies any suffix in
source order.

The [Intel runs](evidence/closure-conversion.csv) compare the standard
worker (A) and previous register worker (B), both at `0d6f6db`, with
the new worker (C). Init and Std ran in all six orders. Each of three
full blocks (ABC, BCA, CAB) checked 278 fresh exports per build with
162 accepts and 116 rejects. All 11 inputs that used workers changed
resource accounting relative to A. Within each build it was repeatable.
See [conditions and uncertainty](#conditions-and-uncertainty) for the
counter and interval definitions. The block counts here supersede those
for the initial experiment.

| Input | Metric | Standard | Registers | New | New vs standard, 95% CI (%) |
| --- | --- | ---: | ---: | ---: | ---: |
| Init | Wall (s) | 4.08 ± 0.31 | 4.31 ± 0.29 | 4.28 ± 0.32 | +4.95 [−1.00, +11.27] |
| Std | Wall (s) | 7.60 ± 0.30 | 8.33 ± 0.16 | 8.34 ± 0.33 | +9.76 [+7.27, +12.31] |
| Arena | Wall (s) | 151.91 ± 15.10 | 155.40 ± 1.00 | 153.70 ± 8.26 | +1.21 [−3.61, +6.27] |
| Arena | CPU (s) | 1094.71 ± 30.24 | 1095.01 ± 3.95 | 1091.24 ± 5.98 | −0.31 [−2.76, +2.19] |
| Arena | Instructions (G) | 1639.419 ± 0.009 | 1711.621 ± 0.026 | 1698.302 ± 0.011 | +3.592 [+3.591, +3.593] |
| Arena | L2 fills (G) | 61.97 ± 0.62 | 56.76 ± 0.19 | 57.12 ± 0.41 | −7.83 [−8.56, −7.09] |
| Arena | Branch misses (G) | 14.47 ± 0.06 | 14.50 ± 0.02 | 14.40 ± 0.03 | −0.47 [−0.81, −0.13] |
| Arena | Peak (GiB) | 9.82 ± 0.32 | 10.51 ± 0.22 | 10.81 ± 0.20 | +10.10 [+5.24, +15.18] |
| Arena | Median (GiB) | 6.76 ± 0.20 | 7.47 ± 0.37 | 7.54 ± 0.10 | +11.57 [+7.23, +16.09] |

Against B the full Arena change was −0.778% [−0.779, −0.777] in
instructions, +2.87% [+1.54, +4.22] in peak RSS and −1.11%
[−6.57, +4.66] in wall time. Reducing the work of unfolding alone
leaves substantial work in the rest of checking.

On [Zen 3](evidence/closure-conversion-zen3.csv), A is the standard
worker and B is the new worker. Four pairs (BA, AB, AB, BA) per workload
matched all Arena verdicts and accepted NS on both builds.

| Workload | Metric | Standard | New | Change, 95% CI (%) |
| --- | --- | ---: | ---: | ---: |
| Arena | Wall (s) | 44.35 ± 0.80 | 45.13 ± 0.99 | +1.77 [+0.19, +3.37] |
| Arena | Instructions (G) | 1911.23 ± 1.81 | 1997.15 ± 1.72 | +4.50 [+4.47, +4.52] |
| Arena | Peak (GiB) | 9.33 ± 0.34 | 8.97 ± 0.22 | −3.83 [−7.55, +0.04] |
| Arena | Median (GiB) | 5.54 ± 0.38 | 5.56 ± 0.18 | +0.37 [−7.00, +8.33] |
| NS | Wall (s) | 35.39 ± 0.30 | 35.73 ± 0.43 | +0.95 [+0.24, +1.66] |
| NS | Instructions (G) | 1120.71 ± 1.14 | 1154.06 ± 1.90 | +2.98 [+2.82, +3.13] |
| NS | Peak (GiB) | 8.82 ± 0.06 | 8.39 ± 0.04 | −4.88 [−5.74, −4.01] |
| NS | Median (GiB) | 4.73 ± 0.06 | 4.66 ± 0.07 | −1.68 [−3.53, +0.20] |

### Which work ran?

Three separate full [counter runs](evidence/closure-conversion-counts.csv)
agreed by export. All 1,444,142 dispatched jobs completed in the machine.
The 127,883,408 `convert_fallback` calls count nonidentical root pairs
that require full conversion, including the new loop. Recursive conversion
visited 28,998,227 type pairs and 75,764,823 term pairs on its slow path.
It took 8,913,500 one-sided unfolding steps. Across all evaluation,
20,247,386 definition calls entered the body directly.

In three [Proofiler recordings](evidence/closure-conversion-samples.csv)
at different cycle periods, 86.5–86.8% of samples touched at least one
of the five functions in the last five columns. About 69% touched more
than one. These are overlapping call paths, with ranges across traces.
Inlining can remove a named frame entirely. For example, the counter
runs establish that the head loop executed despite zero standalone
`compare_heads` frames. Look for ways to reuse a checked application
in conversion, where avoiding both traversals could matter.

[Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/b1ec7d0)
marked ambiguous final switches as unknown using `--bound-exits`.
Omitted CPU time due to those intervals was at most 8.655, 15.276
and 111.633 ms. Those bounds do not cover other timing errors.
Retained scheduler time exceeded child CPU time by 6.84–6.93 s.
These captures support sample inspection only. All timings above
come from separate uninstrumented binaries.

### Does the default binary change?

The experiment is opt-in. Independently rebuild both revisions with the
feature **off** and synthetic PGO. In [four paired blocks](evidence/closure-conversion-default.csv),
A is `0d6f6db`, B is `a5ab9f0`. All 278 reports agreed, including resource
charges. Wall time changed by −0.44% [−3.51%, +2.72%].
User instructions increased 0.476% [0.475%, 0.478%] while L2 fills fell
1.84% [1.53%, 2.14%]. Peak RSS changed by −1.09% [−6.98%, +5.17%].
The 95% paired intervals describe the particular binaries.
Code layout and the training profiles can differ between builds even
with the same checker path.

### Did instruction delivery improve?

Use [36 system-wide PMU groups](evidence/closure-conversion-slots.csv)
on Init. Run each of the six orders once, alternating which group runs
first. Here A is the new standard binary, B enables register conversion
and C also specializes telescope reads. Each group counted all logical
CPUs during the check with 100% counter coverage. Other processes can
contribute.

Use twice `cpu_clk_unhalted.thread_any` as slot capacity on this four-wide
SMT2 processor. Divide `uops_retired.retire_slots` by capacity in each
group and average the two fractions. The supply group adds
`idq_uops_not_delivered.core` and `icache_64b.iftag_stall`. Divide the
first by capacity for the front-end fraction. The branch group adds
`uops_issued.any` and `int_misc.recovery_cycles_any`. Estimate bad
speculation as issued minus retired plus twice recovery cycles, divided
by that group's capacity. The back end gets the remainder.

| Init, slot share in % | Retiring | Front end | Bad speculation | Back end |
| --- | ---: | ---: | ---: | ---: |
| A | 31.22 ± 1.35 | 33.62 ± 0.16 | 16.29 ± 0.40 | 18.87 ± 1.28 |
| B | 31.04 ± 0.37 | 32.94 ± 0.11 | 16.65 ± 0.37 | 19.37 ± 0.21 |
| C | 30.97 ± 0.77 | 33.52 ± 0.24 | 16.57 ± 0.33 | 18.93 ± 0.76 |

The front-end fraction fell by 0.68 ± 0.19 percentage points in B versus A.
The change in undelivered slots was −2.45 ± 4.87 billion. Those 95%
Student intervals support a smaller share. The absolute saving remains
uncertain.

## Which changes helped on a fresh Arena check?

**None of the eight changes showed a clear wall time improvement.**
H had the lowest mean. Its paired interval spans 6.28% faster to 1.86%
slower. F took 5.71% longer [2.55%, 8.97%]. The default stays unchanged.

[Two Intel experiments](evidence/closure-variants.csv) tested
changes to evaluation and recovery against the same standard binary A
at `a5ab9f0`. Each block ran all 278 exports afresh on each binary.
All 52 suite runs produced 162 accepts and 116 rejects.
The two A rows give the controls for
B–F and G–I respectively. Each comparison uses A from the same block.

**Change the way an application passes its type to conversion.** Start
with B, the [register evaluator](#comparing-heads-in-registers). C uses
one loop for source arguments and substitutions during conversion. It
retains the checked value and its intrinsic type together when the
consumer needs both. D transports a judgment past unused binders after
matching syntax and typed captures. E caches how a Pi type reads its
arguments and repeats the reads affected by changed arguments. F lets
comparison borrow both the producer's and the caller's substitutions
before constructing graph nodes.

**Change elimination or recovery in the standard worker.** G keeps a
projection or recursor waiting for its constructor and evaluates just
the selected result when possible. H gives unresolved declarations
separate budgets and sums the work charged. I reuses a call
across additional unused binders during long retries. H and I matched
A's work and memory charges throughout Arena. Their effect on a long
GRH retry remains unknown.

| Full Arena | Wall (s) | Change (%) | User instructions (G) | Change (%) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| A · Standard | 146.14 ± 3.90 | — | 1647.226 ± 0.004 | — | 10.11 ± 0.21 |
| B · Registers | 147.56 ± 4.92 | +0.96 [−3.83, +5.98] | 1698.309 ± 0.010 | +3.101 [+3.101, +3.102] | 10.59 ± 0.22 |
| C · Shared binder loop | 147.79 ± 4.81 | +1.12 [−2.31, +4.67] | 1673.605 ± 0.006 | +1.601 [+1.601, +1.602] | 10.43 ± 0.22 |
| D · Typing across extra binders | 147.81 ± 3.10 | +1.16 [−2.32, +4.76] | 1716.545 ± 0.006 | +4.208 [+4.208, +4.209] | 10.61 ± 0.23 |
| E · Predecoded Pi domains | 148.50 ± 3.58 | +1.62 [−1.78, +5.14] | 1683.536 ± 0.011 | +2.204 [+2.204, +2.205] | 10.69 ± 0.22 |
| F · Two borrowed frames | 154.45 ± 1.99 | +5.71 [+2.55, +8.97] | 1848.760 ± 0.006 | +12.235 [+12.235, +12.235] | 10.80 ± 0.30 |
| A · Standard | 147.85 ± 7.51 | — | 1647.225 ± 0.008 | — | 10.08 ± 0.31 |
| G · Constructor demand | 149.01 ± 5.73 | +0.80 [−2.31, +4.01] | 1657.544 ± 0.010 | +0.626 [+0.626, +0.627] | 10.00 ± 0.12 |
| H · Concurrent retries | 144.41 ± 1.34 | −2.29 [−6.28, +1.86] | 1646.625 ± 0.012 | −0.036 [−0.038, −0.035] | 10.25 ± 0.34 |
| I · Calls across binder shifts | 147.96 ± 9.24 | +0.06 [−2.19, +2.35] | 1646.639 ± 0.005 | −0.036 [−0.036, −0.035] | 9.90 ± 0.26 |

Arithmetic means ± 95% Student intervals. The paired changes use log
ratios and 95% intervals. See [measurement conditions](#conditions-and-uncertainty).
The `registers` group balanced every position and ordered neighbor pair
across six blocks. The `standard` group did the same across four.

For the separate Init and Std tests, `vm` compares C and D to B in all
six orders. The `compiled` and `dual` pairs compare E and F to B in four
blocks each. On Std, C reduced instructions by 0.698% [0.695%, 0.701%]
and E by 1.507% [1.504%, 1.510%] against B. On Arena both still used
more instructions than A. C cut CPU time by 1.73% [1.27%, 2.18%] and
L2 line fills by 7.60% [7.12%, 8.08%] against A. Its wall interval still
includes both a gain and a loss.

## Register evaluator

The [typing loop](https://github.com/SaveTheRbtz/kefir/blob/0d6f6db47aae8e2c0563baeb70cf03c000e8a647/src/check/environment/kernel/machine/typing.rs)
checks an application once, returning its intrinsic type and a reference
to the argument. It checks even those arguments the function discards.
There are two changes from the [initial shared graph](#shared-graph).

* **Fused binders** use one local when the theorem statement and proof
  begin with the same binder domain. Each application can reuse a
  completed check only in its original scope. The caller still has to
  compare the actual result with its own expected type. A lambda whose
  result type is independent of its argument keeps that result directly.
* **Registers** hold up to eight arguments in source order. These are slots
  in a [stack array](https://github.com/SaveTheRbtz/kefir/blob/0d6f6db47aae8e2c0563baeb70cf03c000e8a647/src/check/environment/kernel/machine/typing/window.rs).
  A bound variable can select a slot directly. A compound expression can
  export the pending prefix into the graph. Reduction uses the same
  representation for short beta applications. Longer calls use additional
  batches during checking and the existing spill buffer during evaluation.

The [three-way comparison](evidence/closure-registers.csv) uses the
standard worker from `ca94eea` (A), fused binders from `70c6dbe` (B)
and fused binders plus registers (C). All builds used synthetic PGO and
fat LTO without counters. Each local export ran in all six orders.
The full suite ran in orders ABC, BCA and CAB. All nine fresh checks
matched 162 accepts and 116 rejects apiece. Each change below compares
with the standard worker in the same block. All intervals are 95%.
The [measurement details](#conditions-and-uncertainty) also apply here.

| Workload | Metric | Standard | Fused | Registers | Fused vs standard | Registers vs standard |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Init | Wall (s) | 3.516 ± 0.044 | 3.83 ± 0.29 | 3.73 ± 0.21 | +8.61% [+1.11, +16.67] | +6.10% [+1.59, +10.81] |
| Init | CPU (s) | 19.03 ± 0.22 | 19.33 ± 0.57 | 18.98 ± 0.58 | +1.50% [-1.17, +4.24] | -0.31% [-2.39, +1.81] |
| Init | Instructions (G) | 33.183 ± <0.001 | 34.396 ± <0.001 | 34.194 ± <0.001 | +3.657% [+3.654, +3.660] | +3.048% [+3.045, +3.052] |
| Init | L2 fills (G) | 1.129 ± 0.004 | 1.033 ± 0.009 | 1.039 ± 0.017 | -8.53% [-9.45, -7.59] | -7.95% [-9.48, -6.38] |
| Init | Branch misses (G) | 0.304 ± <0.001 | 0.317 ± <0.001 | 0.305 ± <0.001 | +4.29% [+3.99, +4.58] | +0.17% [+0.00, +0.33] |
| Init | Peak (GiB) | 2.109 ± 0.025 | 2.028 ± 0.015 | 2.024 ± 0.046 | -3.84% [-5.22, -2.44] | -4.07% [-6.77, -1.29] |
| Std | Wall (s) | 6.404 ± 0.027 | 7.185 ± 0.042 | 7.134 ± 0.043 | +12.20% [+11.58, +12.83] | +11.41% [+10.46, +12.36] |
| Std | CPU (s) | 33.52 ± 0.12 | 35.47 ± 0.40 | 34.508 ± 0.095 | +5.80% [+4.64, +6.98] | +2.94% [+2.62, +3.27] |
| Std | Instructions (G) | 59.094 ± <0.001 | 65.765 ± 0.001 | 66.034 ± 0.001 | +11.289% [+11.287, +11.292] | +11.744% [+11.742, +11.747] |
| Std | L2 fills (G) | 2.022 ± 0.007 | 1.924 ± 0.011 | 1.930 ± 0.017 | -4.83% [-5.35, -4.32] | -4.56% [-5.59, -3.52] |
| Std | Branch misses (G) | 0.540 ± <0.001 | 0.590 ± <0.001 | 0.564 ± <0.001 | +9.32% [+9.17, +9.47] | +4.42% [+4.30, +4.53] |
| Std | Peak (GiB) | 3.029 ± 0.041 | 3.46 ± 0.11 | 2.945 ± 0.077 | +14.20% [+9.13, +19.52] | -2.78% [-5.81, +0.34] |
| Arena | Wall (s) | 145.00 ± 5.44 | 150.08 ± 9.88 | 147.81 ± 1.75 | +3.49% [+0.45, +6.62] | +1.95% [-2.27, +6.34] |
| Arena | CPU (s) | 1081.23 ± 10.11 | 1103.17 ± 20.15 | 1088.46 ± 8.79 | +2.03% [+0.95, +3.12] | +0.67% [-0.05, +1.39] |
| Arena | Instructions (G) | 1645.547 ± 0.007 | 1714.093 ± 0.014 | 1711.618 ± 0.027 | +4.166% [+4.164, +4.167] | +4.015% [+4.013, +4.017] |
| Arena | L2 fills (G) | 60.47 ± 0.15 | 56.49 ± 0.66 | 56.47 ± 0.60 | -6.59% [-7.67, -5.49] | -6.62% [-7.55, -5.68] |
| Arena | Branch misses (G) | 14.398 ± 0.037 | 15.015 ± 0.024 | 14.483 ± 0.029 | +4.28% [+4.18, +4.38] | +0.59% [+0.45, +0.73] |
| Arena | Peak (GiB) | 10.13 ± 0.36 | 10.74 ± 0.41 | 10.42 ± 0.32 | +6.05% [-1.22, +13.86] | +2.91% [+0.55, +5.32] |
| Arena | Median (GiB) | 7.05 ± 0.17 | 7.42 ± 0.64 | 7.53 ± 0.28 | +5.19% [-1.46, +12.28] | +6.86% [+1.29, +12.73] |

The [regression tests](https://github.com/SaveTheRbtz/kefir/blob/0d6f6db47aae8e2c0563baeb70cf03c000e8a647/tests/closure_machine.rs) include a shared
lambda with a dependent result, a pair of proofs that differ only in one
let binding and applications at the eight-slot boundary. Serial replay
must reproduce the complete rejection, including accounting. Separate
differential runs checked 61 cases for each release and diagnostic build.
Both diagnostic builds also checked 84 projections at widths 2, 7, 8, 9
and 17, including wrong indices and ill-typed discarded arguments.


## Worker coverage and utilization

In separate diagnostic runs, [all three workers](evidence/closure-worker-counts.csv)
completed 1,444,142 of 1,444,142 attempts. Eleven exports dispatched jobs.
The register worker used standard typed conversion on 125,392,553 of
400,716,511 expected-type checks. This count includes identical IDs in
the denominator. The earlier private worker counted comparisons only
after identity. Neither fraction measures CPU time.

The fused and register builds count recovery from a prior checked
application and synthesis from a lambda body as inference fallbacks.
On the shared and fused builds a materialization counts a new environment
record. On the register build a slot exported from the array counts even
if the graph already has that record. Its bindings include beta reduction.

[Proofiler observations](evidence/closure-worker-service.csv) come from
one Linux O2 run per build with worker counters and switch recording.
During the register run, 33.92 unused CPU-seconds coincided with ready
checker threads and 101.87 did not. Mathlib first dispatched a worker
after 47.87 s. Its reader ran for 44.22 s and waited runnable for 3.65 s.
The eight Mathlib workers used 74.32 to 84.34 CPU-seconds each.
The first recording had overlapping CPU spans. We repeated the check
and used only the valid recording for scheduling data. Both yielded
identical event counts. The release timings above exclude tracing.

## Register evaluation on Zen 3

[Four paired trials per workload](evidence/closure-registers-zen3.csv)
compare the standard checker (`ca94eea`, A) with the opt-in register worker
(`e2b7c64`, B). Both used uninstrumented synthetic PGO, fat LTO, `znver3`
and a 16 GiB budget. All eight Arena checks matched all 278 reports. Both
versions accepted the standalone 7,856,803,652-byte NS proof four times.
The intervals are 95% as in the [measurement notes](#conditions-and-uncertainty).

| Workload | Metric | Standard | Registers | Paired change |
| --- | --- | ---: | ---: | ---: |
| Arena | Wall (s) | 44.18 ± 0.31 | 44.33 ± 0.55 | +0.348% [-0.621, +1.327] |
| Arena | Instructions (G) | 1912.747 ± 2.212 | 2006.692 ± 1.820 | +4.911% [+4.827, +4.996] |
| Arena | Peak (GiB) | 9.81 ± 0.50 | 9.29 ± 0.55 | -5.276% [-10.233, -0.045] |
| Arena | Median (GiB) | 5.63 ± 0.15 | 5.54 ± 0.19 | -1.552% [-4.359, +1.337] |
| NS | Wall (s) | 35.29 ± 0.37 | 35.24 ± 0.19 | -0.141% [-1.002, +0.727] |
| NS | Instructions (G) | 1121.267 ± 0.717 | 1162.784 ± 1.132 | +3.703% [+3.565, +3.841] |
| NS | Peak (GiB) | 8.80 ± 0.11 | 8.45 ± 0.05 | -3.933% [-5.406, -2.438] |
| NS | Median (GiB) | 4.79 ± 0.09 | 4.59 ± 0.06 | -4.299% [-5.507, -3.076] |

## Shared graph

The second version (`1b3fc7e`) checks a term and returns its intrinsic type together
with an operand for the enclosing application. A bound variable already
has a value. Other operands can keep their source expression and context.
Typing, substitution and conversion use the same IDs. Each nonidentical
pair goes directly to typed conversion. The private type table, virtual
frames and structural comparison pass are gone.

In [two fresh Intel pairs](evidence/closure-graph.csv), the standard
worker took 153.37 ± 1.69 s and this version took 153.75 ± 10.90 s
over 278 exports. All verdicts matched. The paired difference was
+0.24% (95% CI −7.64 to +8.80%). Instructions increased by 4.839%
[4.835, 4.842] and L2 fills decreased by 10.33% [8.30, 12.32].
Sampled peak RSS changed by +4.88% [−1.88, +12.10]. Init wall time
changed by +3.23% [−8.56, +16.54] and Std by +10.62% [+3.60, +18.12]
in three local pairs each. A denotes the standard worker
and B this shared graph. Both used the same build settings as the first version.

This version represents all lambda types by closures. Even a function
whose result type ignores its argument can therefore cause the checker to
materialize that argument and infer the result type again.

## First version with private substitutions

**Keep the standard worker as the default.** On the Intel i5-10210U the
prototype took 187.52 s versus 150.19 s for a fresh pass over 278 exports.
The paired increase was 24.9% (95% CI 23.2 to 26.5%). User instructions
rose 43.8%. Peak memory on Init fell 10.8%, but the full suite's sampled
peak grew 12.5%. Both machines used all available logical CPUs with the
normal scheduler. The prototype missed the one-minute Intel target.

[Raw paired trials](evidence/closure-machine.csv) use `A` for the standard
checker (`ca94eea`) and `B` for the opt-in evaluator (`8eef04f`). These
identifiers describe the measured Rust sources. Both builds used the
same pre-experiment documentation in the build directory. Every Arena
run matched all reports, with 162 accepts and 116 rejects. Charged work
or capacity changed on the 11 exports that used worker teams. Both checkers
also accepted the 7,856,803,652-byte Alpöge–Buckmaster proof on Zen 3.
The [GRH attempt](evidence/closure-grh.json) reached the one-hour cap
without a verdict. It used the 96 GiB build of the first prototype on
Zen 3. The process averaged at most 1.1 logical CPUs in 44 of 60
one-minute samples. The median sample was 1.00 CPU and the highest
was 23.67 of 24. These observations describe one attempt. The saved
resident bytes are snapshots. Final instructions and peak memory were
unavailable on timeout.

## How much ran in the first version?

One independent diagnostic on all 278 exports recorded
[per-export counts](evidence/closure-machine-counts.csv). These are event
counts from one pass. They do not estimate shares of CPU time.

| Event | Count |
| --- | ---: |
| Worker declaration attempts | 1,444,142 |
| Returned success before graph publication | 1,444,142 |
| Applications of a binder, including introduction checks | 531,049,298 |
| Virtual bindings created | 464,468,233 |
| Bindings materialized in the native graph | 271,499,955 |
| Comparisons after trivial identity | 521,756,146 |
| Calls to native typed conversion | 221,188,132 |
| Compound terms sent to ordinary inference | 672,407 |

The machine finished every worker attempt while still requesting native
conversion on 42.4% of its comparisons. Those calls can trigger further
reduction, elimination and proof classification. The inference counter
includes lambda synthesis, projection and metadata cases. It excludes
native leaf rules and internal calls made by the native helpers.

In this diagnostic the Proofiler trace showed 1,757.97 CPU-seconds
scheduled over 237.74 seconds on eight logical CPUs. Of the remaining
143.91 CPU-seconds, 76.13 coincided with runnable checker threads.
Mathlib first dispatched a proof worker 51.63 seconds after launch.
Its reader ran for 46.48 seconds and waited runnable for 5.15 seconds.
The eight Mathlib workers received 98.71 to 110.94 CPU-seconds each.
This single trace includes counter and recording overhead. The timed
builds below ran separately.

## Conditions and uncertainty

Rust 1.95.0, synthetic PGO, O3, one codegen unit, fat LTO, checked overflow,
a 16 GiB managed budget and no diagnostic features. Intel used native
code with mimalloc, purge delay −1, arena eager commit 1 and THP 2.
Windows used `znver3` and the system allocator. The [Windows method](README.md#zen-3-comparison)
describes the scheduling and counter checks. Arena revision
`0dd088221d2a36ce0479ee4652ca35a09a16cb97` supplied the fresh inputs.
No checked proofs or library-dependent preparation survived between checks.

Intel used three local pairs per export and two full-suite pairs in
opposite orders. Zen 3 used four pairs per workload. Entries are arithmetic
means ± two-sided 95% Student intervals. Paired changes use the geometric
mean of within-pair ratios and Student intervals on log ratios. With two
pairs, a close match between ratios can give a narrow interval even if
individual readings vary. Treat those intervals as provisional.

G means billions of events. Intel counts cover user space. L2 fills count
cache lines. Linux CPU time includes the per-process perf wrappers. Local
peaks use the process high-water mark. Linux suite memory sums active
checker RSS every 100 ms. Windows counts include kernel work on checker
time slices. Its 50 ms samples provide the working-set median and Arena
peak. NS uses the OS peak. The median column summarizes each run's median
over time. Samples within a run do not count as independent trials.

| Run | Metric | Standard | Closures | Paired change, 95% CI (%) |
| --- | --- | ---: | ---: | ---: |
| Intel Init | Wall (s) | 3.87 ± 0.73 | 4.91 ± 0.12 | +27.16% [+7.90, +49.85] |
| Intel Init | CPU (s) | 19.67 ± 1.18 | 26.39 ± 0.84 | +34.17% [+23.90, +45.30] |
| Intel Init | Instructions (G) | 33.181 ± 0.001 | 50.781 ± <0.001 | +53.041% [+53.037, +53.045] |
| Intel Init | L2 fills (G) | 1.147 ± 0.021 | 1.311 ± 0.021 | +14.29% [+10.65, +18.04] |
| Intel Init | Branch misses (G) | 0.305 ± 0.002 | 0.401 ± 0.003 | +31.52% [+30.30, +32.76] |
| Intel Init | Peak (GiB) | 2.08 ± 0.10 | 1.86 ± 0.17 | -10.78% [-18.40, -2.46] |
| Intel Std | Wall (s) | 6.61 ± 0.37 | 8.82 ± 0.53 | +33.56% [+21.75, +46.53] |
| Intel Std | CPU (s) | 34.48 ± 1.86 | 46.70 ± 2.39 | +35.44% [+35.01, +35.88] |
| Intel Std | Instructions (G) | 59.095 ± 0.004 | 93.501 ± 0.002 | +58.222% [+58.210, +58.234] |
| Intel Std | L2 fills (G) | 2.040 ± 0.013 | 2.363 ± 0.039 | +15.85% [+13.29, +18.47] |
| Intel Std | Branch misses (G) | 0.540 ± 0.001 | 0.719 ± 0.002 | +33.14% [+32.47, +33.82] |
| Intel Std | Peak (GiB) | 3.04 ± 0.22 | 2.87 ± 0.08 | -5.81% [-11.79, +0.57] |
| Intel Arena | Wall (s) | 150.19 ± 11.64 | 187.52 ± 12.07 | +24.85% [+23.23, +26.50] |
| Intel Arena | CPU (s) | 1088.61 ± 37.13 | 1376.28 ± 96.71 | +26.42% [+21.93, +31.08] |
| Intel Arena | Instructions (G) | 1645.548 ± 0.136 | 2367.046 ± 0.109 | +43.845% [+43.840, +43.851] |
| Intel Arena | L2 fills (G) | 60.767 ± 1.620 | 68.044 ± 1.101 | +11.97% [+7.28, +16.88] |
| Intel Arena | Branch misses (G) | 14.403 ± 0.039 | 17.975 ± 0.124 | +24.80% [+23.61, +26.00] |
| Intel Arena | Peak (GiB) | 9.81 ± 0.15 | 11.04 ± 0.14 | +12.52% [+12.18, +12.87] |
| Intel Arena | Median (GiB) | 6.89 ± 1.07 | 7.84 ± 0.29 | +13.76% [-6.10, +37.83] |
| Zen3 Arena | Wall (s) | 43.63 ± 0.35 | 45.84 ± 0.38 | +5.06% [+4.12, +6.01] |
| Zen3 Arena | Instructions (G) | 1913.495 ± 1.461 | 2671.125 ± 1.188 | +39.594% [+39.536, +39.652] |
| Zen3 Arena | Peak (GiB) | 9.54 ± 0.31 | 9.83 ± 0.31 | +2.99% [-1.39, +7.57] |
| Zen3 Arena | Median (GiB) | 5.37 ± 0.16 | 5.71 ± 0.16 | +6.34% [+3.45, +9.31] |
| Zen3 NS | Wall (s) | 34.89 ± 0.16 | 36.14 ± 0.22 | +3.57% [+2.54, +4.61] |
| Zen3 NS | Instructions (G) | 1122.310 ± 0.996 | 1590.527 ± 1.547 | +41.719% [+41.649, +41.789] |
| Zen3 NS | Peak (GiB) | 8.82 ± 0.02 | 8.64 ± 0.04 | -1.96% [-2.48, -1.43] |
| Zen3 NS | Median (GiB) | 4.69 ± 0.02 | 5.32 ± 0.09 | +13.32% [+11.66, +15.01] |

## Run it

Use a clean checkout of [`a5ab9f0`](https://github.com/SaveTheRbtz/kefir/tree/a5ab9f03f655346f789b68b22315de256f65f0ad)
for the final prototype or [`f99290c`](https://github.com/SaveTheRbtz/kefir/tree/f99290ce87b7e045f2957104b10001a4cc64ef7b)
for the first version. Run the commands below from that checkout so
the runner and checker use the same counter format. Build both programs
with the same Rust toolchain. The control below uses the regular worker on the
same source tree. The recorded comparisons used the preceding checker from
`ca94eea` as the control. Train separately on the generated inputs.

```sh
export CARGO_PROFILE_RELEASE_LTO=fat
export CARGO_PROFILE_RELEASE_OPT_LEVEL=3
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export KEFIR_PGO_PROOF_THREADS=auto
features=short-graph-hash,large-graph-cache
CARGO_TARGET_DIR=target/control KEFIR_PGO_FEATURES=$features \
  sh scripts/pgo/build.sh --synthetic
CARGO_TARGET_DIR=target/closures KEFIR_PGO_FEATURES=$features,closure-machine \
  sh scripts/pgo/build.sh --synthetic
python3 scripts/bench/arena.py --baseline target/control/pgo/kefir \
  --checker target/closures/pgo/kefir --pairs 2 --candidate-first \
  --exports target/arena-corpus/exports --results target/arena-corpus/results.json \
  --events instructions:u,l2_lines_in.all:u,branch-misses:u \
  --allow-accounting-changes --output target/closure-pairs.json
```

Use the [allocator options](README.md#native-baseline)
on both sides to match the Intel measurements. The L2 event is specific to
the test CPU. Run the [worker regression tests](https://github.com/SaveTheRbtz/kefir/blob/a5ab9f03f655346f789b68b22315de256f65f0ad/tests/closure_machine.rs)
and collect coverage with a separate diagnostic build.

```sh
cargo test --locked --features closure-machine-stats --test closure_machine
cargo build --release --locked --features short-graph-hash,large-graph-cache,closure-machine-stats
python3 scripts/bench/arena.py --checker target/release/kefir --closure-stats \
  --exports target/arena-corpus/exports --results target/arena-corpus/results.json \
  --allow-accounting-changes --output target/closure-counts.json
```

For one file, set `KEFIR_MACHINE_STATS=1` and `IN` on the diagnostic
process. Each active worker emits one `MACHINE` line at thread exit.
The ordinary feature compiles out counter collection and printing.

## Follow one application in the first version

1. [Judge the source](https://github.com/SaveTheRbtz/kefir/blob/8eef04f0bbafe8fddf0d4a3976b3505e5e420699/src/check/environment/kernel/machine/typing.rs).
   To check `f a`, synthesize the type of `f`, expose its next binder and check
   `a` against that domain. This step also checks arguments a reduction discards.
   For a constant, check the occurrence and universe instance before returning
   its type as suspended syntax. The local table stores each expression's own
   type under its exact environment. An expected type never becomes a cache entry.
2. [Delay substitution](https://github.com/SaveTheRbtz/kefir/blob/8eef04f0bbafe8fddf0d4a3976b3505e5e420699/src/check/environment/kernel/machine.rs).
   Extend the codomain's environment with the checked argument and its caller
   context. A closed result needs no environment. An unused argument can leave
   a gap so outer variable indices still refer to the correct bindings.
3. [Compare closures](https://github.com/SaveTheRbtz/kefir/blob/8eef04f0bbafe8fddf0d4a3976b3505e5e420699/src/check/environment/kernel/machine/conversion.rs).
   Walk both heads using an argument stack. Beta reduction and let substitution
   extend temporary environments. Only a positive structural comparison finishes
   the operation here. The stack and step allowances bound speculative work.
4. On an inconclusive comparison, discard its private frames, materialize the
   original two types and call ordinary typed conversion. This preserves the
   existing rules for unfolding, elimination, eta and proof irrelevance. The
   surrounding application continues with the arguments it already checked.
   An incomplete declaration takes the usual repair route.

The machine charges its frame and judgment buffers separately from the retained
native graph. Only native values can enter that graph. Returning a Boolean
from a structural comparison lets the next comparison reuse the same scratch
space. Ending the declaration invalidates all virtual frame indices, even
when native values survive.
