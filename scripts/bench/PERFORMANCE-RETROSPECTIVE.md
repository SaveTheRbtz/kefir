# Which experiments made fresh checks faster?

**Changing how a proof is checked produced the largest reduction in
work.** In [four fresh Intel pairs](PERFORMANCE-TARGET.md), the
integrated graph cut CPU time by 19.9% [18.3%, 21.4%] and elapsed time
by 16.5% [9.5%, 22.9%]. Peak RSS rose 19.1% [12.2%, 26.5%].
The [substitution compiler](#what-reached-the-full-suite) then cut the
optional graph's time from 95.35 ± 2.99 s to **90.76 ± 3.47 s** in a
separate four-pair comparison.

The [eight graph retention controls](evidence/graph-carry-arena.csv) took
**92.03 ± 2.24 s** and **661.88 ± 3.63 CPU-s**. Reaching one minute
on eight logical CPUs requires eliminating **27.48 ± 0.40%** of checker
CPU work even at perfect occupancy. [Halving Mathlib's work after launch](#could-mathlib-alone-get-us-to-a-minute)
still leaves work to cut on other proofs.

**Where I went wrong.** I gave two small proofs too much influence.
Init and Std predicted lower peak memory for the graph. All four
original Arena pairs used more. I also overvalued lower instruction
counts. Of [57 reductions](#which-results-changed-the-decision),
50 were too small to cover even 5% of the CPU gap at unchanged
cost per instruction. Faster code sometimes came from cheaper accesses
or earlier starts instead.

**What changes now.** Compare a working evaluator on all 278 exports
early. Test demand through the last consumer, measure which live state
an allocation displaces and locate the last worker to finish. Use
smaller proofs to distinguish competing explanations. In the [new
tests](#which-changes-survived-the-larger-proofs) the same reader saved
instructions on Std and CSLib, but added work on the other 276 exports
combined. [Reversing the order on fresh runs](#would-it-have-been-better-to-predict-no-gain)
also caught an apparent 3.49% gain that failed to repeat.

| Question | Where to look |
| --- | --- |
| What should we build next? | [Work and release time](PERFORMANCE-TARGET.md) · [Priorities](#next-experiments-in-order) · [Build effects](#does-the-build-change-the-answer) · [How to run the experiment](PERFORMANCE.md#choose-the-next-experiment) |
| Have we tried it before? | [Find a mechanism and its controls](#how-to-find-an-earlier-attempt) · [Where the instruction estimate failed](#what-would-an-instruction-cutoff-have-missed) |
| Which changes worked? | [Nine independent choices](#separate-the-decisions-before-changing-the-code) · [Successes and failures](#what-succeeded-what-failed-and-why) · [Combined result](#did-the-four-changes-work-together) · [Latest tests](#which-changes-survived-the-larger-proofs) |
| How did we pick the wrong explanation? | [Proof mix](#can-one-proof-reverse-the-conclusion) · [Memory lifetime](#did-the-smaller-table-cause-the-higher-peak) · [Interactions](#do-independent-choices-save-independent-amounts-of-work) · [Overlap](#does-starting-earlier-explain-the-reduction-in-memory) · [Cache hits](#which-lookups-did-the-compiler-remove) |
| Where can we shorten testing? | [Meaningful gains](#was-the-gain-large-enough) · [Repeat priorities](#which-comparisons-deserved-more-time) · [Saved controls](#which-measurements-can-we-reuse) |
| Where are the numbers? | [First 48 hours](evidence/retrospective-effects.csv) · [Subsequent trials](evidence/retrospective-later.csv) · [New predictions](#which-early-signals-transferred-to-cslib) · [All measurements and exclusions](#audit-trail) |

## What changed over the two days?

The original review covers the 48 hours ending **2026-12-19 09:28 UTC**
through `2744617`. The [later experiments](evidence/retrospective-later.csv)
test decisions from that review through 16:09 UTC. Together they cover
**468 distinct full runs and 74 comparisons**. The runs occupied 16 h
30 min, excluding builds, small tests and profiling. Keep the later 14
comparisons separate from the original 60 when evaluating a prediction.

The [new tests of that strategy](#which-early-signals-transferred-to-cslib)
add 32 fresh runs in six comparisons, bringing the total to **500 runs
and 80 comparisons**. They separate [work inside a reader](#what-survived-the-optimized-build)
from [competition between readers](#what-did-a-third-reader-change).

The first 16 follow-up runs cover [typed operands](#did-skipping-typed-operands-cut-whole-proof-work),
[the reader and binding paths](#which-savings-reached-arena). The next
16 cover [substitution and overlap](#what-reached-the-full-suite).
The [substitution trace](#how-far-can-the-new-evaluator-go) tests what
remains. Eight [lookup runs](evidence/lookup-arena.csv) and ten
[operand runs](evidence/operand-arena.csv) brought the count to
550 checks. Another [sixteen checks](evidence/graph-carry-arena.csv)
bring it to **566 distinct full checks in 96 comparisons**. Keep the
66 follow-up runs separate from the first 500 when testing predictions.
The [replication test](evidence/replication-arena.csv) uses 12 more runs
outside that archive, eight on compiled reductions and four on streaming.

| Intel Arena, four runs each | Elapsed (s) | Checker CPU (s) | Instructions (billions) | Peak RSS (GiB) | Other CPU (s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Opening control, 109A (`be499dc`) | 145.78 ± 3.04 | 993.82 ± 15.68 | 1,488.593 ± 0.005 | 8.71 ± 0.25 | 150 ± 35 |
| Ordinary worker at the end, 1041A | 120.14 ± 4.95 | 860.39 ± 6.82 | 1,400.214 ± 0.007 | 8.12 ± 0.27 | 41 ± 35 |
| Optional graph, 1041B | 113.88 ± 13.12 | 773.17 ± 24.56 | 1,257.282 ± 0.003 | 9.92 ± 0.46 | 73 ± 83 |

The first and second rows were measured at different times under different
load. They show where we started and ended. Only the last two rows were
interleaved. The ordinary path improved on work and the graph removed
more work at a memory cost. The largest clear CPU saving came from the
replacement evaluator. The clearest elapsed gain came from placing related
declarations together only when their graphs fit. The most consequential
reversal came from a different proof on another host.

Of 16 changes to checker source or PGO in the window, 12 were performance
changes to the checker, one changed training, one reverted a comparison
order that slowed GRH, one recovered proof coverage and one
added a regression test. A successful prototype remains experimental
until its memory, correctness and portability evidence warrants a default.

## What would a minute require?

The [four pairs](evidence/value-dag-arena.csv) compare the ordinary worker
at `324331b` with the optional graph. Each run freshly checked all 278
exports, with 162 acceptances and 116 rejections. The estimates below use
the graph runs. Intervals throughout are nominal two-sided 95% Student
intervals across blocks. A single trace describes only that execution.

* **Total work.** At 113.88 ± 13.12 s elapsed and 773.17 ± 24.56 CPU-s,
  occupancy was 85.10 ± 6.85%. Eight logical CPUs can supply 480 CPU-s
  in a minute. Even perfect occupancy leaves **293.17 ± 24.56 CPU-s**
  to remove, or 37.90 ± 1.95% computed per run. At the observed mean
  occupancy the allowance is about 408 CPU-s. SMT throughput can change
  with occupancy, so remeasure service after changing the schedule.
* **When work becomes available.** Mathlib reached eight process threads
  at 34.35 ± 4.50 s with 361.37 ± 11.90 CPU-s still to execute. Even
  granting it all eight lanes immediately puts its finish at **79.52 ±
  5.96 s** at fixed cost. At the same launch time it needs 43.1 ± 11.6%
  less remaining CPU service even with no competition. This is a second
  constraint on the same work. Adding it to the total would double count.
* **Which proofs matter.** Mathlib and CSLib alone consumed an estimated
  523.90 ± 19.33 CPU-s. Mathlib, CSLib and Arena's Navier–Stokes Euler
  export accounted for 125.95 of 142.93 billion saved instructions.
  Init and Std accounted for 5.79 billion. The rest of the suite ran
  5.58 ± 2.67 s beyond Mathlib's exit. Check the actual last finisher.

These [process estimates](evidence/retrospective-graph.csv) use the last
observed user and system ticks and the midpoint of the first transition
to at least eight threads. The largest time bracket was 102 ms. Sampling
misses the final partial interval. Thread presence approximates dispatch.
Proofiler distinguishes running, runnable and blocked threads.

## Separate the decisions before changing the code

Use these as independent questions about a design. Each can vary while
the others stay fixed. Their effects can interact, especially when a
smaller allocation lets a graph survive to the next declaration.

| Decision | Two choices to compare | What to hold fixed or count |
| --- | --- | --- |
| Demand | Construct a value now or check its premises without materializing it | Same original operands checked, new values built, forced later |
| Identity | Key by source occurrence, substitution or exact structural value | Reuse policy fixed, distinct keys per verified result, full collision checks |
| Reuse | Remember a value, a provisional type or a completed judgment | Same keys, count downstream checks actually avoided and new probes |
| Retention | Discard at a scope boundary or carry across declarations | Same entries, first changed admission, evictions, live bytes and growth peaks |
| Recovery | Retry one incomplete equation or replay the declaration | Same proof rules and limits, failed work and work repeated after fallback |
| Layout | Place the same information together, inline or in separate arrays | Same logical capacity and traversal, bytes per row, fills and service per visit |
| Primitive | Change one operation, for example a scalar scan to a vector scan | Same data, activation count, generated instructions and transferred bytes |
| Code generation | Change optimization flags or training distribution | Identical source and checks, compiler, training inputs, binary hashes |
| Schedule | Change release time, placement or which worker takes a job | Same job set, ready deficit, last join, sharing lost, concurrent peak |

Proof family, size, CPU count, memory budget and competing load are **test
conditions**. Cross them with the decisions above. Treat the proof verdict,
resource contract and reproducible build as gates on every combination.
The CSV labels each experiment by its main decision. A combined change or
replacement evaluator gets its own label until an ablation separates it.

### Which results changed the decision?

**Five of 96 comparisons resolved an elapsed gain. Five resolved a
slowdown.** The other 86 leave the sign open. Below are all ten,
relative to each experiment's own control. Percentages use paired
log ratios with nominal 95% intervals. Effects from overlapping
designs cannot be added.

| Trial | Change | Pairs | Elapsed change (%) | CPU change (%) |
| --- | --- | ---: | ---: | ---: |
| 1350B | [Integrated evaluator](#did-the-four-changes-work-together) | 4 | −16.48 [−22.89, −9.54] | −19.87 [−21.40, −18.32] |
| 1365B | [Third foreground reader](#what-did-a-third-reader-change) | 4 | −5.81 [−10.71, −0.64] | +1.26 [+0.38, +2.15] |
| 1487E | [Substitution compiler including binders](#what-reached-the-full-suite) | 4 | −4.82 [−8.78, −0.69] | −3.86 [−4.28, −3.44] |
| 504B | [Group related declarations when graphs fit](#4-release-useful-work-early-enough) | 4 | −2.13 [−2.97, −1.28] | −1.45 [−1.95, −0.94] |
| 1431B | [AVX2 input validation](#which-savings-reached-arena) | 2 | −1.83 [−2.84, −0.81] | −0.07 [−3.46, +3.44] |
| 171B | Fill idle slots up to a byte limit | 4 | +2.38 [+0.77, +4.03] | +1.33 [+0.37, +2.29] |
| 1284B | Inline one binding in the environment ID | 2 | +2.66 [+0.49, +4.88] | +0.98 [−1.34, +3.36] |
| 1415B | [Skip typed operands during head reduction](#did-skipping-typed-operands-cut-whole-proof-work) | 2 | +2.73 [+0.75, +4.76] | +1.38 [−5.23, +8.45] |
| 405B | Split inference keys and change lookup layout | 4 | +4.07 [+1.25, +6.98] | +0.82 [+0.30, +1.34] |
| 731B | [Early independent graph](#1-change-the-owner-of-the-proof-work) | 2 | +19.22 [+12.04, +26.87] | +22.33 [+9.68, +36.43] |

Three design lessons stand out. The graph went from the largest loss
to the largest win as it gained responsibility for the whole proof.
The third reader spent **more** CPU to finish sooner. Choosing solely
by instruction count would have favored the slower split lookup. Track the
work removed, what it costs to run the rest and when that work can
start. Test all three on the integrated binary.

Run `python3 -B scripts/bench/retrospective.py --all` to include the
follow-ups. Of 1,146 minutes of fresh checks, 909 went to 69 comparisons
whose intervals fell short of removing a tenth of the CPU gap. Another
24 were unresolved. Three cleared it, the two overlapping graph evaluations
and the substitution compiler. Only 1350B cleared a tenth of **both**
gaps. The 57 instruction reductions include the invalid accounting
experiment 1210B. Excluding it leaves 49 of 56 below the 5% threshold
at unchanged cost per instruction. The elapsed table is unchanged.
These intervals describe a search with shared controls, many tests and
[selection effects](#how-much-depends-on-choosing-the-best-result-after-the-search).
Confirm a result selected this way on fresh blocks.

### Which part of an elapsed change came from the checker?

Two schedules filled more of the machine. One finished later. Across
the 96 comparisons the largest absolute term in the mean change
was checker CPU in 31, other busy CPU in 60 and the remaining capacity
in five. Only **six** changes in average other busy CPUs had a nominal
95% interval excluding zero. This ranking describes the observations.
It cannot establish that other programs caused 60 results.

| Trial, four pairs each | Elapsed | Checker | Other | Remaining | Other busy CPUs |
| --- | ---: | ---: | ---: | ---: | ---: |
| 171B, fill idle slots | +3.08 ± 2.11 | +1.55 ± 1.11 | +4.22 ± 2.22 | −2.68 ± 1.20 | +0.25 ± 0.13 |
| 1365B, third reader | −5.86 ± 5.16 | +1.09 ± 0.77 | −1.87 ± 4.24 | −5.08 ± 0.85 | −0.13 ± 0.33 |
| 1350B, integrated evaluator | −19.84 ± 8.65 | −21.34 ± 1.71 | +0.31 ± 7.43 | +1.19 ± 0.45 | +0.10 ± 0.50 |

Run `python3 -B scripts/bench/retrospective.py --balance` for every
trial. The first four numbers are seconds, candidate minus control.
Divide checker CPU and other busy CPU by eight. Subtract both from
elapsed **within each run** to get the remaining capacity. Take paired
differences before estimating Student intervals. The means add up to
rounding. The interval widths need not add. The final column divides
other CPU by each run's elapsed time before differencing.

Both schedules consumed more checker CPU. For 1365B the fall in
remaining capacity outweighed that cost, consistent with the
[separate idle ticks](#what-did-a-third-reader-change). For 171B other
busy CPU alone exceeded the slowdown by point estimate. For 1350B the
checker saved more time than the final elapsed gain despite leaving
more capacity unused. Use the CPU result to choose between reducing
proof work and finding ready tasks. Use a timeline to distinguish
competition from waiting for a dependency. Never subtract other busy
time to predict an uncontended result.

The archives use Linux host CPU ticks bracketing each check, less
child CPU time. The outside sampling window can include small amounts
of runner activity. The [28 replay observations](evidence/retrospective-replay.csv)
recover that field from the original reports matched by image, block,
arm, elapsed time, CPU time and instructions. The four overlapping
1214 observations agree with the earlier archive and count once.

### How did each decision fare?

**I spent 7 h 53 min of the 19 h 6 min of full checks on reuse and
layout.** Nine of these 38 comparisons showed lower CPU time. One
resolved an elapsed gain individually. Several contributed to the
[integrated evaluator](#did-the-four-changes-work-together), which saved
19.84 ± 8.65 s. Compare the endpoints of a design early and use isolated
tests to explain what changed.

All 96 comparisons are included. Each metric counts **lower / higher**
values across the entire nominal 95% interval on paired log ratios.
The remaining comparisons were inconclusive or missing a measurement
(instructions in 416B and peak RSS in 1379B).

| Primary decision | Trials | Minutes | Instructions | CPU time | Wall time | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Demand | 9 | 114.0 | 5 / 4 | 1 / 0 | 0 / 1 | 1 / 0 |
| Identity | 3 | 49.0 | 2 / 1 | 0 / 0 | 0 / 0 | 0 / 0 |
| Reuse | 23 | 269.1 | 18 / 5 | 5 / 1 | 1 / 0 | 0 / 3 |
| Retention | 7 | 81.6 | 6 / 1 | 1 / 0 | 0 / 0 | 0 / 0 |
| Recovery | 1 | 9.5 | 0 / 1 | 0 / 0 | 0 / 0 | 0 / 0 |
| Layout | 15 | 204.0 | 6 / 8 | 4 / 1 | 0 / 2 | 1 / 0 |
| Primitive | 11 | 115.2 | 10 / 1 | 1 / 0 | 1 / 0 | 0 / 0 |
| Code generation | 1 | 17.3 | 0 / 1 | 0 / 0 | 0 / 0 | 0 / 0 |
| Schedule | 13 | 146.1 | 1 / 7 | 1 / 5 | 2 / 1 | 0 / 2 |
| Combined changes | 8 | 85.1 | 7 / 1 | 2 / 0 | 1 / 0 | 0 / 1 |
| Replacement evaluators | 5 | 54.8 | 2 / 3 | 1 / 2 | 0 / 1 | 0 / 2 |
| **All** | **96** | **1,145.7** | **57 / 33** | **16 / 9** | **5 / 5** | **2 / 8** |

Run [`python3 -B scripts/bench/retrospective.py --all`](retrospective.py) to
reproduce the table. The 628 observations across comparisons represent
566 distinct runs. Split each run's duration equally among its comparisons
and use the full observation in each estimate. Minutes exclude builds,
diagnostics, smaller proofs and queueing. Include the broken accounting
trial 1210B for time spent. It accounts for the sole apparent retention
CPU win. The trials include shared controls, repeats of the same images,
and combinations of earlier changes. Treat counts as a record of choices.
They cannot rank the intrinsic value of the nine decisions.

Compare the first 500 runs with the [follow-ups](#testing-the-revised-strategy)
by omitting `--all` or passing `--followups`. The
[paired margin](#was-the-gain-large-enough) measures scale. A small
improvement can still justify its cost if it enables a larger design
or simplifies a hot path.

For example, a memo keyed by expression and substitution chooses an
**identity**. Storing a successful judgment instead of a reduced expression
changes **reuse**. Dropping it when a declaration ends changes **retention**.
Giving the first child a fixed position changes **layout**. A single
“cache improvement” can change all four. If size changes admission, compare
both designs at the same admission decisions, then release that constraint
and measure the deployment policy. This separates the direct effect from
the effect through retention.

### Were the instruction savings large enough?

**I overestimated how much time small reductions could buy.** Of the 47
comparisons with a clear instruction reduction, 43 fell short of closing
5% of their CPU gap even at the control's cost per instruction. They
accounted for 590 of the 643 minutes spent on these comparisons. Ten of
the 43 did save measurable CPU time. Keep cheap gains, but test a design
with greater reach before investing in more variants of the same change.

| Share of CPU gap at the control rate | Cleared | Unresolved | Fell short | Minutes on those falling short |
| --- | ---: | ---: | ---: | ---: |
| 1% | 17 | 2 | 28 | 398.6 |
| 5% | 4 | 0 | 43 | 590.2 |
| 10% | 3 | 1 | 43 | 590.2 |

For each pair, price B's instructions as `C* = CPU_A × I_B / I_A`. Test
`CPU_A − C* − fraction × (CPU_A − 480)` against zero using a paired 95%
Student interval. This scenario holds execution cost fixed within the pair.
It differs from the [symmetric split of observed time](#where-the-seconds-went),
which lets costs change in both arms. The [review script](retrospective.py)
also tests the residual `CPU_B − C*`. The residual was clearly positive
in **three** comparisons, negative in **seven** and unresolved in **37**.
It includes changes in stalls, kernel work and host conditions. These
observations give little support to a general explanation that slower
execution consumed the savings. Excluding the [accounting failure](#can-a-correct-report-hide-a-lifetime-bug)
leaves 42 shortfalls out of 46 reductions at 5%, with six negative residuals.
The counts use nominal intervals on selected comparisons with shared controls.

Three examples show why the next experiment depends on the mechanism.

* **Fewer instructions.** At the control rate, the whole-proof graph
  (1041B) saved 87.8 ± 0.7 CPU-s. The measured residual was +0.6 ± 21.9
  CPU-s. Test which traversals disappeared across large proofs.
* **Cheaper execution.** Storing the first binding beside its parent
  (1065B) saved 11.0 ± 0.7 CPU-s at the control rate. A further
  23.5 ± 12.7 CPU-s came from lower cost per instruction. Compare
  memory traffic at matched lookup counts before changing placement again.
* **Earlier completion.** The third reader (1365B) barely changed the
  instruction count and added 8.72 ± 6.12 CPU-s. It reduced time outside
  the CPU floor by 7.0 ± 4.6 s. Check the [last finisher](#what-did-a-third-reader-change).

For the [four runs of 1397B](evidence/retrospective-recheck-arena.csv),
closing a tenth of the remaining service gap at the same rate calls for
**35.89 ± 0.51 billion fewer instructions**, or 3.08 ± 0.04% of the
total. Compute `0.1 × I × (1 − 480 / CPU)` per run. Use this scale for
choosing a project that removes work. A design that improves locality or
overlap needs a separate prediction for service or the last finish.

### When would counting instructions have picked the wrong change?

In the original 60 comparisons, 59 had counters and 36 had an instruction interval
entirely below zero. In those 36, CPU time clearly fell in six, rose in
one and remained unresolved in 29. Wall time fell in one, rose in one
and remained unresolved in 34. Peak RSS rose in five. These counts use
the same nominal intervals as the table above. An unresolved result
includes useful gains and harmful regressions.

An instruction-only rule would have favored splitting the inference keys
(405B), which cut instructions by 0.043% [0.042%, 0.044%] but added
0.82% [0.30%, 1.34%] CPU time. It would have discarded the reverse
binding edge (148B), which added 0.140% [0.139%, 0.141%] instructions
but saved 0.53% [0.27%, 0.78%] CPU time. For
changes to memory access, measure the cost per visit on the same requests.
Reserve the question of elapsed time for the whole job.

### Did the graph look faster because it shifted work to cheaper exports?

**Very little of the saving came from that shift.** Each run checked the
same 278 exports, but each export's fraction of the instructions could
change. In the four integrated graph pairs (1350B), I split the measured
difference into the effect of changing the number of instructions,
redistributing them across exports and changing the cost per instruction
within each export.

| Graph minus ordinary | Total difference | Instruction count | Distribution across exports | Rate within exports |
| --- | ---: | ---: | ---: | ---: |
| Checker task clock (CPU-s) | −172.50 ± 13.97 | −139.64 ± 1.03 | −1.81 ± 0.36 | −31.04 ± 14.68 |
| L2 fills (billions) | −16.59 ± 0.51 | −6.38 ± 0.03 | −0.091 ± 0.007 | −10.12 ± 0.51 |
| Branch misses (millions) | −2,424 ± 36 | −1,840 ± 2 | −69.1 ± 0.2 | −515 ± 36 |

The early graph (731B) also reduced L2 fills within exports, by
14.67 ± 1.57 billion. Extra instructions cost 14.42 ± 1.48 billion
fills and checker CPU **rose 22.3% [9.7%, 36.4%]**. Track both visits
and cost per visit. A lower rate alone could have selected either graph.

I [replayed the first 77 comparisons](evidence/retrospective-event-changes.csv)
with [the same split](README.md#timing-variation). Of 76 with per-export
counters, adjusting for the distribution never reversed the estimated
direction of the L2 or branch rate contribution. It did move **two** L2
intervals across zero. For universe scope reuse (1116B), the pooled rate
accounted for 511 ± 500 million fewer fills. Within exports it accounted for
486 ± 500 million fewer. The reduction in total fills remained clear.
Only nine comparisons included per-export task clocks. None reversed
direction. Look for the mechanism inside the expensive exports first.

Each pair weights the rate change by its mean instruction count.
A lower rate within an export can still mean it executed different code
or shifted work between declarations. The task clock
uses the per-checker perf counters. The CPU totals elsewhere include
child process accounting. In the CSV, `_m` counts millions, `task_s`
counts CPU-seconds and `_half95` gives a paired 95% half-width.
`pooled_rate` combines the distribution and within-export terms in
each block. Their intervals cannot be added.

### Do independent choices save independent amounts of work?

Two groups in the [run table](evidence/retrospective-runs.csv) include
all four builds needed to answer this. A has neither change, B and C have
one each, D has both. Within each block compute **(D − C) − (B − A)**
on the raw count. Average those four differences and form a 95% Student
interval across blocks. This keeps the shared control in its own block.
A positive difference means the combination used more than adding
the two changes to A would predict.

| Effect of B | Metric | Alone, B − A | With C, D − C | Interaction |
| --- | --- | ---: | ---: | ---: |
| Reverse binding edge with direct argument checking (148) | Instructions, billions | +2.085 ± 0.010 | +3.706 ± 0.018 | +1.620 ± 0.016 |
| Reuse first head classification with small universe scopes (212) | Instructions, billions | −20.369 ± 0.009 | −19.850 ± 0.007 | +0.518 ± 0.010 |
| Same builds (212) | L2 fills, billions | +1.005 ± 0.710 | −0.149 ± 0.264 | −1.154 ± 0.669 |

In 148, Mathlib alone accounted for 0.928 ± 0.018 billion of the
extra instructions. In 212, looking only at B would suggest a traffic
penalty that the combined build did not clearly show. The interaction
in elapsed seconds was +2.87 ± 6.82 for 148 and −5.11 ± 9.30 for 212.
Neither resolves an elapsed effect. The measurements include compiler
layout and separate training of each binary. Do not infer a particular
cache conflict or redundant proof step from these differences alone.

## Where the seconds went

For a run let `P` be the CPU grant, `C` checker CPU seconds, `I` counted
instructions and `T` elapsed seconds. Put `r = C / (P × I)` and
`g = T − C/P`. Within a pair, bars mean the average of its two arms.

```text
ΔT = mean(r) × ΔI  +  mean(I) × Δr  +  Δg
```

This identity splits the work and rate interaction equally. Compute each
term per pair, then estimate its mean and uncertainty. Means add before
rounding. The intervals are correlated. The rate includes CPU service
outside the user instruction counter. It can move with frequency, SMT,
kernel work and stalls. The gap includes startup, unavailable work and
competition. Neither residual establishes a cause.

| Experiment | Instruction count (s) | CPU cost per instruction (s) | Outside CPU floor (s) | Elapsed change (s) |
| --- | ---: | ---: | ---: | ---: |
| Stack guard, 120B | −0.74 ± 0.01 | +0.37 ± 0.31 | +1.03 ± 1.88 | +0.66 ± 2.06 |
| Split lookup, 405B | −0.05 ± 0.01 | +0.97 ± 0.58 | +4.07 ± 3.55 | +4.99 ± 3.42 |
| Synthetic training, 455B | +0.17 ± 0.01 | −1.17 ± 2.12 | −1.14 ± 13.39 | −2.13 ± 15.47 |
| Conditional placement, 504B | −1.19 ± 0.01 | −0.43 ± 0.57 | −1.05 ± 1.33 | −2.68 ± 1.05 |
| Compact constant metadata, 561B | −1.22 ± 0.01 | −1.41 ± 0.49 | −0.06 ± 2.75 | −2.69 ± 2.82 |
| Application decoding, 835B | −0.66 ± 0.01 | +0.14 ± 0.90 | −1.61 ± 3.45 | −2.13 ± 3.85 |
| Whole-proof graph, 1041B | −10.98 ± 0.20 | +0.08 ± 2.89 | +4.65 ± 8.54 | −6.26 ± 11.17 |

All rows here have four pairs. For legibility, half-widths below 0.01 s
are displayed as 0.01 s. [Full precision and the remaining comparisons](evidence/retrospective-effects.csv)
are available. [The paired summary](README.md#timing-variation) now computes
this split automatically on compatible reports.

Across 60 comparisons, **one** wall interval was wholly favorable, three
wholly unfavorable and 56 crossed zero. For CPU time the counts were 7,
6 and 47. Of 59 comparisons with counters, 36 had clearly lower instruction
counts. Six of those also had clearly lower CPU time, one had higher CPU
time and 29 were unresolved. Instruction and wall estimates pointed in
opposite directions 24 times. L2 fills and CPU estimates disagreed 20
times. These are descriptive counts of selected, often related tests.
They give no success probability for a new idea.

## What succeeded, what failed and why

### 1. Change the owner of the proof work

[Adding a graph to an existing argument lookup](PERFORMANCE-APPLICATIONS.md#can-the-graph-itself-carry-the-argument-check)
increased Init instructions by 44%. The complete evaluator went through
several materially different designs. Their controls also changed. Compare
each row only to its own control.

| Graph experiment | Pairs | Instructions | CPU time | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| 731B, early graph | 2 | +38.59% | +22.33% [9.68, 36.43] | +12.01% [−7.66, 35.87] |
| 928B, added caching | 2 | +26.68% | +24.84% [21.96, 27.80] | +17.68% [−33.71, 108.93] |
| 986B, broader sharing | 2 | +2.60% | +0.41% [−4.26, 5.31] | +19.79% [−19.79, 78.88] |
| 1000B, opt-in path | 2 | −4.05% | −9.04% [−47.17, 56.61] | +25.11% [12.17, 39.55] |
| 1041B, whole proof and targeted retry | 4 | −10.21% | −10.15% [−12.64, −7.59] | +22.21% [17.04, 27.61] |

Instruction intervals in these five rows are within 0.02 percentage
points of the displayed estimates. Binary layout and workload uncertainty
extend beyond those intervals.

In [the surviving implementation](../../src/check/environment/kernel/dag.rs),
one worker owns immutable nodes, argument spans and completed judgments
for the proof. A known type from a trusted template cannot certify the
original occurrence. A failed speculative comparison can retry its one
equation before replaying the proof. Several mechanisms changed together.
Use the aggregate gain to justify pursuing the architecture. To value
retry alone, hold the graph fixed and count fallback CPU, including the
part of the declaration already checked.

On 1041B, L2 fills fell 28.50% [27.22%, 29.76%] and branch misses fell
17.88% [17.66%, 18.10%]. Host-wide DRAM traffic changed by +11.42%
[−2.99%, +27.96%]. CPU time per counted instruction barely moved in the
point estimate. Reduced work explains most of the observed CPU saving.
The counters cannot establish a private memory-bandwidth saving.

### 2. Find the consumer that will ask again

* **Cache the right fact.** On 148C (`ddd83b1`) the checked parent
  can cover a private argument's type. CPU fell 1.26% [0.62%, 1.89%].
  Bypassing the evaluation memo as well (185B) increased peak RSS 11.46%
  [5.91%, 17.29%] and the [field cancellation proof](PERFORMANCE-MEMO.md#does-a-single-use-in-the-source-mean-a-single-evaluation)
  more than doubled in time. One incoming syntax edge can be evaluated
  under many substitutions. Count syntax uses, evaluations, distinct
  values and completed judgments separately.
* **Measure the saved work.** A [domain cache](PERFORMANCE-MEMO.md#which-application-results-survive-long-enough-to-reuse)
  reported 77.2% hits where it had rows. Many calls had no eligible row.
  In 472B the suite saved about 0.003% of instructions and paid 6.80%
  [5.95%, 7.65%] more L2 fills. A [binding experiment](PERFORMANCE-MEMO.md#where-does-a-skipped-graph-insertion-move-the-work)
  avoided 7.36 million insertions and induced 986,467 extra full probes.
  Count gross savings, the extra requests that follow and their cost.
* **Preserve exact evidence.** Storing one confirmed equality in a spare
  word (171C, `97ba25c`) reduced instructions 0.22% with CPU −1.12%
  [−2.32%, +0.09%]. A common peer cannot prove another pair. Check
  collisions and prior negative witnesses even on an apparently pure
  storage change.
* **Give failures a cost.** The [paired stack experiment](PERFORMANCE-MEMO.md#which-parts-of-a-proof-can-stay-unevaluated)
  visited 12.65 million applications on failed paths and 1.08 million on
  successful ones. A high count of successes can coexist with expensive
  rollback. Measure failed work before widening a fast path.

### 3. Separate the size of a row from what survives

Changing [the comparison order](PERFORMANCE-APPLICATIONS.md#how-can-a-cheaper-proof-make-later-proofs-cost-more)
reduced a synthetic seed from 4,097 to 3,782 steps. It missed the 4,096-step
retention threshold. Each subsequent proof cost 3,086 steps instead of
1,023. Another seed fell from 2,117 to 1,988 steps while later work rose
from 89 to 1,043. Replaying the original admission decision isolated each
mechanism in the [controlled examples](evidence/retention-decisions.csv).
These experiments do not establish which mechanism affected a real GRH
proof. Record the first diverging admission and replay *that decision*
before attributing a change to cache size.

Compact interning hints (`b3713d4`, 123B) lowered managed peaks on 53
exports with no increases. Whole-suite peak RSS changed −5.31%
[−10.79%, +0.51%]. Trimming unused snapshot tables (339B, `b6c61cc`)
and packing reduction state into value rows (339C against B and 367B,
`2753175`) simplified storage. Across the eight layout pairs the CPU
change was −0.61% [−1.24%, +0.03%]. The 16 GiB packing assumption does
not carry to the 96 GiB GRH build. A [different compact key](PERFORMANCE-MEMO.md#which-part-of-an-inference-key-needs-storage)
lost 4.07% [1.25%, 6.98%] wall in 405B. The same images without PMU
in 416B gave −1.53% [−7.67%, +5.02%]. Host load also changed. The
reversal alone cannot identify counter overhead.

The graph's high RSS is visible at the process level. In all eight 1041
runs the peak contained Mathlib and Euler. Sampled process high-water
marks changed by +1.55 ± 0.32 GiB for Mathlib, +1.48 ± 0.11 for CSLib
and +0.57 ± 0.34 for Euler. They fell by 0.23 ± 0.11 for Init and
0.18 ± 0.17 for Std. Median aggregate RSS grew 23.94% [19.19%, 28.88%].
Changing overlap could reduce the peak but could leave this footprint
in each process. Separate live rows, slack, growth overlap and retained
graphs before selecting a representation.

### 4. Release useful work early enough

The [prefix trial](PERFORMANCE-TIMELINE.md#does-starting-the-first-proof-team-earlier-keep-workers-busy)
paused the reader to check an early batch. In 109B instructions grew 1.01%
and peak RSS 5.04% [1.50%, 8.71%]. Feeding short inputs into a byte-limited
queue (171B) increased CPU 1.33% [0.37%, 2.29%]. Starting Std in an idle
lane (370B) increased CPU 1.28% [0.78%, 1.79%]. These last two tests
kept the executable fixed. Earlier work can delay the reader that
releases Mathlib. Track the gap between teams and the last finish as
well as the first idle interval.

[Placement by namespace](PERFORMANCE-SHARING.md#when-do-related-declarations-belong-on-one-worker)
shows why the scheduler and graph must be measured together. Unconditional
placement (493B) and the capacity gate (504B, `9b74a74`) both saved
5.90% of Init plus Std instructions. Without the gate, Mathlib added
14.73 ± 0.02 billion instructions and Euler added 13.12 ± 0.01 billion.
Suite CPU rose 1.78% [0.60%, 2.96%]. With the gate CPU fell 1.45%
[0.94%, 1.95%] and wall fell 2.13% [1.28%, 2.97%]. Other host work
also fell in all four gated pairs. Verify the [actual policy chosen](../../src/check/environment/kernel/retention.rs)
when changing the CPU count. The retention estimate depends on the
number of workers and the remaining budget.

### 5. Change the cost of an operation without changing its meaning

The stack interval (`b931311`, 120B) cut instructions 0.63% and CPU
0.31% [0.05%, 0.58%]. Small universe scopes (`163f9d0`, 212C) cut
instructions 0.40%. Reusing the first head classification (`ff19e6a`,
212D against C) cut another 1.35%. The individual wall intervals crossed
zero. Keep these as reductions in work. Count only the incremental change
when comparing a combined build to its immediate parent.

Compact constant metadata (`cd9aecb`, 561B) cut CPU 2.37% [1.94%, 2.80%].
It replaced a slot and temporary 152-byte view with one 64-byte row.
Its instruction and rate contributions both helped. Prefetch
in 384B reduced L2 fills 1.53% [0.43%, 2.61%] while increasing instructions
0.41%. The [application batches](../../src/decode) in 835B (`324331b`)
reduced instructions 0.61% with CPU −0.48% [−1.31%, +0.36%]. Vector
punctuation scanning (128B) added 0.19% instructions. For a SIMD proposal,
measure the fraction of input in contiguous eligible runs and the scalar
work left for validation and storage.

Synthetic dependent-tree PGO (`1260201`, 455B) added 0.15% instructions
but reduced L2 fills 4.79% [2.94%, 6.61%] and branch misses 1.57%
[1.28%, 1.87%]. Raw CPU was −0.88% [−2.73%, +1.00%]. Keep the
[host-load model](PERFORMANCE-MEMO.md#does-training-on-larger-proofs-transfer-to-a-fresh-check)
as a sensitivity check. Competing CPU time is calculated over the same
interval as wall time. Subtracting it partly reconstructs checker service
by definition. It cannot independently establish a speedup.

### 6. Count newly checkable proofs and regressions

The rigid-head shortcut `05b7a34` preceded this window. During the window
we [reverted it](PERFORMANCE-APPLICATIONS.md#can-we-compare-a-type-before-reducing-it)
in `472c618`. It saved 0.37% Intel instructions, yet on Zen 3 the compact
short GRH proof took 71.87% longer [61.57%, 82.83%]. The readable version
changed +1.05% [−0.10%, +2.22%] in the same two reversed pairs. Full GRH
had one pass per build and no interval. Keep both short forms as sentinels.
[Those Windows measurements](evidence/rigid-zen.csv) compare earlier builds.
They provide no confirmation for the latest Intel graph.

Avoiding futile searches for literal products (`124ada5`, 117B) turned
[two Alpoge declines into acceptances](evidence/open-products-alpoge.csv)
and reduced Arena peak RSS 3.88% [1.39%, 6.31%]. Arena wall was +2.04%
[−2.43%, +6.71%] across six pairs. Record this as a coverage and memory
gain. Never compare the time to decline a partial proof with the time
to check it completely. The let-fold guard in `20e327b` is a regression
test and has no attributable speedup.

## What to change about the search

**Use one small test for a mechanism and one different workload for its
failure mode.** Of 1,534 usable small case comparisons, 1,464 were on
Init or Std. In 43 full comparisons the same images had earlier,
order-matched checks on both. For those small checks sum elapsed time,
CPU and events and use the larger process peak. Comparing the signs of
arithmetic mean differences gave 22 disagreements on wall, 19 on peak,
12 on CPU, 11 on L2 fills and five on instructions. Using paired log
ratios changes wall and peak to 23 and 21. This sensitivity matters near
zero. The 43 include one repeated binary pair and are selected survivors.
Do not extrapolate their hit rate to the discarded candidates.

**Test how far a result travels.** In the 57 full comparisons with counters
and different images, use each subset's change in instructions to predict
the change on *all other exports*. Compute each change from arm means.
This removes the subset from the outcome being predicted. The same runs
still share a scheduler, so this is a retrospective check on workload mix.

| Subset | Median share of control instructions | Median absolute error on the rest | Opposite direction |
| --- | ---: | ---: | ---: |
| Init + Std | 5.56% | 0.089 percentage points | 6 / 57 |
| Std | 3.55% | 0.072 percentage points | 7 / 57 |
| CSLib | 16.76% | 0.038 percentage points | 6 / 57 |
| Mathlib | 49.83% | 0.075 percentage points | 7 / 57 |
| Mathlib + CSLib + Euler | 77.92% | 0.147 percentage points | 11 / 57 |

CSLib makes a useful early challenge. In 493B it added 0.78 ± 0.01 billion
instructions while Std saved 3.39 billion. Combining the two would hide
the reversal. Keep the results separate. Also keep a targeted test for
outliers. On 928B Con Leche alone added 134.50 ± 0.01 billion instructions,
almost as much as Mathlib's 143.59 billion. Neither input size nor a low
median prediction error protects against every regression.

### Can one proof reverse the conclusion?

**Yes, in 7 of 57 comparisons.** Five instruction savings became increases
when one export was omitted. Two increases became savings. Con Leche could
reverse five results, including one where Mathlib, CSLib, Euler and Std
all favored the change. Choosing tests by size alone missed this risk.

| Change | All 278 | One export | Other 277 |
| --- | ---: | ---: | ---: |
| Contiguous arguments, 752B | +5.06 ± 0.02 | Con Leche +7.147 ± 0.004 | −2.09 ± 0.02 |
| Bypass evaluation on typed bindings, 196C | −0.72 ± 0.02 | Con Leche −0.891 ± 0.002 | +0.17 ± 0.02 |
| Conditional placement, 504B | −15.39 ± 0.01 | Cedar −6.371 ± 0.002 | −9.02 ± 0.01 |
| Whole-proof graph, 1041B | −142.93 ± 0.01 | Mathlib −68.490 ± 0.007 | −74.44 ± 0.01 |

Changes are billions of user instructions, candidate minus control, with
nominal paired 95% intervals. For each comparison sum the changes inside
each block, then recompute after omitting each export in turn. Count
strict sign reversals of the mean. The [results](evidence/retrospective-influence.csv)
include the largest absolute contribution and every reversal. There were
16 reversals because several exports could independently change the same
conclusion. These are overlapping views of existing runs. The intervals
describe repeat variation and omit the effect of searching across proofs.

Keep every proof in the timed result. Use a reversal to pick the next
trace. For 752B, start with Con Leche and a proof that saved work. For
1041B, even the largest contributor left a substantial saving elsewhere.
Use the same check on CPU service before explaining a wall-time change.

### How should we run the next comparison?

**Fix trial order before adding repetitions.** The short four-build script
used `ABDC / CDAB` in 124 reports. B always followed A. All 372 candidate
comparisons in these reports had a later average position than A. Mirror
the whole block as `ABDC / CDBA` and rotate the next block pair, as the
[suite runner](arena.py) already does. Report older screens as discovery.
For a new trial, predeclare the useful effect, number of confirmation
blocks and memory constraint. Preserve failures and run order. Do not
stop when an interval happens to clear zero.

**Protect the final comparison from selection.** The graph's cumulative
wall change was −6.91% [−26.64%, +18.14%] after two pairs, −7.98%
[−14.06%, −1.47%] after three and −5.37% [−14.04%, +4.18%] after four.
All four count. The last pair saw 52 versus 145 CPU-s of other work.
The nominal intervals cover repeat variation for the tested images.
They omit multiple testing, build-to-build variation and workload choice.
For example, the measured metadata image used 1,414.051 G instructions,
while a cleaned-up image used 1,408.782 G on one subsequent check.
Confirm the exact image after cleanup and training. Do not add speedups
from different controls.

**Pay for information that changes a decision.** These stored experiments
occupied about 14.47 hours of completed full checks and 9.99 hours of
short checks, excluding builds and profiling. The median full wall
interval spanned 11.57 percentage points versus 2.43 for CPU and 0.0016
for instructions. The small tests spanned 20.34, 6.64 and 0.0086 points
respectively. A narrow instruction interval is useful for debugging.
For an unresolved wall result, test the strongest rival explanation or
confirm a meaningful batch. Repeating every marginal change is costly.
Of 156 commits in the window, 111 touched the root README. Keep Windows
tracking in background batches and reserve foreground work for the checker.

### Was the gain large enough?

**Of the 56 elapsed comparisons whose intervals crossed zero, 50 still
fell short of closing a quarter of the gap to a minute.** A noisy estimate
can settle a design decision. The converse matters too. The only clear
elapsed win, conditional placement (504B), saved 2.68 ± 1.05 s but fell
3.91 ± 1.22 s short of closing even a tenth of its baseline gap.

I tested two scales on [all 60 comparisons](evidence/retrospective-runs.csv).
These are retrospective examples. Choose the required fraction for a new
project from its cost and the work it can reach before seeing results.

| Required share of each baseline's gap | Cleared | Uncertain | Fell short | Fell short after adjustment |
| --- | ---: | ---: | ---: | ---: |
| Elapsed, 10% | 0 | 26 | 34 | 1 |
| Elapsed, 25% | 0 | 6 | 54 | 7 |
| CPU service floor, 10% | 1 | 6 | 53 | 13 |
| CPU service floor, 25% | 0 | 3 | 57 | 41 |

In each block use elapsed time or checker CPU seconds divided by eight.
For baseline A, candidate B and fraction f, the margin in seconds is
`(1 − f) × A + f × 60 − B`. Estimate the mean and 95% Student interval
across blocks. A positive margin beats the requirement. Computing it per
pair preserves the shared baseline in the saving and the required gain.
The first three columns use nominal intervals. The final column widens
them using Bonferroni across all 240 comparisons in this table. No change
cleared its requirement after that adjustment. The trials share controls
and were selected during development. These counts describe this search.

Only the whole-proof graph (1041B) cleared the 10% service requirement
on its own, by **49.19 ± 21.86 CPU-s**. At 25% the service margin was
**−7.87 ± 22.21 CPU-s**. Among the 52 comparisons with at least four
pairs, it was the only one whose nominal intervals still allowed a
quarter of the gap on both measures. It also raised peak memory. That
combination justifies a new evaluator experiment with a memory control.
It gives no reason to switch defaults yet.

For the later one-way sharing change (1181B), the [four fresh pairs](evidence/value-graph-trials.csv)
showed a useful 12.12 ± 8.19 CPU-s saving. Its elapsed margin for a
quarter of the gap was **−7.77 ± 4.17 s**. Keep the simple change and
move the main search to eliminating whole traversals. Avoid spending
more full runs on small variants solely to resolve their elapsed sign.

### How much depends on choosing the best result after the search?

The nominal intervals answer a question about one specified comparison.
Reporting the winner of 60 experiments changes the question. As a
sensitivity check, widen the intervals to cover the whole set **within
each metric** using Bonferroni. For each row of the [effects table](evidence/retrospective-effects.csv)
take the mean and standard error of the paired log ratios from the
[runs](evidence/retrospective-runs.csv). Use the Student quantile at
`1 − 0.05/(2m)` with `n − 1` degrees of freedom, then transform both
limits back to percentages. With four blocks and 60 comparisons the
multiplier rises from 3.182 to 13.745.

| Lower / higher with intervals excluding zero | One comparison | Across the search |
| --- | ---: | ---: |
| Wall time, 60 comparisons | 1 / 3 | 0 / 0 |
| CPU time, 60 | 7 / 6 | 1 / 0 |
| Peak RSS, 60 | 1 / 6 | 0 / 1 |
| Instructions, 59 | 36 / 21 | 35 / 19 |

Compact constant metadata (561B) still saved CPU [0.49%, 4.22%].
The graph's peak RSS increase (1041B) still ranged from 1.39% to
47.31%. Conditional placement (504B) remained the strongest elapsed
candidate but its range widened to −5.72% through +1.60%. This
conservative check allows shared controls. It cannot repair adaptive
selection during development, changes in load or poor coverage of the
paired Student model. Keep promising designs. Freeze one integrated
candidate, comparator, endpoint and repeat count for a new confirmation
before advertising the best elapsed result.

### Would the first two Arena pairs have led to the same decision?

**Often the elapsed estimate reversed even on the same workload.** A
disagreement between a small test and Arena can come from the workload,
from timing variation or from both. To separate them, hold the inputs,
images and policy in each arm fixed. Predict the remaining pairs from the
first two. Keep only comparisons with both orders equally represented
in **each** part. This leaves 50 comparisons from 41 groups, 49 with
hardware events. The later pairs are a replication, with their own noise.

| Metric | Direction reversed | Median absolute difference | 90th percentile |
| --- | ---: | ---: | ---: |
| Wall time | 29 / 50 | 2.31 pp | 6.50 pp |
| CPU time | 12 / 50 | 0.42 pp | 1.43 pp |
| Instructions | 2 / 49 | 0.00026 pp | 0.00103 pp |
| L2 fills | 3 / 49 | 0.42 pp | 0.93 pp |
| Peak RSS | 23 / 50 | 2.37 pp | 4.16 pp |

Use the [order column](evidence/retrospective-effects.csv) to split the
[paired runs](evidence/retrospective-runs.csv) after block two. This
excludes eight two-pair comparisons and two with an unbalanced split.
Compute the geometric mean of candidate/control within each part. Report
absolute differences in percentage points (pp), using nearest rank for
the 90th percentile. Dropping any one group leaves the wall reversal
fraction between 56% and 61%. These describe the saved comparisons.
They are neither confidence limits nor a minimum effect for a new build.

* **Why wait?** In six cases the first two pairs gave a nominal 95%
  elapsed interval entirely on one side of zero. Five subsequent point
  estimates flipped. For example, prefetch (384B) went from +6.94%
  to −0.60%. All eight early CPU intervals excluding zero kept their
  direction, including the graph (1041B, −10.49% then −9.81%). Selecting
  on a narrow early interval rewards two unusually similar observations.
* **What moved?** Compare the two parts' mean paired differences in
  seconds. In 27 of the 29 wall reversals the change in time outside the
  CPU floor exceeded the change in CPU time divided by eight in absolute
  value. Check runnable threads, other work and the last join before
  changing the algorithm to explain a wall reversal.
* **When does the workload matter?** Both instruction reversals changed
  scheduling on the same image. In the 39 comparisons with earlier
  matching small tests, the first Arena pairs and the later pairs agreed
  on the direction of instructions in all 39. Init plus Std disagreed
  with the later pairs in five. Workload selection deserves scrutiny
  even where repeat noise is small.

**Keep the noise visible.** On 928B, one candidate ran for 187 seconds
and the other for 319. They used 1,082 and 1,084 CPU-s. Other work rose
from 347 to 1,407 CPU-s. The graph also added 26.68% instructions against
its control. Both a real regression and a large wall disturbance were
present. A reversal under different host load calls for a same-image
control with identical arguments and scheduling. The two same-image
scheduling comparisons in this review changed policy, so neither gives
an estimate of that null distribution.

### Would it have been better to predict no gain?

**For elapsed time, yes.** First I compared each arm
with itself across the same split. Elapsed moved by at least 3% in
25 of 90 sequences, CPU in two and instructions in none of the 88
with counters. Median absolute changes were 1.73% elapsed, 0.45% CPU
and 0.00025% instructions. These are absolute percentage changes in
geometric means, later versus early. Count identical sequences once.
Some share individual observations. The other arm still ran between
measurements, so this describes drift during testing. It cannot replace
an independently randomized comparison of a binary against itself.

Then I used each early percentage change as a
forecast of the later pairs on the same binaries. I scored both that
forecast and a prediction of zero change by absolute error. Predicting
a 4% gain when the repeat slows by 1% misses by five percentage points.
The zero forecast misses by one.

| First two pairs → later pairs | Same direction | Closer than zero | Median error (pp) | Excess error over zero (pp, 95% CI) |
| --- | ---: | ---: | ---: | ---: |
| Elapsed → elapsed | 21/50 | 16/50 | 2.31 | +0.94 ± 0.78 |
| CPU → elapsed | 26/50 | 24/50 | 1.56 | +0.07 ± 0.38 |
| CPU → CPU | 38/50 | 27/50 | 0.42 | −0.37 ± 0.55 |
| L2 fills → CPU | 37/49 | 20/49 | 0.82 | +0.64 ± 0.65 |
| Instructions → instructions | 47/49 | 47/49 | 0.00026 | −0.61 ± 0.56 |

Run `python3 -B scripts/bench/retrospective.py --repeatability`.
Counts and medians use individual comparisons. For the last column,
connect comparisons that share any measured run, including indirect
links. Average the paired error differences within each connected set,
then give each of the 38 sets equal weight (37 with counters). The
nominal Student intervals describe variation across those sets. They
cannot remove dependence on the same host, workload and search process.

**Change the decision after two pairs.** Use repeatable instruction
counts to verify that work disappeared. Use CPU, fills and the last
worker's timeline to choose which explanation to test. Carry zero
elapsed savings into the plan until a fresh comparison supports the
claim. This matters in both directions. An early slowdown can also
discard a promising design. Keep the first result visible alongside
the repeat so that a reversal is easy to spot.

**A fresh test.** Passing arguments directly between compiled reductions
(1567) saved 3.49% [1.58%, 5.36%] in the first AB and BA pairs. I kept
the same optimized binaries and reversed the order. The BA and AB repeat
gave +0.55% [−7.97%, +9.86%]. Both rounds saved 0.174% of instructions
to three decimal places. Across four pairs, elapsed changed by −1.49%
[−5.24%, +2.41%] and CPU by −0.26% [−0.99%, +0.48%]. This small
instruction saving survived a repeat. I would need a larger reduction
in the cost of checking the whole application to justify the extra path.
Run `python3 -B scripts/bench/retrospective.py --find arena 1567B`
to see both estimates separately.

### Did an earlier start make the last result available sooner?

Publishing immutable prefixes in four groups (1569) advanced Mathlib's
first dispatch by **39.85 ± 23.52 s**. The last group started **22.45
± 33.67 s later** by point estimate. In the two [fresh Arena pairs](evidence/replication-arena.csv)
the checker added 26.85 ± 0.05 billion instructions. Elapsed changed by
+3.24 ± 43.37 s. The small sample leaves both a gain and a loss plausible.

The [timeline of a separate run](evidence/replication-waves.csv) shows
what the first dispatch missed. Mathlib's four teams started at 7.72,
22.16, 41.69 and 71.44 s. The last team used 174.53 CPU-s. Even granting
it all eight logical CPUs and doubling its speed puts its finish at
**82.34 s** if those starts stay fixed. Pooling the work at the first
release would give 26.95 s. Test how soon the reader can finish the
last block while the earlier workers run. Giving those workers more
CPU can delay the very input they need next.

All 12 checks used native O3, synthetic PGO and fat LTO, with the same
three foreground and five background slots. Each checked 278 exports
and returned 162 acceptances and 116 rejections. The CSV estimates
launches from transitions from two to ten Mathlib threads, using the
midpoint of each sampling bracket. The separate trace uses scheduler
events. For the trace calculation see
[Proofiler’s release groups](https://github.com/SaveTheRbtz/kefir-proofiler/tree/c7b77302b0d1a11e7e332eb4332463cddc4632e8#could-faster-workers-meet-a-deadline).

### Which early signals deserve a closer look?

**Disagreement between CPU time and L2 fills is a reason to investigate.**
In the [49 comparisons with counters](evidence/retrospective-signals.csv)
from the balanced split above, use the **direction of the early CPU
change** to predict each later change. Count both increases and decreases.

| First two Arena pairs | Later CPU agreed | Later elapsed agreed | CPU agreed on smaller effects | CPU agreed on larger effects |
| --- | ---: | ---: | ---: | ---: |
| CPU and L2 fills moved together | 28/30 | 18/30 | 10/11 | 18/19 |
| CPU and L2 fills moved apart | 10/19 | 8/19 | 7/13 | 3/6 |

The changes that agreed tended to be bigger. The median absolute early
CPU change was 1.21% versus 0.49%. Split at the overall median (about
0.61%, included in the larger half) to check this explanation. The pattern
remains in both halves. Removing one of the 40 experiment groups at a
time puts CPU agreement at 92.9–96.6% versus 47.1–58.8%. These are
sensitivity ranges on selected experiments. We chose the signals after
examining the data. They cannot identify a cache bottleneck or predict
the odds that a new optimization will succeed.

**Reuse and retention deserve a different next test.** Together they
accounted for nine of the eleven CPU reversals. When CPU and fills
disagreed, just one of their eight early CPU directions repeated.
For the other decisions, nine of eleven repeated. Inspect the first
different admission, eviction or retry on a large proof. A smaller
directory can leave more live data for the next job. Conversely, the
[reverse binding edge](#when-would-counting-instructions-have-picked-the-wrong-change)
increased fills in the first two pairs and still saved CPU in both
halves. A veto on increased fills would have lost that improvement.
Even among the 30 agreements, twelve later elapsed changes went the
other way. Confirm wall time independently.

### Which comparisons deserved more time?

The 398 distinct full checks occupied **14 h 28 min**. I replayed a
decision I can make while a build runs. Given roughly two hours of
repeat time, which candidates should go first?

Start with the [balanced split](#would-the-first-two-arena-pairs-have-led-to-the-same-decision).
Use only groups where **every** comparison has counters and both orders
in each half. Exclude the five groups sharing runs with another group.
That leaves 33 groups and 40 comparisons. Their first two blocks used
318 minutes. The remaining blocks used 323 minutes. These are sums of
[recorded durations](evidence/retrospective-runs.csv), excluding builds,
queueing and profiling.

I would have picked the 12 groups where at least one candidate reduced
both CPU and L2 fills in the first two blocks. A simpler ranking did
better in this replay. Each row selects **one candidate per group**,
then takes the best 12 groups by the same criterion. Charge the whole
repeat block, including controls and siblings. Score only the candidate
selected before looking at those repeats.

| Rank by largest early reduction in | Repeat minutes | Later CPU lower | Later CPU and wall lower | Last column after dropping any one group |
| --- | ---: | ---: | ---: | ---: |
| Wall time | 124 | 7/12 | 5/12 | 4–5 |
| CPU time | 119 | 9/12 | 6/12 | 6–7 |
| Instructions | 115 | 9/12 | 7/12 | 6–7 |
| L2 fills | 115 | 11/12 | 9/12 | 8–9 |
| Smaller of CPU and L2 reductions | 119 | 11/12 | 6/12 | 5–6 |

Use the change in geometric means, in percent, within each part. For
the joint rule minimize the larger of the two signed changes. Rerank
after each omission. The counts use point estimates and the ranges
show sensitivity to one group. We chose the rankings and queue length
after seeing the data. They give no prospective success probability.

**A queue needs exceptions.** Holding onto complete graphs (113B)
initially raised CPU by 0.13% while fills fell 5.97%. Later CPU and
wall estimates both fell. Even 269B, which raised both early counters,
later showed lower CPU and elapsed time. Across all four pairs its
[CPU change](evidence/retrospective-effects.csv) was −0.21%
[−1.30%, +0.88%]. An early veto would hide the reversal. A late
point estimate alone would overstate the gain.

For the next batch, record the order suggested by elapsed time, CPU
and L2 fills before spending repeat time. Include a case outside the
shortlist where the mechanism predicts a different outcome. Compare
the forecasts after the same repeat budget. Keep a separate decision
for correctness, memory and whether the work can close the gap.

### Which measurements can we reuse?

**Reuse an instruction count to check a prediction about work.** Keep
the live control for speed, traffic and memory. The first six [later
experiments](evidence/retrospective-replay.csv) used the same optimized
control as [1181B](evidence/value-graph-trials.csv). That gave us a
chance to test the distinction.

For each experiment, pretend we saw only its first candidate run. Divide
its measurement by the geometric mean of the four saved 1181B runs.
Then compare that forecast with the **separate second pair**. Each
entry is the absolute difference between the two percentage changes.
These are six observed errors, too few to set a general tolerance.

| Metric | Median error (percentage points) | Largest error |
| --- | ---: | ---: |
| Instructions | 0.00025 | 0.00071 |
| L2 fills | 0.25 | 0.80 |
| CPU time | 1.01 | 1.32 |
| Wall time | 1.04 | 6.30 |
| Peak RSS | 0.38 | 2.48 |

In 1210 the old control suggested CPU time rose 0.02%. The live first
pair gave −1.02%, the second −1.08%. Requiring both CPU time and fills
to drop against the saved build would have screened out the only one
of the six with lower CPU **and** elapsed time in the second pair.

All six ran AB then BA. A had already run before the first B. Counts
from this replay cannot tell us how starting with B affects the
measurement. Check the control hash, corpus, jobs, worker policy, CPU
set, resource profile, allocator, verdicts and event coverage. For a
scheduling change even a single executable can do different work.

**A new test exceeded the previous maximum error.** Before the next
two pairs I predicted that the instruction forecast would be within
0.001 percentage points. In group 1345 it predicted −0.80977% and
the second pair gave −0.81092%. The error of 0.00115 points missed
the prediction. The magnitude still identified a small change in work
early. CPU time was much harder to predict, with an error of 1.49
points on a change of −0.08% in that second pair.
Use a fresh pair when counts vary or when comparing a different host.

## Did the new layout help?

**Yes for CPU service and memory. Wall time remains unresolved.** The
first follow-up, 1065B (`2f9699f`), finished after the review window.
It uses the slot after a newly created parent for its first binding.
Checking both fields on a hit preserves identity. There is no directory
entry for that edge. The control is the 1041B image measured again.
The experiment was already running at the cutoff. It is separate from
the 60 comparisons and was not a prospective test of this strategy.

| Four pairs | Wall | CPU | Instructions | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| [Init + Std](evidence/value-bindings-small.csv) | −8.0% [−12.7, −3.1] | −6.7% [−8.9, −4.5] | −1.56% | −4.4% [−9.0, +0.4] |
| [All 278](evidence/value-bindings-arena.csv) | −3.1% [−7.0, +1.0] | −4.4% [−5.8, −3.0] | −1.42% | −5.6% [−9.3, −1.7] |

Both instruction intervals are within 0.01 percentage points of the entries.
Across Arena the new build averaged **109.43 ± 8.34 s**. It still needs to
save **262.41 ± 34.67 CPU-s** even at full occupancy. [Mathlib's estimated
earliest finish](evidence/retrospective-graph.csv) was **78.46 ± 4.23 s**
at the measured dispatch and service cost. Its sampled high-water mark
fell 0.36 ± 0.24 GiB, Euler's fell 0.23 ± 0.18 GiB and CSLib's fell
0.28 ± 0.11 GiB. The two processes at the suite peak stayed the same.

Two separate [Proofiler recordings](README.md#proof-timelines) help target
the next design. These are single observations without repeat intervals.
Weight each thread's sampled leaf functions by its running time. Worker
samples with a graph frame accounted for about 603 and 569 CPU-s in
1041B and 1065B. Of that, `push` accounted for 50 and 31, and `eval_new`
for 208 in each. Attribution can move with inlining. Even erasing the
entire latter estimate in isolation would leave a gap. Aim to eliminate
the need for callers to construct, type and compare intermediate values.

In the 1065B trace, of 73.2 CPU-s of observed runnable shortfall, 37.6
preceded the first proof team and 19.6 occurred between the first two
waves. Only 5.8 fell in the long wave containing Mathlib. Recovering the
first two gaps could supply at most 7.1 seconds of eight-way capacity
at fixed service. It may also move the release of the largest proof.
Trace both effects before spending time on queue internals.

## First decisions using the new strategy

I ran [three mirrored pilot comparisons](evidence/retrospective-followup.csv)
after the cutoff. The pilots use native O2 without PGO or LTO, two blocks
each. The Std builds use incremental compilation. Each comparison uses
its own control with the adjacent binding layout. These are discovery
results. They do not enter the 60 full comparisons.

| Change | Proof | Instructions, % [95% CI] | CPU, % [95% CI] |
| --- | --- | ---: | ---: |
| Compile a plan for literal function types, 1088 | CSLib | −0.94 [−0.95, −0.93] | +0.87 [−0.52, +2.27] |
| Check an early range during decode, 1095 | CSLib | +0.83 [+0.82, +0.83] | −1.68 [−10.41, +7.90] |
| Reuse coverage of original scopes, 1106 | CSLib | −5.59 [−5.60, −5.58] | −3.32 [−4.98, −1.63] |
| Fuse construction and checking at entry, 1107 | Std | +0.70 [+0.69, +0.72] | +0.32 [+0.16, +0.47] |
| Extend fusion to binder bodies, 1108 | Std | +5.85 [+5.82, +5.87] | +4.97 [−42.92, +93.05] |
| Also bypass private lookups, 1109 | Std | +6.26 [+6.25, +6.27] | +5.69 [−47.76, +113.82] |

Scope reuse earns the first optimized comparison. Its CSLib wall interval
still allows −6.8% to +19.4%. The three fusion attempts added instructions
on Std. Verify that the ordinary constructor and the new traversal do not
both visit the same children before extending the design. Early checking
could improve the final join even when it adds work. Decide it from a
timeline showing the release of Mathlib and the actual finish.

## Did the first prediction hold?

**Yes for work and CPU time.** The scope pilot forecast a 5.59%
instruction reduction on CSLib from carrying universe scope evidence.
With the optimized graph, [four new full pairs](evidence/value-scope-arena.csv)
at `e1680b1` against `2f9699f` saved 5.284% [5.282%, 5.286%] there
and 4.744% [4.743%, 4.745%] across Arena. The coordinator verifies the set
of parameters for each original root. The graph still checks
visibility, safety, arity and the order of actual universe arguments.
Tests include a discarded ill-scoped operand and a restored graph where
swapping two parameters would give the wrong theorem.

Arena CPU time fell **30.65 ± 14.77 s**. The paired elapsed difference
combines −4.38 ± 0.01 s from instructions, +0.55 ± 1.86 s from their
service cost and −0.08 ± 5.19 s outside the CPU floor. At **102.49 ±
3.56 s** wall time, the [updated budget](PERFORMANCE-TARGET.md) requires
another **226.56 ± 9.07 CPU-s** of savings even at full occupancy.

One separate recording of this build assigned 552 of 711 sampled CPU-s
to worker stacks involving the graph, with 199 attributed to `eval_new`
including inlined operations. The first two gaps before Mathlib's team
used 62.53 of the 85.67 CPU-s of runnable shortfall. During Mathlib's
worker phase, the four physical cores together spent 2.94 core-seconds
with neither sibling checking. These gaps alone cannot cover the service
deficit. Test earlier availability of work and elimination of repeated
graph construction separately.

### What else did the new strategy catch?

The [19 comparisons from 1120 through 1143](evidence/retrospective-followup.csv)
use a common control (1118), native incremental O2 and two mirrored blocks
per comparison. All 19 instruction intervals fall within 0.03 percentage
points of the reported estimates. CPU time was much noisier. These
prototypes remain experiments.

* **Demand.** Three ways to compare dependent domains before constructing
  them (1120–22) added 1.96%, 3.02% and 3.77% instructions on Std.
  Deferring all eligible template arguments (1133) added 7.64%.
  Restricting it to private uses (1135) added 2.96%. The selective
  version (1134) delayed only arguments without a cheap neutral form.
  It saved 0.88% instructions on Std and 0.24% on CSLib. Neither CPU
  interval excluded zero.
* **Startup.** Keeping parameter set labels (1123) and decoding short
  constants in one pass (1124) saved 0.18% and 0.25% instructions on
  CSLib. Neither resolved the effect on CPU time. Check the change in
  dispatch before crediting a startup saving.
* **Memory traffic.** Staging argument lookups (1126–28) added 0.83%
  to 6.09% instructions. Grouped AVX2 and SSE2 index probes (1129–31)
  added 0.57% to 0.86%. The last AVX2 variant cut L2 fills 7.33%
  [5.24%, 9.37%] with CPU time −0.30% [−13.06%, +14.34%]. Indexing
  operands directly in unused bits of the parent row (1137–39) saved
  0.54% to 1.37% instructions with no clear CPU improvement.

### Why did a compact key look more promising on Std?

For a fixed expression and universe instance the context table's address
is an odd multiple of the capture plus a constant, followed by XOR with
the instance salt. With a power-of-two table the slot therefore determines
the low capture bits. The prototype (1143) kept 26 bits for the source,
three remaining capture bits, 13 for the incremented instance modulo 2³²,
21 for the result and one format bit. A wide key kept every field in
two words. Both formats used the original capacity and replacement order.
The experiment kept the second word reserved to isolate the access cost.

[Two diagnostic runs](evidence/value-context-width.csv) showed why
hit rate alone gives the wrong impression. The small form covered
99.66% of hits and 97.73% of writes on Std, versus **84.46% of hits
and 59.90% of writes** on CSLib. The overflow columns use a hexadecimal
mask of fields exceeding the widths above, least significant bit first.
On CSLib, 98.57% of writes fit a *sum* of 63 bits if each field uses
its own bit length. That ignores the cost of describing those lengths.

On Std the compact access path cut L2 fills **6.07% [3.65%, 8.43%]**
and added **3.34% [3.33%, 3.35%]** instructions. CPU changed +3.17%
[−8.11%, +15.84%]. It matched the full representation on 2,044
differential tests and a 524,288-insertion reference test with growth,
collisions and wide keys. Before testing new widths, find a way to
remove the extra key construction on each hit.

### Did backend stalls get worse in the graph?

**Their share rose. The absolute change is unresolved.** Compare the
ordinary worker at `324331b` with the graph including the smaller binding
directory and scope reuse. Four mirrored blocks on Std used the
[two event groups](PERFORMANCE-STUDIES.md#would-a-faster-instruction-cache-fix-a-frontend-bottleneck)
with 100% event coverage. These [host-wide counts](evidence/value-graph-topdown.csv)
include competing work. The comparison covers the whole design change.

| Estimated pipeline slots | Ordinary (billions) | Graph (billions) | Paired change, 95% CI |
| --- | ---: | ---: | ---: |
| All | 152.48 | 125.74 | −17.5% [−25.3, −8.8] |
| Retiring | 47.63 | 38.18 | −19.7% [−29.8, −8.2] |
| Frontend bound | 47.56 | 35.02 | −26.3% [−32.6, −19.4] |
| Bad speculation | 24.53 | 20.57 | −16.1% [−22.1, −9.6] |
| Backend bound | 32.75 | 31.96 | −2.3% [−11.0, +7.1] |

The backend share rose by 3.94 percentage points [3.48, 4.40] while
the total shrank. Multiply each arm's fractions by that arm's average
slot count across its two groups before forming paired ratios. The
backend estimate is the residual after the other three categories.
Use the larger share to choose where to look next. To test a table's
effect, change its access pattern with the same keys, replacements and capacity.
Check CPU service and the number of fills as well as the new percentage.

## What happened when we tried the next designs?

These follow-ups tested three ways to reduce work and one way to
release work earlier. The [seven pilot groups for these designs](evidence/retrospective-followup.csv)
contain 22 candidate comparisons against control 1118, each with two
mirrored blocks. The groups include repeat appearances of a candidate.

| Question | Versions | What the pilots changed about the plan |
| --- | --- | --- |
| Can expressions share a result across different binder positions? | 1150–52, 1156 | Classifying shapes alone cost 1.44% [1.44%, 1.45%] more Std instructions. Even reusing matching shapes added work. Try sharing without a new index. |
| Can a template reuse an original? | 1153–55, 1170–72 | On a miss a second lookup saved 0.33% [0.32%, 0.35%] of Std instructions. Test reuse and hash placement separately. |
| Can a previous argument check cover this call? | 1160–61, 1164–66, 1171 | The variants changed captured environments, lookup keys and dependency masks. Even the largest Std instruction saving, 2.20% [2.20%, 2.21%], needs a deployment check. |
| Should the checker verify a value as soon as it creates it? | 1167–69 | All three variants increased Std instructions. Find out which values needed inspection. |
| Can the reader prepare applications? | 1162–63 | On Std, reading alone saved 0.09% [0.06%, 0.12%] of instructions. Preparing records added 0.41% [0.40%, 0.43%] versus the same control. Check whether the ordered consumer finishes earlier. |

### Why did checking an application while building it do more work?

I expected a single traversal to save a second walk. The existing checker
often stops at the root of that second walk. It first looks up the value
by structure, then checks whether the value has a verified type. The
fused checker had already checked arguments by the time it learned that
the result was known.

| One diagnostic run per input and design | Std | CSLib |
| --- | ---: | ---: |
| Short original applications that found a verified type, existing graph | 2,980,008 / 6,458,730 | 11,860,660 / 24,755,329 |
| Fused checks that found a verified type after checking operands | 1,122,013 / 3,117,703 | 5,362,460 / 13,099,107 |
| Graph steps, existing → fused (millions) | 442.36 → 452.31 | 2,205.99 → 2,248.14 |

The [counters](evidence/application-traversal.csv) include work in failed
declarations. The fused denominator counts only calls reaching the
structural lookup. The two designs change which calls reach that point.
These are counts of visits, with no timing estimate. Versions 1146–49
cover the existing path, outer applications, recursive fusion and a
variant that bypassed some private lookups. The number of declarations
that succeeded or fell back stayed the same on each input.

What if we look up the structure **first**? Three [Std experiments](evidence/retrospective-followup.csv)
(1167–69) checked applications eagerly after lookup. They added 0.15% to
0.33% instructions. Recursive eager checking added 3.95% CPU time
[3.43%, 4.48%] in two blocks. An unchecked value may never need a
derivation. Preserve that choice as well as the structural lookup.

### Which application rows were read again?

**Focus on applications built during substitution.** I marked each
new application at publication and followed it until its worker released
the graph. An application counts as uninspected if no later operation
read its node outside interning or accessed its type or reduction
metadata. It can still serve as an opaque ID in a comparison or as an
argument to another application.

| One check per export | Uninspected originals | Uninspected templates | Templates with no inspection or interning probe |
| --- | ---: | ---: | ---: |
| Std | 2.29% | 20.65% | 6.78% |
| CSLib | 2.54% | 24.76% | 13.26% |
| Mathlib | 2.84% | 25.91% | 15.11% |

The [counts by first construction](evidence/value-graph-reads.csv)
separate short original and template calls from all other constructors.
Divide each column by all new application rows of that origin. On
Mathlib, of 63,726,422 template rows, 16,508,869 went uninspected.
Of these, 6,879,132 were still probed while interning. Replacing
every such row with a distinct lazy closure could lose useful sharing.
Even all 16.51 million make up only 9.81% of the 168.35 million graph
rows created. The counts establish neither dead storage nor saved CPU.

The diagnostic kept a separate byte of flags per row. It distinguished
directory probes from node reads and metadata accesses. At disposal it
checked that all cached results had a recorded access. Work charges
matched the optimized control on each input. The bookkeeping vector
headers added 192 managed bytes at peak. The separate diagnostic
payload and scans exclude these runs from speed and memory comparisons.

### Did avoiding a value avoid the work?

**Checking applications directly increased total work on both proofs.**
When a caller needed only a typing judgment, we tried checking the
application without storing the result. The checker could also
check a private argument this way if an exact binding mask showed that
the remaining function type ignored that argument. Every original
operand still had to pass. Variant 1290 extended this to checked lambda
bodies. A missing mask or a dependent argument kept the ordinary path.

| One diagnostic check each | Applications checked directly | Source hits | Source misses | Evaluator steps, including failed attempts |
| --- | ---: | ---: | ---: | ---: |
| Std control | — | 37,039,014 | 18,705,968 | 439,597,695 |
| Std 1290 | 1,232,204 | 38,718,057 | 17,852,870 | 446,128,784 |
| CSLib control | — | 135,228,580 | 107,555,432 | 2,198,612,681 |
| CSLib 1290 | 4,303,428 | 140,828,844 | 104,402,302 | 2,221,261,267 |

Some ordinary lookups would have found an existing value. On CSLib
the source hit rate rose from 55.70%
to 57.43%. The checker made **2,447,134 additional requests**. It tried
the graph on the same 365,385 declarations and fell back one fewer time.
Extra fallbacks cannot explain the additional steps. The managed peak
fell 119.4 MiB on Std and rose 11.1 MiB on CSLib. Both diagnostic builds
matched the accounting and verdicts of their respective timed builds.

In [two mirrored native O2 blocks](evidence/retrospective-followup.csv)
per input, 1290 added **1.868% [1.852%, 1.883%]** instructions on Std
and **1.988% [1.987%, 1.988%]** on CSLib. On Std, even the new traversal
that still stored the application (1287) added 0.856% [0.834%, 0.878%].
Omitting that result (1288) added a further 0.263% [0.246%, 0.280%].
Extending omission to unused arguments (1289) recovered 0.127%
[0.115%, 0.139%] relative to 1288. The wall intervals for 1290 against
control spanned −34.83% to +74.85% and −20.68% to +25.17%. These are
discovery runs in groups `omit1287` and `omitbig1289`. Keep the current
checker. Test the next design against the number of complete requests
removed, including those that previously hit, before refining storage.

### What did the next implementation attempts teach us?

I tried 21 more [quick comparisons](evidence/retrospective-followup.csv)
in two mirrored blocks each. These use the incremental O2 build. Read
the intervals as repeat variation on these inputs. The hypotheses have
different failure modes.

* **Demand.** Delaying typed application operands in new, uninterned rows
  (1192) added 13.60% CPU time [10.15%, 17.16%] on Std. Restricting the
  delay to nonneutral applications (1193) still added 2.70% L2 fills
  [2.01%, 3.40%]. Delaying a whole nonneutral call (1209) saved 1.25%
  instructions [1.25%, 1.26%], with CPU unresolved. Skipping unused
  bindings (1190–91) and keeping arguments in a span (1205–06) saved
  at most 0.06% instructions on Std. Before allocating a suspension,
  test whether its consumer can keep using the original source range.
* **Reuse.** Remembering how to construct a template application (1195)
  saved 2.64% instructions [2.58%, 2.70%] on Std. On CSLib it added
  0.27% instructions [0.26%, 0.27%] and 2.41% CPU time [0.43%, 4.42%].
  Check the same mechanism on the second input before tuning admission.
* **Layout.** The five-byte index with a word-parallel lookup (1185)
  saved 8.36% L2 fills [0.58%, 15.53%] on Std at a cost of 7.81% more
  instructions [7.80%, 7.82%]. CPU changed +5.63% [−6.71%, +19.60%].
  The extra unpacking work is measurable. Lower traffic alone cannot
  justify it.

### What changed between the quick build and deployment?

One proposed shortcut (1160) remembered a successful application of a
closed function type to two through six arguments. It rechecked changed
operands and the later domains or result that could depend on them.
The quick build saved 2.11% instructions on Std and 1.35% on CSLib.
Before attributing a smaller suite effect to large proofs, I changed
**only the build recipe** on Std.

| Effect of the shortcut on Std, four blocks | Instructions (billions) | CPU (s) | Wall (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Incremental native O2, B − A | −1.2962 ± 0.0026 | −0.51 ± 0.64 | −0.18 ± 0.31 | +0.017 ± 0.038 |
| Native O3, synthetic PGO and fat LTO, D − C | −0.1685 ± 0.0019 | +0.36 ± 0.38 | +0.11 ± 0.22 | +0.020 ± 0.033 |
| Interaction | +1.1277 ± 0.0012 | +0.87 ± 0.95 | +0.30 ± 0.36 | +0.002 ± 0.040 |

The [four orders in the build group](evidence/value-graph-std.csv) put
every image in every position once. For each version, source digests
and checker reports including resource charges matched across recipes.
Instruction savings shrank from **2.114% [2.110%, 2.118%] to
0.415% [0.411%, 0.420%]**
on the very same proof. The comparison cannot identify which compiler
option mattered. CPU and elapsed effects remain unresolved. Repeat this
check before tuning the representation of a promising shortcut.

**It can also reverse the decision.** A second experiment used the
source expression number to look up a closed result or a bound variable's
index before reading the syntax row. Each graph with a full context table
needed another 2 MiB. The two builds of each arm had matching sources and
checker reports, including charges. These are separate paired estimates
from [groups column1203 and local1211](evidence/retrospective-followup.csv).

| Change in instructions | Quick build, two pairs | Optimized build, four pairs |
| --- | ---: | ---: |
| Std | −3.222% [−3.236, −3.209] | −0.357% [−0.358, −0.356] |
| CSLib | −2.794% [−2.800, −2.787] | +0.538% [0.538, 0.539] |

On optimized CSLib, CPU changed −0.26% [−1.58%, +1.09%] and elapsed
time −1.75% [−9.13%, +6.23%]. The instruction reversal is clear.
The timing effect remains unresolved. I left the extra table out.

### Can templates and original expressions share a result?

An original expression retains every argument. A template with the
identity substitution can ask for that original value. The reverse is
unsafe because simplifying a template can discard a premise the original
still needs to prove. Test both orders, including a malformed argument
discarded under a binder. Require an exact match on the expression and
its captured environment.

This choice also changed hash placement. In the two mirrored Std blocks
of [cross1172](evidence/retrospective-followup.csv), placing both keys
in the same slot **without** permitting reuse (E) added 3.83% instructions
[3.82%, 3.84%]. Allowing one-way reuse there (C) saved 1.65%
[1.64%, 1.67%] versus the original control. Moving the keys alone would
have given the wrong answer about sharing. Combining C with the argument
shortcut (B) saved 2.65% [2.63%, 2.66%]. The combined build (D) executed
0.687 ± 0.018 billion more instructions than adding the two savings
would predict.

The [optimized identity group](evidence/value-graph-std.csv) retests C
against the control in four new Std pairs. It saved 1.061% instructions
[1.056%, 1.067%] and 3.59% L2 fills [2.42%, 4.75%] while branch misses
rose 0.61% [0.14%, 1.09%]. CPU changed −1.28% [−2.61%, +0.06%] and
wall +0.50% [−2.64%, +3.75%]. These intervals describe one proof.

### Which findings survived a full run?

Each [exploratory comparison](evidence/value-graph-trials.csv) uses two
mirrored blocks. Each included run freshly checked all 278 exports
and returned 162 acceptances and 116 rejections. These are exploratory
paired changes with 95% intervals. A is the graph with scope reuse.
In group 1162, B reuses argument checks and C tries a separate reader.
They share A. Group 1170 uses new control runs and tests one-way
sharing in B. All builds used native O3, synthetic PGO and fat LTO.

| Change | Instructions (billions) | CPU (s) | Wall (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Reuse argument checks | −2.41 ± 0.04 | −4.10 ± 21.81 | −2.40 ± 2.61 | +0.10 ± 1.90 |
| Read and parse ahead | +17.59 ± 0.02 | +6.20 ± 1.61 | −0.03 ± 7.15 | −0.04 ± 2.91 |
| Share original syntax with templates | −12.71 ± 0.04 | −12.49 ± 5.38 | −1.84 ± 6.58 | −0.13 ± 0.60 |

Argument reuse saved 0.412% [0.401%, 0.424%] of Std instructions
**inside** Arena, consistent with optimized Std alone. On Mathlib the
saving was 0.092% [0.091%, 0.093%], on CSLib 0.020% [0.017%, 0.023%]
and on the full suite 0.204% [0.201%, 0.208%]. Changing the build and
then the workload each reduced the effect. The short pilot overstated
the full instruction saving by a factor of ten.

One-way sharing was the strongest follow-up. Its instruction saving
held up across Arena at 1.076% [1.073%, 1.080%]. CPU time fell 1.78%
[1.16%, 2.39%]. Elapsed time and resident memory were unresolved.
I selected this change for a fresh comparison against the same control.

Sharing reduced charged work on all eleven affected exports.
Peak managed bytes fell on nine and rose on Con Leche by 44,685,812
bytes (1.48%) and Init by 5,969,556 bytes (0.52%). Charges were
identical across repeats of each image. They describe allocated capacity
under the checker budget. The table measures sampled resident memory
across overlapping processes.

One attempt at 1170's second block stopped on `tutorial/133_dup_ind_def`.
The checker reported the expected rejection but `perf stat` exited 0.
Five direct checks per image all returned the expected code 1. I excluded
the incomplete attempt and repeated the interrupted block with identical
validation. The cause of the exit discrepancy is unknown.

### Did one-way sharing repeat?

**Yes for work and CPU service.** [Group 1181](evidence/value-graph-trials.csv)
repeated the two optimized images from group 1170 in four fresh blocks
ordered AB, BA, BA, AB. Each run checked all 278 exports with the expected
162 acceptances and 116 rejections. The intervals below use only the four
new pairs. Both images also passed the 2,044-case differential suite.

| Intel Arena | Control | Sharing | Paired difference, 95% CI |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 103.64 | 100.50 | −3.14 ± 5.07 |
| CPU (s) | 710.67 | 698.55 | −12.12 ± 8.19 |
| Instructions (billions) | 1,180.685 | 1,167.980 | −12.705 ± 0.022 |
| L2 fills (billions) | 28.543 | 27.507 | −1.035 ± 0.254 |
| Peak RSS (GiB) | 9.53 | 9.39 | −0.14 ± 0.54 |

The instruction saving reached Mathlib (1.046% [1.043%, 1.048%]) and
CSLib (1.095% [1.093%, 1.098%]). Elapsed time and resident memory are
still unresolved. Keep the optimization in the optional value graph.
Only a template with the identity substitution can reuse original syntax.
Tests exercise both lookup orders, collisions, changed bindings and an
ill-typed argument discarded inside a lambda.

### Did the four changes work together?

**Yes, at a memory cost.** Every individual elapsed interval in the
[four-step comparison](PERFORMANCE-TARGET.md#which-changes-helped)
crossed zero. Comparing the two endpoints directly in [four new
pairs](evidence/value-graph-integrated.csv) saved **19.84 ± 8.65 s**
and **170.72 ± 13.70 CPU-s**. All four pairs finished faster. The
paired order was BA, AB, AB, BA. The earlier runs determined which
images to test. Only the new runs enter these intervals.

Multiplying the four earlier geometric time ratios predicted a 14.3%
saving. The new estimate was 16.5% [9.5%, 22.9%]. The corresponding
peak RSS forecast was +11.8%, compared with +19.1% [12.2%, 26.5%].
The forecasts were recorded before the new observations. They have
uncertainty of their own.

**Where did the time go?** The [elapsed decomposition](#where-the-seconds-went)
attributes −17.46 ± 0.13 s to fewer instructions, −3.88 ± 1.84 s to
lower CPU time per instruction and +1.50 ± 7.25 s to time outside
the CPU floor. Mathlib, CSLib and Arena Euler accounted for **149.29
± 12.04 fewer CPU-s** by task clock. The other 275 exports saved
23.21 ± 3.15 CPU-s. Task clock excludes wrapper time, so the sum
differs slightly from child CPU. L2 fills fell 37.7% [36.7%, 38.6%].
The host moved more data per second, up 6.9% [6.1%, 7.8%]. That rate
includes all processes. It cannot establish a bandwidth bottleneck.

**What caused the higher peak?** The [standalone Std pairs](evidence/retrospective-followup.csv)
in group local1350 saved 12.8% [10.2%, 15.3%] peak RSS. Even within
Arena, Std's own maximum fell 0.42 ± 0.12 GiB. Mathlib's rose
1.45 ± 0.29 GiB. CSLib's rose 1.50 ± 0.34 GiB but CSLib was absent
at every suite peak. Adding process maxima would give the wrong answer.

| Contribution to the observed suite peak, GiB | Ordinary | Graph | Paired change |
| --- | ---: | ---: | ---: |
| Mathlib's largest sampled RSS | 4.95 | 6.40 | +1.45 ± 0.29 |
| Mathlib's RSS at suite peak minus its maximum | −0.08 | −0.40 | −0.32 ± 0.12 |
| Other processes at suite peak | 3.15 | 3.55 | +0.40 ± 0.22 |
| Suite peak | 8.02 | 9.55 | +1.53 ± 0.53 |

Use the first sample attaining each maximum. All eight peaks included
Mathlib. Euler was the other process in seven runs. Con Leche was the
other process in the final ordinary run. The second row measures bytes
below Mathlib's maximum. Its peaks with Euler were farther apart in
time in the first pair and closer in the second. Sampling gaps reached
119 ms. The intervals describe run variation and exclude peaks that
fell between samples.

Investigate Mathlib's live rows before changing the schedule to avoid
overlap. Even a schedule that separates the two processes completely
would leave the increase in Mathlib's own footprint to explain.

### How can fewer entries cost more memory?

On Con Leche one worker accounted for a **48,046,204-byte increase** in
the managed peak. The other seven workers offset part of it. I traced
the same 3,389 jobs on worker 6 in both builds. The separate diagnostic
runs matched the optimized builds' work and peak charges.

| Worker 6 | Control | Share original values |
| --- | ---: | ---: |
| Graph bytes entering job 31543 | 262,210,608 | 262,210,608 |
| Graph bytes leaving job 31543 | 295,765,040 | 262,210,608 |
| Spill entries entering job 31580 | 0 | 1,551,960 |
| New entries in job 31580 | 479,592 | 465,192 |
| Spill entries added over all jobs | 2,052,076 | 2,017,152 |

The control grew its node index by 32 MiB. It discarded the graph
before the next job. Sharing avoided that growth and kept the graph
for 18 more jobs. In job 31580 the 20,905th new entry took the retained
spill table past its 1,572,864-entry threshold. Doubling to 4,194,304
slots added 40 MiB. The worker then discarded the graph.

Only 3,365 of the sharing build's 2,017,152 spill entries received a
hit from a later job. This table protects a single check from repeated
collisions. I tried ending its lifetime at each declaration while keeping
the reusable values. That exposed two separate problems.

### Can a correct report hide a lifetime bug?

**Yes.** The first prototype charged the table to the same owner as
failed equations. On retry it emptied the equation cache and released
both charges. The still-live table could continue to grow. A diagnostic
assertion failed inside a worker. [The join](../../src/check/environment/frozen.rs)
and [serial retry](../../src/run.rs) recovered the expected acceptance.
The missing worker reports and different resource totals exposed the
change in execution. I discarded that recording and stopped timing
the prototype.

An observer that logged the releases without interrupting the worker
found 113 premature releases in 73 CSLib declarations, with up to 20 MiB
unaccounted for in a single worker. Giving the table its own charge
fixed this. Both versions still reported exactly 7,283,352,180 work
units and 4,553,116,252 peak managed bytes. Neither total tests the
budget between peaks.

The [regression test](../../src/check/environment/kernel/dag/typing.rs)
keeps a spill entry live across an interrupted retry and a successful one.
It caught a 320-byte shortfall on the broken prototype and passed on
the corrected version and the branch. For changes to storage ownership,
test the charge **at the boundary where one owner finishes**. Require
every diagnostic worker to report a result and check its executable's
own reference totals before interpreting the profile.

### Did the smaller table cause the higher peak?

**Keeping two graphs longer did.** On CSLib the corrected experiment
saved 80 MiB of spill storage at the eight workers' respective peaks.
Yet workers 0 and 2 each grew a node array from 128 to 256 MiB. Their
graphs held 4,194,603 and 4,194,544 rows when discarded, just 299 and
240 past the doubling boundary. The other six worker peaks fell.

I replayed the experiment with a single intervention. Workers 0 and 2
discarded their graphs after the same jobs as the control, 342798 and
284814. All actual allocations still counted against the same budget.
No proof result was reused between runs.

| [CSLib diagnostics](evidence/value-graph-retention.csv) | Managed peak (bytes) | Change from A (MiB) | Charged work |
| --- | ---: | ---: | ---: |
| A. Retain the spill table with the graph | 4,424,214,820 | — | 7,289,464,362 |
| B. Drop the table after each declaration | 4,553,116,252 | +122.93 | 7,283,352,180 |
| C. B with two earlier graph discards | 4,297,437,808 | −120.90 | 7,281,823,236 |

Both doublings disappeared. Work fell by 4,160,689 units on worker 0
and rose by 2,631,745 on worker 2. The other six workers matched B in
every recorded field specific to the worker. These are exact counts
from one check per condition. The coordinator charge plus the sum of
the individual worker peaks reconciles to the managed peak in each
case. The peaks can occur at different times. This diagnostic measures
neither simultaneous RSS nor speed.

Why did B keep the graphs? At the original discard points the estimated
footprints in A exceeded the 512 MiB retention quota by 21.82 and
21.14 MiB. Removing the spill table brought those excesses down to
1.82 and 1.14 MiB. The [retention policy](../../src/check/environment/kernel/retention.rs)
could now meet the quota by discarding construction indexes alone.
The row counts at those jobs were identical in A and C.

The two jobs were chosen after observing the regression. Keep the
replay as a causal test. A deployable policy has to decide from the
state **before** the next job. Compare how much useful work the retained
graph can save with the next allocation it can trigger, then test on
different proofs. A smaller allocation alone can move a worker closer
to a much larger one.

**Decision.** Keep A. With optimized builds, B reduced Con Leche's
peak RSS by 8.04% [4.80%, 11.16%] in [four local pairs](evidence/retrospective-followup.csv)
(local1214). One control overlapped an input hash check and remains
in the sample. In [two full Arena pairs](evidence/value-graph-trials.csv)
(1214, AB then BA), managed peaks fell on 39 inputs but rose on Mathlib
(4.18%), CSLib (2.91%) and Arena Euler (1.69%). These charges repeated
exactly. Total instructions fell 0.235% [0.232%, 0.238%]. The intervals
for elapsed time (+2.89% [−11.72%, +19.91%]) and peak RSS (+4.56%
[−10.79%, +22.55%]) include improvements and regressions. Resolve the
known growth on large proofs before spending more time on confirmation.

### Which side of the reader was waiting?

The helper read ahead with three 64 KiB buffers and prepared canonical
application records. The ordered checker consumed these hints and kept
responsibility for validation. After accounting for the extra thread,
the sampled start of Mathlib's proof team moved by **+0.05 ± 4.46 s**.
This does not resolve a start-time improvement. Across both blocks the
helper added instructions on all seven large inputs in the run table.

On [one Proofiler capture per design](evidence/reader-waits.csv) the
control checker ran for 30.01 s before Mathlib's first proof worker ran.
With the helper it ran for 27.08 s, waited on synchronization for 2.09 s
and spent 5.90 s runnable. The helper ran for 6.70 s and spent 28.32 s
in synchronization waits. Across all eleven eligible files the ordered
threads used 5.53 fewer CPU-s while the helpers used 13.34 CPU-s.
These observations include other host activity. They cannot attribute
every wait to a particular channel or establish a throughput limit.

Proofiler initially labeled the first child of the checker as a worker.
For C, identify the separate reader by spawn order on files of at least
8 MiB. Check that it runs before all eight proof workers. Count its
service and exclude it from the first proof team. A first capture failed
a comparison against an older build's accounting and was discarded.
Both retained captures matched a full run of their own executable.

### Did sharing a whole application tree pay?

Different source expressions can produce the same nested application
after substitution. Experiment 1240 compiled small typed applications
into at most 13 words of constants, variable reads and calls. Each worker
could reuse a result when every resolved argument, head and call boundary
matched. Original proof terms still required every premise. Two tables
of 4,096 entries each cost 512 KiB per graph once activated.

| [One diagnostic run](evidence/tree-reuse-counts.csv) | Nested lookups | Hits | Hits with different source or bindings |
| --- | ---: | ---: | ---: |
| Std | 1,117,294 | 124,009 (11.1%) | 122,372 |
| CSLib | 7,007,085 | 2,021,902 (28.9%) | 1,992,108 |

Nearly every hit crossed a source or environment ID. This establishes
reuse. It leaves out the cost of compiling the tree, gathering inputs
and looking up misses. It also counts a repeated subtree even if the
ordinary evaluator could already reuse an inner application.

**Keep the existing evaluator.** Against the graph at `3388f6c`, the
prototype added 4.718% [4.715%, 4.721%] instructions in [four standalone
Std pairs](evidence/tree-reuse-std.csv). In [two complete Arena pairs](evidence/tree-reuse-arena.csv)
it added work both on the proofs used to investigate sharing and outside
that pair. Mathlib alone added 55.38 ± 0.02 billion instructions.

| Within each full run | Extra instructions (billions) | Extra checker CPU (s) |
| --- | ---: | ---: |
| Std and CSLib | +19.974 ± 0.012 | +9.27 ± 7.70 |
| Other 276 | +68.719 ± 0.010 | +28.94 ± 9.70 |
| All 278 | +88.694 ± 0.022 | +38.21 ± 2.00 |

Each run returned 162 acceptances and 116 rejections. Both optimized
builds passed 2,044 controls. Use A for the control and B for the
prototype, in orders AB then BA. The timed builds used native O3,
separate synthetic PGO and fat LTO without internal observers.
`task-clock` sums CPU time across checker threads. Child CPU includes
the profiler wrappers. The remaining group excludes Std and CSLib.
The intervals use paired differences. With two pairs, they measure very
little of the possible variation. The elapsed change from 103.55 to
108.28 seconds was **+4.73 ± 21.62 s**. Peak RSS changed from 9.37 to
9.71 GiB, **+3.7% [−4.0%, +11.9%]**. Both effects remain uncertain.

The trial changes compilation, input gathering and reuse together. It
cannot tell which part cost the most. Before building another compiled
representation, count the ordinary subtrees a hit would actually skip
after existing lookups. Include compilation work on rejected shapes.
Give priority to removing the demand for an entire argument.

### Does starting earlier explain the reduction in memory?

**Splitting the job was enough on Std.** The earlier prefix experiment
paused the decoder. This time I copied one immutable prefix once the
decoder had read at least an eighth of the file and queued 8,192 jobs
on Intel. Four workers could check that prefix
while the decoder continued. Eight workers took the suffix. The two
partitions had disjoint assignments. A missed proof still required repair.
To isolate overlap I made the decoder wait for the same four workers
without changing their assignments or returning their budget before EOF.

| [Std, quick O2 build](evidence/overlap-std.csv) | Peak managed capacity (bytes) | Peak RSS vs. unsplit | Instructions vs. unsplit |
| --- | ---: | ---: | ---: |
| Unsplit (1170) | 2,107,003,672 | reference | reference |
| Split, wait (1261) | 1,871,903,885 | −13.2% [−23.4%, −1.6%] | +2.39% [2.37%, 2.40%] |
| Split, overlap (1256) | 1,871,903,885 | −13.3% [−19.9%, −6.1%] | +2.39% [2.38%, 2.39%] |

Use the two mirrored blocks of `split1261`. Both split variants gave
identical reports including the charges. Overlap versus waiting changed
elapsed time by −5.6% [−21.8%, +14.0%]. In four separately measured
optimized pairs (`local1260`), overlap versus unsplit reduced peak RSS
14.3% [8.6%, 19.7%] and added 1.461% instructions [1.458%, 1.465%].
The control isolates concurrency on Std. It leaves placement, graph
retention and phase boundaries as possible explanations for the saving.

The same file includes two mirrored blocks for each alternative. Building
original syntax on identity misses everywhere (1247), with an empty environment
(1248) or at leaves (1249) added 1.32%, 0.78% and 1.26% instructions on
Std. Projecting a field directly from a constructor (1254) and exploiting
a common dependent domain for proof arguments (1258) added 1.88% and
1.39%. All five instruction intervals are within 0.03 percentage points
of those estimates. These are local results. The schedule has a separate
route to lower elapsed time through earlier dispatch on large proofs.

**The Std peak saving did not carry over to the largest proof.** On
[seven large exports](evidence/overlap-exports.csv) the split increased
charged work and retired instructions on every one. The managed peak
fell 16.55% on Con Leche and 11.16% on Std. On Mathlib it rose 0.06%.
The charges repeated exactly. Over the [full suite](evidence/overlap-arena.csv)
peak RSS changed by −0.26 ± 2.06 GiB.

On optimized Intel builds the prototype finished 3.32 s earlier in AB
and 1.55 s later in BA. Across these two exploratory pairs, elapsed
changed by **−0.88 ± 30.91 s** and instructions by **+7.492 ± 0.026
billion**. Distributing the elapsed change across the three terms above
gives +0.56 ± 0.02 s from instruction count, +0.46 ± 11.25 s from
CPU cost per instruction and −1.90 ± 19.68 s outside the CPU floor.
Both binaries passed 2,044 controls and returned 162 acceptances and
116 rejections in every fresh run.

**Earlier dispatch left a long gap in the middle.** In the
[Proofiler timelines](evidence/overlap-waves.csv) Mathlib's original
team ran from 31.32 to 93.82 s. With the split, the first team ran
from 6.60 to 14.64 s. The remaining team ran from 37.26 to 99.63 s.
During the **22.62 s** between them, other exports made progress.
The suite still lacked enough runnable work to use **34.83 CPU-s**
in that interval. Across the whole recording the shortfall fell from
77.67 to 62.22 CPU-s, while time outside the checker grew from 101.08
to 116.68 CPU-s. Some capacity went unused by the checker even when
it had runnable threads. Each trace describes one execution. The
intervals in the CSV bound missing exits, separate from run variation.
The first team includes a coordinator alongside the four workers.
The suite and per-export rows slice the same timeline. Do not add them.

Keep this implementation experimental. In addition to the copy and
extra work, the decoder has less budget until the join. A late failure
can trigger an unsplit attempt and then serial retry. The final ledger
can omit the earlier attempts. Route decisive failures directly to the
existing error path and account for abandoned work before considering
deployment.

### Can one open type replace many concrete checks?

When one application produces a value of type `P x` and another needs
an argument of type `P x`, the checker can compare the family and its
indices before constructing both types. Prototype 1264 opened a repeated
dependent function type with fresh variables and recorded which argument
slots its domains and result used. It required exact agreement on every
projected slot, checked every actual operand and deferred the producer's
own type. A different index or an invalid discarded operand still failed.

In two [quick Std pairs](evidence/overlap-std.csv), instructions rose
0.50% [0.48%, 0.51%] and CPU rose 4.64% [0.13%, 9.36%]. The
[separate counters](evidence/family-usage.csv) recorded 113,942 attempts
to compile a signature on Std, 54,856 deferred results and 13,060 later
requests to materialize one. On CSLib the counts were 859,690, 222,388
and 36,299. Sum hits and misses for compilation. For `family_forced_created`,
misses count newly deferred results and hits count requests to force them.
These single checks include failed attempts. They measure how often
the rule ran. An ordinary lookup could also have reused a type.

**Was deferral worth it?** In two new Std blocks (`force1265`, ABC
then CBA), keep the same signature preparation. A is the existing graph.
B stores the producer's intrinsic type immediately after checking all
its arguments. C defers that type. Against A, B added 0.48% instructions
[0.47%, 0.50%] and C added 0.50% [0.49%, 0.50%]. The direct C versus
B comparison gave +0.015% [0.004%, 0.026%] instructions and +3.23%
[−0.99%, +7.62%] CPU. Most of the extra instructions were already
present with immediate results. Deferral did not recover them. Test
whether the caller can avoid the signature lookup itself before trying
a larger table.

### Which lookups did the compiler remove?

**Mostly hits.** I tried compiling the sequence of argument types a
function expects. Every argument still needs checking. A later type can
read a previous argument directly, reuse a closed value or evaluate a
dependent expression. The program can skip bindings that no later
expression will read.

| [One diagnostic per build](evidence/compiled-domains.csv) | Std | CSLib |
| --- | ---: | ---: |
| Reuses after compilation | 2,233,646 | 7,925,636 |
| Fewer source lookups | 2,477,493 | 7,941,962 |
| Of those, reduction in misses | 2,641 | 107,625 |
| Fewer graph allocations | 125,280 | 538,366 |
| Fallbacks on either build | 945 | 2,857 |

On CSLib, hits accounted for 98.6% of the net drop in lookups. A reuse
can cover just part of a call. For example, a function takes a type
and a value of that type. If the first compiled call supplies only the
type, a later complete call may build the residual function type. The
ordinary loop can consume both arguments without building it. Count how
often a program bypasses an entire construction before extending it.

In [two mirrored Std blocks](evidence/retrospective-followup.csv) with
native O2, this prototype (1335) reduced instructions 1.15%
[1.13%, 1.18%]. Eight alternatives in the same round added instructions.
Protecting closed or recently used entries (1330–32) added 0.32–2.87%,
matching a definition before substitution (1334) added 1.62%, delaying
binder domains (1336) added 1.54% and reusing canonical universes
(1337–39) added 0.84–0.99%. The ranges describe different designs.
Every elapsed interval included zero. Each prototype passed the
2,044 differential controls.

**Leave the compiler out.** The optimized build (1345) saved 1.28%
[1.276%, 1.284%] instructions in four Std pairs. In [two Arena
pairs](evidence/retrospective-replay.csv) the saving shrank to **0.81%
[0.80%, 0.82%]**. All 278 checks matched, with 162 acceptances and 116
rejections. Peak RSS changed −4.1% [−17.5%, +11.5%] and CPU time changed
−0.54% [−6.22%, +5.48%]. Elapsed time went from 100.97 to 102.43 s,
a paired difference of **+1.46 ± 8.57 s**. The timing is inconclusive.
The [margin](#was-the-gain-large-enough) for closing a quarter of the
elapsed gap was −11.70 ± 9.51 s. The evidence favors spending the next
iteration on a broader change. A program that replaces a few cheap
reads while leaving almost every miss in place has limited reach.

### Which early signals transferred to CSLib?

I tested [20 new designs and an unchanged rebuild](evidence/retrospective-recheck.csv)
after the review. Each quick build passed the 2,044 differential checks.
On Std only one design lowered instructions. **All four designs that
lowered the checker’s work charge raised instructions.** The charge bounds
resource use. Operations with the same charge can have different costs.

I picked the best change by L2 fills and the best by instructions for
two more mirrored blocks on CSLib. Both kept their instruction direction.
Neither resolved the direction of elapsed time on either input.

| Native O2, paired changes | Std L2 fills | Std instructions | CSLib L2 fills | CSLib instructions |
| --- | ---: | ---: | ---: | ---: |
| Index a parent through its first child, 1367 | −2.99% [−4.28, −1.67] | +2.07% [2.05, 2.09] | −1.48% [−3.01, 0.07] | +2.59% [2.59, 2.60] |
| Read consecutive binders together, 1371 | +0.18% [−7.21, 8.16] | −0.95% [−0.96, −0.95] | +1.57% [−3.49, 6.89] | −0.81% [−0.81, −0.81] |

Each interval is a nominal 95% Student interval on paired log ratios.
Rows in the same group share a control. Build 1369 reproduced the
control’s `.text` section byte for byte. Its elapsed estimate relative
to the control was −0.95% [−34.50%, +49.79%]. Choose a second workload
to test a specific failure mode. Two selected cases cannot establish a
general ranking.

### Does bypassing the structural index save lookups?

**It increased total probes.** In 1373 an original application kept its
source lookup and skipped the second lookup by structural value. Different
sources could then build separate copies of the same application. In one
diagnostic check of Std per build, the new path handled 7,511,167 calls.
Yet the structural index received **14,072,666 more probes** overall.

| Counter on Std | Control | Bypass |
| --- | ---: | ---: |
| Structural index hits | 25,384,033 | 31,358,078 |
| Structural index misses | 19,239,936 | 27,338,557 |
| Source misses | 18,705,968 | 26,228,408 |
| Ordinary retries | 945 | 946 |

The index includes bindings. These counts describe the whole check,
including retries. They cannot assign the increase to one caller.
In two separate timed blocks the change added 43.5% [41.1%, 45.9%] CPU
and 74.4% [71.4%, 77.4%] peak RSS. Even limiting the shortcut to original
arguments with a single incoming syntax edge (1374) added 8.46%
[8.43%, 8.48%] instructions. A single use in the input can still share
a result with other expressions after substitution.

### What survived the optimized build?

**A smaller instruction saving.** Reading consecutive binders together
saved 0.95% on Std in the quick build. With native O3, synthetic PGO
and fat LTO (1377), the saving fell to 0.553% [0.550%, 0.556%] in
four Std pairs and 0.297% [0.290%, 0.305%] in two fresh Arena pairs.
Across Arena, branch misses rose 0.57% [0.34%, 0.79%]. Those counts
alone cannot tell us how much time the misses cost.

The [full runs](evidence/retrospective-recheck-arena.csv) took 99.36 s
with the graph and 102.32 s with the new reader. The paired difference
was +2.96 ± 7.17 s. A small gain remains possible. The [within-pair
margin](#was-the-gain-large-enough) against closing a quarter of the gap
to a minute was −12.80 s [−23.30, −2.31]. Keep the simpler reader.
Look for an entire pass the consumer can omit.

### What did a third reader change?

I ran the same optimized graph with two and three foreground file slots
(1365). The remaining six or five slots took small inputs at idle
priority. Both schedules used all eight logical CPUs and the default
proof worker count.

**The suite finished sooner even though Mathlib's team started later.**
All four [fresh pairs](evidence/retrospective-recheck-arena.csv) favored
three slots. I added two pairs after seeing the first two. The first
two saved 4.22 ± 33.65 s and the next two saved 7.50 ± 23.31 s. The
pooled intervals below describe these observations, including selection.

| Intel Arena, AB BA BA AB | Two slots | Three slots | Paired difference, 95% CI |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 101.34 | 95.48 | −5.86 ± 5.16 |
| Checker CPU (s) | 691.40 | 700.12 | +8.72 ± 6.12 |
| Other host CPU (s) | 50.19 | 35.21 | −14.98 ± 33.89 |
| Unused capacity (CPU-s) | 69.11 | 28.49 | −40.62 ± 6.81 |
| Peak RSS (GiB) | 9.55 | 9.53 | −0.02 ± 0.26 |
| Mathlib reached eight threads (s) | 32.93 | 47.08 | +14.15 ± 3.83 |
| Mathlib finished (s) | 96.98 | 95.48 | −1.50 ± 6.54 |
| Time left after Mathlib (s) | 4.36 | <0.01 | −4.36 ± 1.72 |

Read the table two ways. First, split eight times elapsed into child
CPU, other busy time from `/proc/stat` and the remainder. Idle and I/O
wait ticks measured separately fell by 40.30 ± 6.81 CPU-s. Other host
load varied, and the observation window itself got shorter. Subtracting
other CPU from elapsed would not give an uncontended benchmark. Second,
split elapsed at Mathlib's exit. The last finisher switched from
`perf/grind-ring-5` to Mathlib every time. The tail consistently shrank.
The change in Mathlib's own finish is uncertain.

In one separate Proofiler capture per schedule, Euler's first worker
started at 31.97 s with two slots and 8.98 s with three. Time with too
few running or runnable threads fell from 77.67 to 36.33 CPU-s.
Mathlib's workers started at 31.32 and 47.01 s. Its checker spent
**8.46 s more running and 7.23 s more runnable** before that start.
The waiting parent process was joining the checker. Its sleep time
overlapped the checker's work. Neither trace showed the checker blocked
on a lock or input during this interval. The traces cannot distinguish
changes in clock speed, cache pressure or other costs while running.

**Did it repeat?** I ran two new pairs in reverse order (BA, AB) through
[`arena.py`](README.md#timing-variation), using the same executable for
both arms and `--baseline-foreground-jobs 2 --foreground-jobs 3`. With
the memory and thread sampler off, the means were 99.02 and 91.38 s.
Three slots saved 9.53 and 5.75 s. That gives **7.64 ± 24.00 s**, too
uncertain to pin down the time saving. The change in unused capacity
repeated at −43.82 ± 6.07 CPU-s. The tail shrank by 4.08 ± 0.90 s.
Keep three slots available for Intel experiments and two as the default.
We have no estimate of the effect on other machines.

At the observed release and service costs, giving Mathlib all eight
CPUs from release would put its finish at 73.25 ± 0.73 s with two
slots and 86.48 ± 3.04 s with three. A schedule that helps today can
leave less room for the next evaluator.

### Did an earlier start bring the last finish forward?

**Neither policy showed a shorter run.** I kept three foreground files
and changed the ten other exports of at least 8 MiB. Mathlib finished
last in all eight runs. Each [two-pair comparison](evidence/retrospective-recheck-arena.csv)
splits the change in elapsed time at Mathlib's first observation with
eight threads. The two intervals covary.

| Change to the ten processes | Time to eight threads (s) | Remaining time (s) | Total (s) |
| --- | ---: | ---: | ---: |
| Four proof workers each, 1380 | −5.85 ± 1.90 | +6.07 ± 16.88 | +0.22 ± 14.98 |
| Eight workers each, nice +4, 1390 | −5.35 ± 1.90 | +7.25 ± 1.36 | +1.90 ± 3.26 |

Fewer workers also changed job placement and sharing. Cedar added
6.287 ± 0.015 billion instructions while Euler saved 1.432 ± 0.015 billion.
The total rose 0.573% [0.570%, 0.576%]. Lowering priority for each
whole process preserved the charges and changed instructions by
0.005 ± 0.040 billion. L2 fills rose 1.53% [1.38%, 1.68%].

In one [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/commit/3c4ada1)
capture per priority, time with too few runnable threads fell from
36.33 to 27.98 CPU-s. Mathlib's checker waited **6.76 s less** for a CPU
before launch, but ran **2.60 s longer**. After launch its eight workers
spent 86.86 and 125.61 **thread-seconds** runnable off CPU, summed across
workers. Their waits overlap. These traces locate a possible cost transfer
and cannot establish its typical size. Keep automatic workers and equal
foreground priority. Next shorten the reader's own running time and
check whether that lowers the last finish.

### What can a larger lookup table recover?

**Changing the lookup key has more potential than retaining more of the
same keys.** I followed every miss in the graph's direct source table
until it returned or failed. A key contains a source expression, its
captured bindings and a universe instance. Original syntax has its own
instance marker. A second, exact table can already handle some misses.

| One diagnostic check each | Steps beneath misses (millions) | Same key and result | Any earlier result | Earlier application | Application with different source and capture |
| --- | ---: | ---: | ---: | ---: | ---: |
| Std | 363 | 3.88% | 52.34% | 48.67% | 39.22% |
| CSLib | 1,859 | 4.28% | 52.22% | 49.84% | 35.86% |
| Mathlib | 6,226 | 2.64% | 55.00% | 53.66% | 39.91% |

**How to read this.** Each percentage uses all metered steps inside
outermost misses on that proof, including secondary lookups and failed
attempts. For each question count a matching subtree once, even if every
child also matches. The columns overlap. These are logical steps. Neither
the steps nor the existence of an earlier result measure avoidable CPU
time. The checker might need to read all children to establish identity.

On Mathlib, 45.31 million of 328.89 million misses returned the same
ID as the previous successful miss for that key. Yet those repeats
covered only 164.56 million steps. **Another 20,659 misses returned a
different ID for the same key.** A different representation need not
mean a different mathematical value. Keep those cases separate and
never turn equality of lookup keys into permission to skip a premise.

The [request counts](evidence/source-miss-work.csv) track the last ID
per key. The [breakdown by identity](evidence/source-miss-identity.csv)
tracks the first completed miss returning each ID. Both histories reset
with the graph. Require that result to have appeared **before entry** to
the current miss. For this second breakdown, allocate the steps to the
outermost matching result. Give an exact repeat priority, then compare
against the first key. Column names list all fields that changed.
Separate original versus typed origin from the universe substitution,
treating the original as an identity substitution. `returned_to_first`
records a return to the first key and ID after a different ID intervened.
Sum the four `source_capture*` columns on application rows for the last
column above. Both request and result breakdowns exclude direct hits.
Observer runs matched the optimized verdict, work and managed peak.

**What I got wrong.** I treated reuse of a key as a proxy for reuse of
a value. The [tree compiler](#did-sharing-a-whole-application-tree-pay)
recognized some matches too late to pay for the lookup. In the
[recent pilot blocks](evidence/retrospective-recheck.csv), reusing application
prefixes (1381–84), probing before reading syntax (1387–89) and preserving
more original constructors (1394–96) each increased Std instructions.
Grouping jobs by dependent domains (1385) added 1.85% [1.84%, 1.86%]
on Std and 1.78% [1.78%, 1.79%] on CSLib. Test recognition **before**
visiting the children, including the cost on unmatched expressions.

### Does a smaller equality table keep the same graphs alive?

**It changed which declarations shared a graph.** Variant 1397 stores
the first successful equality of an application in an unused word of
its 32-byte row. The larger ID owns the entry. It records the smaller
ID and the comparison premise. Other pairs use the ordinary table. The
checker still verifies every original argument. A separate counter build
found 847,842 of 2,179,097 successful pair lookups inline on Std (38.91%)
and 4,843,147 of 10,063,250 on CSLib (48.13%). A request can probe both
locations. Only one can hit.

The initial O2 comparison (1391) added 0.04% [0.03%, 0.05%] instructions
on Std but reduced L2 fills by 1.74% [0.94%, 2.53%]. With native O3,
synthetic PGO and fat LTO, four [fresh Std pairs](evidence/retrospective-recheck.csv)
saved 0.065% [0.063%, 0.066%] instructions and 2.99% [0.93%, 5.01%]
L2 fills. Elapsed time changed −5.78% [−12.78%, +1.79%].

**Keep the change in the optional graph.** In four
[full Arena pairs](evidence/retrospective-recheck-arena.csv) instructions
fell 0.246% [0.245%, 0.247%] and L2 fills fell 2.54% [1.60%, 3.46%].
Every pair used less CPU. CPU time fell **9.44 ± 3.96 s**. The task
clock decomposition attributed 1.72 ± 0.01 CPU-s to fewer instructions
and 7.84 ± 4.31 CPU-s to lower cost per instruction within exports.
This leaves the cause of the lower cost open.

Elapsed time went from 97.41 to 94.83 s, **−2.58 ± 5.40 s**. Peak RSS
changed −0.07 ± 0.62 GiB. Neither effect is clear. I added BA, AB after
seeing AB, BA. The first two differences were +0.06 and −7.10 s, the
next two +0.01 and −3.29 s. Other host work changed −13.27 ± 37.22
CPU-s. Diagnostics ran between the two measurements in pair three,
leaving an eleven-minute gap. Omitting it as a sensitivity check gives
−10.23 ± 5.88 CPU-s and −3.44 ± 8.89 s elapsed. Keep both observations
in the primary estimate and run long diagnostics between complete pairs.

**Why Mathlib differed.** Managed peaks fell on ten exports, rose on
Mathlib and held on the other 267. The [worker replay](evidence/value-graph-inline-retention.csv)
reconciles Mathlib's managed peak with the coordinator and eight worker
peaks. Between A and B, equality maps at those peaks shrank by 102.66 MiB.
Workers 0 and 1 crossed 4,194,304 rows before releasing their graphs.
Each doubled its node allocation from 128 to 256 MiB. Including all
components, Mathlib added **172.24 MiB**.

C kept B's layout and replayed A's twelve graph discards on just those
two workers. Six required an override. Both doublings disappeared,
bringing the peak **34.78 MiB below A**. The other six workers matched B.
The two replayed workers matched A's row counts at every discard but
charged 143,612 fewer work units between them. Across all workers, C
charged 15.34 million more units than B. Restoring the lifetimes did
not restore all lookup behavior. Use this replay to explain the peak.
It uses hindsight and carries no timing estimate.

### What did the new matches displace?

**Moving the entries cost more misses than matching could recover.**
After the 500-run review I tried recognizing applications that yield
the same result under different bindings. One approach assigned a common
ID to syntax with the same pattern of bound variables. A separate pass
computed the pattern and the worker gathered up to four live values.
On [Std](evidence/consumer-demand-std.csv) doing this without consuming
the match (1404) added 8.16% [8.14%, 8.18%] instructions. Using the
result (1405) saved 4.21% [4.18%, 4.23%] relative to 1404, leaving
3.62% [3.61%, 3.62%] more than the unchanged graph. These are paired
log ratios on two mirrored native O2 blocks. The intervals cover very
little run variation.

The alternative selected a candidate by tree depth, number of live
bindings, nearest live value and universe instance once the table was
full size. It compared the open edges and actual bindings on demand.
I then repeated just the placement change with the old equality test.

| [One Std diagnostic per version](evidence/consumer-demand-counts.csv) | Source misses after both tables | Direct evictions | Replayed declarations |
| --- | ---: | ---: | ---: |
| Original placement, 1397 | 18,705,968 | 14,074,367 | 945 |
| Change placement alone, 1416 | 24,077,356 | 18,885,530 | 945 |
| Also compare bindings, 1409 | 20,692,168 | 15,250,471 | 945 |

The new comparison succeeded 4,049,904 times. It saved 3,385,188
misses relative to placement alone. Relative to the original it added
1,986,200. The number of queries changed too. In two fresh mirrored
Std blocks, placement alone added 13.08% [13.06%, 13.11%] instructions.
The comparisons recovered some misses but added another 14.83%
[14.82%, 14.84%] instructions relative to placement alone. Both costs
matter. On CSLib the matcher added 11,502,373 misses and 48 replays.
We did not isolate placement there. Preserve primary placement before
trying a different way to compare bindings.

### Did skipping typed operands cut whole-proof work?

**Keep the current graph.** Variant 1410 checked which arguments a
typed lambda body reads before substituting them. When reduction needed
only the head of a definition, it could skip the intermediate application.
It kept this reduced result out of the raw syntax table. Every original
operand still required verification. The optimized build was 1415.

The [separate counter build](evidence/consumer-demand-counts.csv)
omitted 168,024 out of 1,856,412 operand reads in the affected calls
on Std and 537,359 out of 4,348,885 on CSLib. Total source misses rose
23,777 on Std and fell 57,094 on CSLib. Both kept the control's replay
counts. A skipped operand could have been a cheap lookup. Avoiding a
raw entry can also lead to a later miss. The counts alone cannot tell
how much each contributed.

| [Intel Arena, two fresh pairs](evidence/consumer-demand-arena.csv) | Current | Demand | Paired change, 95% CI |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 96.08 | 98.71 | +2.63 ± 2.30 |
| CPU (s) | 695.10 | 704.68 | +9.58 ± 47.30 |
| Instructions (billions) | 1,165.105 | 1,174.603 | +9.498 ± 0.099 |
| L2 fills (billions) | 27.152 | 27.791 | +0.639 ± 0.055 |
| Peak RSS (GiB) | 9.33 | 9.70 | +0.37 ± 2.65 |
| Median RSS (GiB) | 6.09 | 6.23 | +0.14 ± 2.37 |

Mathlib, CSLib and Arena Euler added 8.620 ± 0.083 billion instructions
between them. Cedar saved 0.136 ± 0.017 billion. Mathlib finished last
in all four runs. Both elapsed differences were positive (+2.45 and
+2.81 s), with 12.27 ± 32.37 CPU-s more other host work. Two pairs
give a fragile time estimate. The predicted reduction in total work
also failed to appear. Peak and median RSS remain unresolved.

These checks follow the 500-run review. AB then BA used three foreground
and five idle jobs. Both executables used native O3, synthetic PGO and
fat LTO without internal counters. Each passed 2,044 differential cases.
Every run returned 162 acceptances and 116 rejections with full event
coverage. The [Std comparisons](evidence/consumer-demand-std.csv) include
four optimized pairs and two mirrored O2 blocks per earlier prototype.
The counter runs used separate binaries. Blank fields indicate an absent
probe. Their Std charges matched the corresponding timed builds.

## Testing the revised strategy

These follow-ups use the graph with inline equality (1397) as a fixed
control. They are outside the 500-run review. The [small tests](evidence/decision-screens.csv)
report paired changes with nominal 95% intervals. The [diagnostic counts](evidence/decision-counts.csv)
come from separate instrumented runs, one per input and version.

### Could we remember a judgment without building the value?

Yes, but on Std the next consumer often wanted the value. I kept the
source key, placement and checks of every original argument. When an
application passed, the entry could store its verified type alone.
Only a request to check that application could use the entry. A request
for its value still had to build it.

The checker computed the type 1,582,849 times. Later requests reused a
saved judgment 115,249 times and requested a value at a judgment entry
456,553 times. These counts include repeat visits to the same entry.
Probes of the direct table rose from 55.74 to 58.79 million. Instructions
rose **2.463% [2.462%, 2.465%]** in two mirrored Std pairs (1420), despite
113.4 MiB less peak managed capacity. Restricting the shortcut to private
applications still cost 1.21% [1.20%, 1.23%] (1421). Disabling publication
cost 4.67% [4.66%, 4.67%] (1422). The last version also counted all bypass
work toward conflict protection, so it cannot isolate publication cost.

### Did fewer fallbacks save work?

For a large natural number, a branch that ignores its induction hypothesis
can proceed directly with the predecessor. I tested that rule when the two
binders and the unused variable were immediately visible (1449). The graph
then completed 252 more declarations on Std and 259 more on CSLib. Adding
the steps of successful and failed attempts to ordinary replay told a
different story.

| One diagnostic each | Replays before → after | Extra graph steps | Replay steps saved | Net steps saved |
| --- | ---: | ---: | ---: | ---: |
| Std | 945 → 693 | 1,929,091 | 3,091,476 | 1,162,385 (0.237%) |
| CSLib | 2,857 → 2,598 | 3,177,636 | 3,420,571 | 242,935 (0.011%) |

Reducing the branch to look for a hidden opportunity (1450) found none
in 246 more attempts on Std and 2,111 on CSLib. Count the work of each
route. These logical steps have different costs. They cannot establish
a time saving.

### Did SIMD pay for the new table?

On Std, matching eight full hashes with AVX2 instead of scanning the same
group sequentially cut branch misses 14.05% [5.90%, 21.50%] and instructions
0.78% [0.75%, 0.80%]. Against the original table the vector version still
added **2.10% [2.06%, 2.14%]** instructions. The three comparisons share
two mirrored blocks. CPU time remained uncertain. Compare the lookup
primitive inside a fixed layout and the resulting table against the one
it would replace.

### How much of an earlier application can we trust?

The first prototype (1453) indexed argument sequences by the first
position where they differed. It let the previous argument's intrinsic
type serve as the goal for its replacement. All 2,044 differential cases
passed. A new [regression test](../../src/check/environment/kernel/dag/typing.rs)
found a different outcome. Block the direct conversion from the new
argument's type to its required domain, leaving the two conversions via
the previous type available. The prototype still returned success. The
test forces an incomplete search. It demonstrates a bypass of the
ordinary fallback, without establishing that a false theorem was accepted.

I excluded 1453 from timing. Version 1459 shares only verified premises
with unchanged operands and unaffected domains. It checks each changed
argument against the actual domain. It passed the new test. On Std, the
index and replay together added 4.07% [4.05%, 4.08%] instructions and
8.43% [6.84%, 10.05%] CPU time in two pairs. We cannot attribute that
cost to either part alone. Keep the regression. Before sharing a new
judgment, block the comparison the checker would otherwise have made
and verify that the proposed shortcut has an independent justification.

Two other designs preserved the primary lookup and used a second table
to recognize applications with the same actual bindings. On Std, a link
back to the primary entry (1454) cost 11.114% [11.111%, 11.118%] more
instructions. Keeping the complete entry (1455) cost 11.303% [11.301%,
11.305%] more. Avoiding the [placement penalty](#what-did-the-new-matches-displace)
alone was insufficient. Both still traversed the source to check a match.

### What did processing rows as they arrived save?

I computed the set of universe parameters for eligible rows as the reader
published them. On CSLib this appeared to remove 1.70% [1.69%, 1.71%]
of instructions. The prototype also doubled the width of the summary
from 16 to 32 bits. Wider sets alone saved 1.23% [1.23%, 1.23%].
With the width held fixed, processing during decoding saved **0.481%
[0.474%, 0.487%]** and increased branch misses 5.76% [4.24%, 7.30%].
CPU changed +0.03% [−1.89%, +1.99%]. The two mirrored blocks compared
the original, a wide column (1433) and the streaming version (1452).
They give little reason to add the extra decoder paths. Check where
the reader spends time after the summary before expanding this design.

### Which savings reached Arena?

I measured the [two optimized candidates](evidence/decision-arena.csv)
against the same three-reader graph in separate blocks. Each input was
checked afresh. The control and both candidates passed the same 2,044
differential cases. Each run reproduced 162 acceptances, 116 rejections
and the control's per-export work and peak capacity charges. These runs
use native O3, synthetic PGO, fat LTO and external counters at full coverage.

| Paired change, nominal 95% CI | AVX2 reader, two pairs | Reused binding paths, four pairs |
| --- | ---: | ---: |
| Instructions (billions) | −2.490 ± 0.013 | −21.603 ± 0.004 |
| Checker CPU (s) | −0.50 ± 24.10 | −9.79 ± 17.81 |
| Elapsed (s) | −1.81 ± 0.71 | −0.92 ± 4.12 |
| Peak RSS (GiB) | +0.37 ± 5.05 | −0.12 ± 0.32 |

**Leave the reader unchanged.** In AB then BA, both faster AVX2 runs
had less competing work. Other host activity changed by −12.19 ± 30.48
CPU-s. Mathlib reached its worker phase 1.10 ± 11.48 s later. Two
similar elapsed differences can produce a narrow interval even when
the proposed explanation has little support. The instruction saving
is real and small. Test removal of an entire pass next.

**Keep binding reuse in the optional graph.** A worker remembers up to
64 environment IDs from the last long walk. Immutable edges allow it
to reuse the common part of a path after a push, pop or change of sibling.
An aborted graph can reuse a numeric ID for a shorter path, so the
worker forgets the path before resuming. Logical charges stay unchanged.
Mathlib, CSLib and Arena Euler accounted for **18.242 ± 0.006 billion**
of the saved instructions. L2 fills rose 1.36% [0.02%, 2.71%].

BA and AB saved 21.603 ± 0.032 billion instructions. Two further pairs
in the opposite order saved 21.603 ± 0.019 billion. Checker CPU fell
in all four pairs, by 0.66, 26.11, 5.73 and 6.67 s. Retain the full
variation when judging time. At the control's CPU cost per instruction
this change would close **5.83 ± 0.52%** of the CPU gap. The candidate
averaged 98.46 ± 9.03 s against 99.38 ± 12.99 s. Its 695.04 ± 13.56
CPU-s imply **86.88 ± 1.70 s** at full occupancy. Mathlib finished
last in all twelve runs. Neither change resolves the larger bottleneck.

### Would balancing the workers be enough?

**No.** With binding reuse, the checker occupied 88.41 ± 6.11% of
the eight logical CPUs. It still needs to remove **30.93 ± 1.33%**
of its CPU time even if all eight stay busy. Mathlib reached its team
at 49.55 ± 6.70 s. At the same launch time and cost, giving that team
all eight CPUs immediately would put its finish at **88.62 ± 7.28 s**.
These are two limits on the same four runs. Use both when judging an idea.

I traced a separate 98.66 s run of the same optimized image. The
[phase breakdown](evidence/decision-phases.csv) shows 96.58 CPU-s
outside the checker. For 36.32 of those CPU-s there were too few
running or ready threads. The rest includes time when the checker
could have run. Treating it all as a shortage of jobs overstates what
a new queue could fix. Across the two hardware threads of each physical
core, the checker used 162.95, 180.02, 174.39 and 175.31 CPU-s.
Mathlib's eight workers used 37.8–40.0 CPU-s each. They also spent a
combined 85.53 thread-seconds ready to run. Those waits can overlap
each other and other useful work.

In this trace Mathlib started its team at **47.70 s**. Halve the worker
time under construction, type derivation or comparison, counting each
sample once. The [resulting budget](evidence/decision-budget.csv)
gives 54.61 s of total work spread perfectly over eight CPUs, or 66.69 s
with the observed gaps. But Mathlib alone would still take
`(313.06 − 281.02 / 2) / 8 = 21.57` s after launch. Its earliest finish
would be **69.27 s** at that launch time. Even with this hypothetical
speedup, the team would have to start by **38.43 s**. This is a
scenario from one trace. It shows why reducing service and advancing
the last team's release belong in the same experiment.

### Which substitutions can disappear?

To reduce a named definition, the checker can read its arguments
directly. On a supported full call it compiles the body into
operand reads, applications and projections. Closed operands stay with
their exact universe instance. A repeated function type can use the
same machinery to build its domains and result. Every invocation still
checks every original argument, in order, against its instantiated domain.

| [CSLib, one diagnostic per build](evidence/substitution-counts.csv) | Source hits (M) | Source misses (M) | Index admissions (M) | Ordinary retries |
| --- | ---: | ---: | ---: | ---: |
| Control observed by 1477 | 135.11 | 107.44 | 83.56 | 2,857 |
| Compile named definitions (1473) | 132.22 | 102.70 | 81.46 | 2,858 |
| Also compile function types (1481) | 120.62 | 97.85 | 78.23 | 2,858 |

The [earlier compiler](#which-lookups-did-the-compiler-remove) saved
107,625 misses on its own CSLib comparison. Here the reduction reached
9.58 million. Even so, the work charge rose from 7.286 to 7.331 billion.
Compilation and instruction reads consume the logical budget. Count
retired instructions separately. Fewer admissions also need not save
memory. Storing an application beside its newest operand (1479) removed
18.39 million index admissions on CSLib. The graph still needed its
application rows. Peak managed capacity rose 25.2 MiB.

The [short tests](evidence/substitution-screens.csv) show what each
choice added. Reusing parts of a checked application (1469–70) or
passing the expected type down the construction (1478) increased the
Std instruction count by 0.25% [0.24%, 0.26%] to 0.91% [0.91%, 0.92%].
A restricted rewrite for changed parameters (1471)
saved 0.69% [0.68%, 0.70%]. Relative to compiling definitions alone,
adding signatures saved 2.05% [2.04%, 2.06%] and supporting nested
binders saved 1.530% [1.527%, 1.532%] in the same two O2 blocks.
The combined signature compiler can build a domain that contains
another binder. Only earlier arguments can occur in its scope.
The [test](../../src/check/environment/kernel/dag/program/tests.rs)
changes an unused argument, then swaps two used ones and requires
rejection before the next argument receives a type.

### Why did lower memory on Std turn into a higher Arena peak?

Four optimized Std pairs put peak RSS **18.18% [16.01%, 20.29%] lower**
when workers could start on immutable prefixes and keep their private
state for the next prefix (1465). But two native O2 pairs with exactly
the same batches and a wait after each (1466) also showed a decrease
of 15.60% [8.67%, 22.01%] against their own control. Turning on overlap
at fixed batches changed the peak by +1.00% [−9.36%, +12.55%].
The partition alone could lower memory on Std.

The [full runs](evidence/substitution-peaks.csv) tell a different story.
Mathlib workers started during the read at 7.05 ± 2.54 s,
39.30 ± 6.38 s earlier than the control. The last team started at
71.75 ± 2.54 s, **25.40 ± 6.37 s later**. At each run's aggregate peak,
the paired difference in Mathlib's contribution was +2.49 ± 3.04 GiB.
The difference in Mathlib's own peak was +0.58 ± 0.45 GiB. These
quantities answer different questions. At the new peak, more of
the large proof was resident while CSLib and Cedar were still running.

Low-priority checks also stayed live. For example, elapsed time for
`perf/magma-list-pair-n21` rose **83.90 ± 47.61 s**. Its CPU time
changed by −0.49 ± 8.71 s. It finished last in one of the two pipeline
runs. Checker occupancy rose by 2.19 ± 1.86 percentage points. In the
[Proofiler traces](evidence/substitution-waves.csv) the shortage of
runnable work fell from 36.32 to 13.51 CPU-s.
Mathlib's coordinator used 37.07 and 41.39 CPU-s, respectively, and
spent 10.63 and 25.05 s ready to run. In the second trace the early
worker groups used 137.15 CPU-s and spent 98.40 thread-seconds ready.
A busier machine kept the reader waiting. The two traces illustrate
the mechanism. Use the paired checks for estimates of repeatability.

Keep the current reader. Separate the cost of making an immutable
prefix available from the cost of competing with the decoder. Measure
the last exit of every file that might become the new tail.

### What reached the full suite?

The [16 full runs](evidence/substitution-arena.csv) used the same control
executable at `c42e8e9` with the optional value graph. The first two
groups compared three builds each in mirrored order. The third repeated
only the control and the selected build with new runs in both orders.
Each row gives a paired change and nominal 95% Student interval.
Only the last row uses a different control.

| Change | Instructions (billions) | CPU (s) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Overlap reader and workers | +17.991 ± 0.083 | +39.22 ± 46.09 | +3.03 ± 4.27 | +3.12 ± 2.28 |
| Compile definitions | −9.291 ± 0.128 | −6.52 ± 33.88 | −0.39 ± 9.87 | −0.06 ± 2.36 |
| Definitions and function types | −14.160 ± 0.018 | −13.45 ± 6.95 | −0.86 ± 19.78 | −0.54 ± 3.68 |
| Both with nested binders, first two pairs | −26.029 ± 0.028 | −27.21 ± 25.32 | −4.00 ± 9.01 | −0.71 ± 8.03 |
| Same build, two new pairs | −26.033 ± 0.037 | −26.02 ± 7.08 | −5.18 ± 36.22 | −0.69 ± 5.43 |
| **Both with nested binders, four pairs** | −26.031 ± 0.006 | −26.61 ± 2.90 | −4.59 ± 3.97 | −0.70 ± 0.99 |
| Increment from binders alone | −11.870 ± 0.046 | −13.76 ± 32.27 | −3.14 ± 28.78 | −0.17 ± 4.34 |

**Keep the substitution compiler in the optional graph.** The two
confirmation pairs saved 25.46 and 26.58 CPU-s. Elapsed savings were
8.03 and 2.33 s. The larger saving coincided with 41.64 fewer CPU-s
of other host work. Across all four pairs, other work changed by
−11.39 ± 34.14 CPU-s. Pooling includes the runs used to choose the
candidate. The direction repeated, but the two new pairs alone leave
elapsed time unresolved.

All six large proofs retired fewer instructions, including Mathlib
(−10.876 ± 0.004 billion) and CSLib (−4.945 ± 0.001 billion). L2 fills
fell by 0.531 ± 0.249 billion and branch misses by 0.277 ± 0.005 billion.
The host read 59.03 ± 42.17 GiB less and wrote 13.17 ± 4.22 GiB less.
These counters include other processes. Neither peak nor median
RSS establishes a memory saving. The median changed by −0.23 ± 0.38 GiB.

Mathlib finished last in all four pairs. After launch its CPU use fell
by 14.59 ± 4.17 s. Launch time changed by +1.08 ± 6.82 s. At the new
build's 662.85 ± 2.82 CPU-s, full occupancy implies **82.86 ± 0.35 s**
at the same rate. Giving every CPU to Mathlib at its team's launch
would put its finish at **85.36 ± 5.02 s**. These bounds overlap.

### How far can the new evaluator go?

In the [new trace](evidence/substitution-waves.csv), the four cores
supplied 163.56–166.91 CPU-s each across their two logical CPUs.
[Mathlib's busiest worker](evidence/substitution-lanes.csv) used 38.27
CPU-s, 2.5% above the team's mean. The last worker to exit used 37.50
CPU-s and spent 6.41 s ready to run. Std's busiest worker was 49% above
its team mean, but the entire team finished at 45.18 s, before Mathlib's
workers started at 48.19 s. Track which imbalance can move the last exit.

Two different changes have to fit together.

* **Remove repeated work.** The [26,907 worker samples](evidence/substitution-service.csv)
  cover 558.05 CPU-s. Construction, type derivation or comparison
  appeared on stacks accounting for 481.36 CPU-s. At least two appeared
  together for 353.24 CPU-s. Just **10.49 CPU-s** landed in the program
  routines themselves. Making dispatch free would leave most of the
  work in the caller or the operations it requests.
* **Leave enough time for the last proof.** In this trace, halving the
  cost of the three overlapping paths once per sample gives 52.55 s
  with perfect occupancy or 62.04 s with the same gaps. But Mathlib's
  team would still need 298.53 − 266.07 / 2 = 165.50 CPU-s.
  Even with all eight CPUs to itself that puts its finish at **68.88 s**
  with unchanged launch time. Under this assumption the team would
  need to start by **39.31 s**. A shorter worker phase could itself
  free the reader sooner. Measure both in the same run.

These are conditional estimates from one trace. A shared stack is
evidence of related work. It does not say which operations can disappear.
The 62.04 s scenario would require moving some work earlier to be feasible.

## What would an instruction cutoff have missed?

**It would have dropped the substitution compiler.** After the original
500 runs I tested nine more changes in 40 full checks. Keep these
[follow-ups](retrospective.py) separate. They include the experiments
that prompted this question. The 10% threshold measures progress toward
the deadline. It is demanding enough to distinguish the two explanations
below. It would be a poor admission rule.

Six changes clearly cut instructions. Two cut CPU time and two cut
elapsed time. Only the compiler with nested binders did all three.
No follow-up clearly cut peak RSS. These are nominal paired 95%
intervals and overlapping comparisons, so the counts describe these
experiments only.

* At the control's CPU time per instruction, the compiler (1487E) would
  save **15.70 ± 0.05 CPU-s**. That falls short of 10% of its control's
  gap to 480 CPU-s. The measured saving was **26.61 ± 2.90 CPU-s**,
  clearing that threshold. The four pairs include two confirmation pairs.
* Could the average cost have fallen just because less work went to
  expensive proofs? I [split each pair by export](evidence/lookup-contributions.csv)
  before estimating the intervals. Redistribution accounted for just
  **0.14 ± 0.02 s** of the task-clock saving.

| Compiler minus control, task-clock seconds | Instruction count | Shift across proofs | Cost within proofs | Total |
| --- | ---: | ---: | ---: | ---: |
| Mathlib | −7.85 ± 0.04 | +1.290 ± 0.004 | −7.53 ± 3.20 | −14.09 ± 3.22 |
| Other 277 | −7.68 ± 0.04 | −1.43 ± 0.02 | −3.77 ± 5.64 | −12.88 ± 5.63 |
| All 278 | −15.54 ± 0.05 | −0.14 ± 0.02 | −11.30 ± 2.88 | −26.98 ± 2.84 |

The first estimate uses all child CPU time and the control's rate.
The table uses the [symmetric split](README.md#timing-variation) on
per-process perf task clocks. Both rows keep the suite denominator.
Intervals on sums use the original pairs. The other 277 clearly saved
time even though their rate contribution alone remains unresolved.

**Fewer cache fills would be the wrong explanation to assume.** Total
L2 fills fell by 531 ± 249 million. In the same symmetric split, the
contribution from changes in fills per instruction within proofs was
**+102 ± 250 million**. The same calculation gave **−68.7 ± 4.6 million**
branch misses. These counters suggest where to look. They cannot price
branch stalls or exclude frequency, contention and scheduling effects.
Use the same proofs to test which operations disappeared.

### How to find an earlier attempt

Run `python3 -B scripts/bench/retrospective.py --find universe coverage`
or substitute `prefetch`, `signature std`, `arena reuse` or a trial number.
All terms must match. Bare numbers select experiments. The output shows
the change from the named control and nominal 95% intervals. Negative
numbers mean less time, work or memory. Run without arguments for the
original 500 runs. Use `--followups` for the next 66 or `--all` to
account for the entire search without pooling different image pairs.

The search covers 96 full comparisons and 346 smaller comparisons.
Look at the **control** before interpreting the decision. In 1446,
comparing AVX2 with the old table changes layout. Comparing it with the
scalar scan of the same table isolates matching. A timing interval
spanning zero leaves both explanations open.

For the initial review, 43 comparisons have explicit links to smaller
tests. Matching the screen number and both image identifiers gives 84
distinct comparisons. For example, Arena 122B used arm C of Init screen
126. Trials 857B and 903B shared two screens, each shown once. The
remaining early [pilot records](evidence/retrospective-pilots.csv) lack
that link or a usable pair. Keep them in the audit without guessing
their names. Later tests include the 88 comparisons from
[270 individual checks](evidence/retrospective-followup.csv) and 174
published summaries. The [index](evidence/retrospective-index.csv) supplies
missing descriptions, sometimes at the level of a whole family. These
counts describe available comparisons, including repeats and shared controls.

### Which lookups are worth removing?

**A match may save just the final lookup.** The compiled signature already
has a head and arguments. If they exactly match the expected application
or a verified argument's intrinsic type, the worker can use that node
directly (1491). A diagnostic build saw 1,162,635 matches in 2,922,087
attempts on Std and 4,767,938 in 10,679,489 on CSLib. It still had to
produce and compare the operands and check every domain.

Over two [reversed Arena pairs](evidence/lookup-arena.csv) the shortcut
saved **3.161 ± 0.066 billion instructions**. At the old rate, even that
many instructions represent under two CPU-seconds. The observed changes
were −1.67 ± 9.81 CPU-s and −2.31 ± 9.02 s elapsed. Competing host work
changed by −17.13 ± 55.89 CPU-s. The interval on elapsed time covers a
regression. Keep the simpler compiler. The test supports the small
instruction saving and leaves latency unresolved.

The [smaller experiments](evidence/lookup-screens.csv) also tested
prefix reuse, open signatures, temporary registers and direct entry
to a signature's result. Each saved less than half a percent of Std
instructions at O2. Two attempts to store exact small keys directly
in index tags increased instructions. More entries per line, fewer
probes and cheaper lookups are three different hypotheses. A smaller
test can expose repeated work without measuring its cost on Arena.

### Did removing the coverage pass help the reader?

**It reduced typical resident memory but delayed Mathlib's workers.**
Reusing universe coverage across declarations (1116B) saved 4.74%
[4.74%, 4.75%] of Arena instructions. I then tried storing the coverage
bits directly in each expression row. This removes a separate vector
and its scan. It also makes reading the binding information more
expensive. Two implementations (1242 and 1493) increased Std instructions
at O2 by 2.45% [2.44%, 2.46%] and 1.25% [1.25%, 1.25%] against their
respective controls. The newer version also added 1.28% [1.28%, 1.28%]
on CSLib. These are separate tests on different revisions.

| Candidate 1493 minus control, two Arena pairs | Difference with nominal 95% CI |
| --- | ---: |
| Instructions (billions) | +14.795 ± 0.055 |
| Mathlib CPU time before the team started (s) | +1.51 ± 0.03 |
| Time to Mathlib's team (s) | +2.75 ± 0.65 |
| All checker CPU time (s) | +4.36 ± 35.03 |
| Elapsed time (s) | −0.85 ± 10.19 |
| Median RSS (GiB) | −0.309 ± 0.078 |
| Peak RSS (GiB) | +0.10 ± 2.97 |

Keep the separate column. The instruction cost survived optimization,
the typical memory saving did not establish peak relief, and there is
no clear improvement at the finish. To distinguish the cost of packing
from a change in lookup behavior, hold the layout fixed and count
coverage queries that still need a full walk. Test a cheaper sequential
pass before adding a decoding step to every worker.

### Does the build change the answer?

**Yes, even on exactly the same proof.** Compare instruction counts
within each build recipe. A smaller test changes the workload. A quick
build can also change which code runs inside the hottest loops.

| Candidate and proof | Quick build, two pairs | Optimized build, four pairs |
| --- | ---: | ---: |
| Direct source column, CSLib | −2.794% [−2.800, −2.787] | +0.538% [+0.538, +0.539] |
| Reuse the execution stack, Std | −1.574% [−1.578, −1.570] | +0.534% [+0.530, +0.539] |

Run `python3 -B scripts/bench/retrospective.py --builds` over the
[matched observations](evidence/retrospective-builds.csv). Match the
input hash and **both** source digests. Confirm identical checker
reports, including charges, across recipes for each source. Require
both execution orders. Within each screen use the paired log ratios
and their 95% Student intervals. Count each proof and source pair once.
A direction counts only if every repeat in that recipe supports it.
Some comparisons share a control. The archive includes every matched
screen from the saved quick reports and build manifests through the
Std register test (1524). All counters reported full coverage.

In this review, 17 proof and source combinations covered 114 paired
observations. Of 11 clear instruction reductions in the quick builds,
nine survived optimization and two reversed direction. The four clear
CPU changes in the quick builds all became uncertain. None of the 17
comparisons resolved the direction of the elapsed change in the optimized
build. These are selected
experiments. Their frequencies describe this archive. They cannot
estimate how often a new optimization will win. The builds change
optimization level, code generation units, LTO and synthetic PGO
together. A reversal calls for a controlled test of generated code.

### Did most successful matches avoid construction?

**Very few new rows disappeared.** I delayed construction of the next
argument's expected type. When the argument already had a verified type,
I compared their application trees before building the new one (1520).
Every original argument still required verification. A second build
always constructed the type after the comparison (1521).
Over two reversed Std blocks the comparison plus forced construction
cost 1.400% [1.384%, 1.417%] more instructions
than the original path. Acting on the result saved 0.618%
[0.604%, 0.632%] against forced construction. It still cost **0.774%
[0.771%, 0.776%] more** than the original.

On CSLib, [4,239,212 of 5,056,641 attempts](evidence/operand-counts.csv)
matched. The graph saw 2,312,652 fewer successful structural lookups
and just **1,145 fewer new entries**. These are net changes through
the last consumer, measured separately from timing. Counting each
match as an allocation saved would have badly overstated the benefit.

### Why did a compiler change make the graph larger?

Each argument check empties the execution stack. In 1523 I reset
the 32-visit allowance for each domain and kept the 32-slot operand
stack. I also allowed **both** signatures and definition bodies to
use all 255 words the header can address. A 256-word program falls
back before publication. The compiler handled 4,231,866 more argument
domains on CSLib. It removed 858,375 graph insertions. Managed peak
capacity **rose 345.44 MiB**.

[Summing the eight worker peaks](evidence/operand-capacity.csv) accounts
for the increase. Three workers each grew from 128 to 256 MiB of graph
rows. Program storage contributed 28 MiB. All other categories together
offset 66.56 MiB. Each worker reached its peak on a different job.
The managed peak sums these reservations and differs from simultaneous
resident memory.

I then [grew the row arrays by half](evidence/operand-growth.csv) on
both builds. For a constant growth ratio r the sum of previous
capacities divided by the final capacity approaches 1/(r − 1).
A ratio of 1.5 caps this idealized copy cost at two full arrays. On Std
it saved 131.76 MiB in both. On CSLib it added 35.59 MiB to the original
and removed 210.02 MiB from the wider compiler. The combined version
still used 135.43 MiB more than the original. Work charges changed on
CSLib too. Capacity affects which graphs survive, so changing one
allocation policy can change later demand.

### Did inlining explain the reversal?

**It explains most of the additional instructions in the longer
program build on CSLib.** Two reversed blocks per recipe put the
instruction change at −0.570% [−0.572%, −0.568%] with O2 and
+3.851% [+3.848%, +3.853%] with the optimized binaries.
The optimized code outside the compiler changed too.

In [separate instruction profiles](evidence/operand-sites.csv), samples in `eval_new` fell
from 22,642 to 14,221. Samples in `read`, `join` and `slot` together
rose from 5,820 to 15,831. These are instruction locations after
inlining, across 93,585 and 97,191 samples. Some of those calls have
other callers. The smaller function alone gave a misleading signal.

In 1531, keep the new algorithm and explicitly inline operand lookup
and application construction in the hot loop. The [direct 1523 to
1531 comparison](evidence/operand-screens.csv) cut instructions 3.795%
[3.794%, 3.795%]. Both versions produced identical reports and charges.
Against the original 1489, the result was −0.090% [−0.093%, −0.087%]
instructions and −0.61% [−7.33%, +6.60%] CPU. This tests the group of
call sites together. It leaves the storage cost and the effect of
each individual call unresolved. Keep the simpler compiler.

### Which smaller changes would be worth combining?

The [new screens](evidence/operand-screens.csv) have three more
examples where choosing the wrong control would change the decision.

* **Reader.** Scan compact rows in order (1511) or also represent up to
  31 names in the existing 16 bits with a conservative superset (1512).
  The second saved 0.530% [0.517%, 0.544%] of Std instructions and
  0.548% [0.548%, 0.549%] on CSLib at O2. Both CPU intervals cross zero.
  Each competed against the original. The difference between those
  savings cannot isolate the effect of the encoding.
* **Private applications.** Build nested applications in the parent's
  operand buffer (1517). Relative to bypassing the private lookup
  (1514), the change saved 0.530% [0.529%, 0.531%] of CSLib instructions.
  Relative to the original the change was +0.003% [−0.002%, +0.009%].
  It recovered the cost of its prerequisite.
* **Local registers.** Sharing common calls inside longer programs
  (1524) saved 1.735% [1.728%, 1.742%] of Std instructions against the
  original at O2. Against the same compiler without registers it saved
  0.164% [0.159%, 0.168%]. The prerequisite itself reversed at release.
  Neither this nor the reader comparison establishes an Arena gain.

### Did reusing a loaded row make Arena faster?

**The instruction saving repeated. Elapsed time remains unresolved.**
In 1518 the evaluator passes an immutable expression row from shape
inspection to evaluation, keeping the check on which expressions the
worker may see. On Std the instruction saving shrank from 0.885%
[0.874%, 0.896%] at O2 to 0.589% [0.584%, 0.594%] in the release build.
In [two reversed Arena blocks](evidence/operand-arena.csv) it survived
on Mathlib (2.370 ± 0.010 billion) and CSLib (0.825 ± 0.015 billion).

| Change against 1489 | Instructions (billions) | CPU (s) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Longer programs, 1523 | +39.021 ± 0.051 | +3.62 ± 10.92 | −1.15 ± 10.74 | +0.53 ± 4.26 |
| Reuse the row, 1518 | −5.093 ± 0.015 | +6.13 ± 32.10 | +2.31 ± 6.42 | +0.32 ± 1.25 |
| Both, 1529 | +36.086 ± 0.081 | +5.94 ± 35.61 | +2.88 ± 40.28 | +0.04 ± 3.71 |

The first row has its own controls. Compare the last two directly to
price longer programs with row reuse already enabled. They added
41.18 ± 0.07 billion instructions. Longer programs changed work and
capacity charges on eleven exports. Row reuse alone preserved every
charge, but added 85 ± 16 million branch misses and 170 ± 107 million
L2 fills. These counters cannot establish a stall cost.

Mathlib's [task clock](evidence/operand-contributions.csv) rose
1.88 ± 0.93 s. Changing instruction count contributed −1.53 ± 0.09 s,
the shift in the share of work contributed +0.109 ± 0.004 s and the
change in cost per instruction on Mathlib contributed +3.30 ± 1.02 s.
This is the [same accounting split](#what-would-an-instruction-cutoff-have-missed)
used for the substitution win. It locates the extra service on the
same proof. With two blocks it gives little evidence about its cause.

At the control's CPU cost per instruction the row change would save
3.01 ± 0.02 CPU-s, **1.67 ± 0.01% of the remaining CPU gap**. There is
no clear timing or peak benefit to justify the extra evaluation paths.
Keep the existing build. Two pairs give fragile estimates, especially
on this shared host. Revisit passing rows directly if a wider change
can remove a traversal or simplify the existing interface.

### Does uneven core use mean an uneven split of proof work?

In [one Proofiler capture](evidence/operand-trace.csv) of 1518, Kefir
received 174.40, 150.77, 173.60 and 168.57 CPU-s across the four
physical cores, summing their two logical CPUs. The second core supplied
less service both before and during Mathlib's team. But the eight
workers used 36.19–38.68 CPU-s each. The busiest exceeded the average
by **2.9%**. Together they spent **65.92 thread-seconds ready to run**
and 0.013 in other off-CPU states during their lifetimes.

The suite lacked enough runnable threads for 33.81 CPU-s, 27.11 of
them before Mathlib's team. Worker ready time and shortage of runnable
work can occur at different times. They also use different units.
Check the phase before diagnosing an idle core as a queue problem.
These samples cannot tell us which unrelated tasks ran on that core.

The [26,861 worker samples](evidence/operand-service.csv) put 484.50
of 560.27 sampled CPU-s in construction, type derivation or conversion,
counting each stack once. The [earlier capture](#how-far-can-the-new-evaluator-go)
put 481.36 of 558.05 there, despite more even physical core service.
These are two separate traces on different images under different
loads. They point to the same area for the next implementation.

### Could Mathlib alone get us to a minute?

**Even a twofold speedup after its team starts leaves two problems.**
On the [four 1489 control runs](evidence/lookup-arena.csv) Mathlib's
team started at 48.83 ± 1.51 s and had 299.53 ± 2.09 CPU-s left.
Halving *everything after that launch on that proof* still leaves
**33.77 ± 2.24 CPU-s** to remove elsewhere. Even with all eight CPUs
to itself, the team would have to start **7.55 ± 1.41 s earlier**.
Finishing earlier work can also bring the launch forward. The two
requirements overlap.

The [next four controls](evidence/operand-arena.csv) put those requirements
at 34.54 ± 5.43 CPU-s and 7.64 ± 4.61 s. Mathlib finished last in all
ten checks. In the [next eight controls](evidence/graph-carry-arena.csv)
the corresponding requirements were 32.80 ± 3.18 CPU-s and
6.46 ± 1.81 s. Mathlib finished last in all sixteen runs of that set.

Reproduce this example with
`python3 -B scripts/bench/retrospective.py --budget 2`. The archive
and image identify each group. A factor of one reproduces the observed
work with perfect occupancy. For a factor of three the four operand controls
have 16.15 ± 2.35 CPU-s to spare, yet the launch margin is still
uncertain at 1.31 ± 1.44 s late. The limiting factor can change as the
worker gets faster.

For each run, divide the remaining Mathlib task clock by the factor.
Subtract the saved time from total child CPU and divide by eight.
Separately, add the reduced Mathlib time divided by eight to the
observed team start. Take the maximum **before** averaging. Use the
midpoint of the first transition to at least ten Mathlib process
threads. The widest bracket among the latest eight controls was 110 ms rounded up.
These are conditional lower bounds at fixed cost elsewhere. A changed
launch, other last finisher or different SMT throughput calls for a
new measurement. The [earlier trace](#how-far-can-the-new-evaluator-go)
instead speeds up selected operations on every proof.

### Which changes survived the larger proofs?

[Four more tests](evidence/graph-carry-arena.csv) separate work at a
call boundary, publication of input rows and the lifetime of a graph.
Each row compares an optimized image with 1489 in two reversed blocks.
The intervals below are nominal 95% Student intervals on paired
differences. Two pairs give little precision on elapsed time.

| All 278 exports | Instructions (billions) | CPU (s) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Defer a checked result, 1547 | +5.476 ± 0.001 | +2.52 ± 24.91 | −0.87 ± 39.74 | +0.09 ± 0.37 |
| Read applications, binders and constants together, 1542 | −1.024 ± 0.024 | −2.72 ± 64.48 | −0.53 ± 25.80 | +0.21 ± 2.26 |
| Keep the graph within worker headroom, 1549 | −36.433 ± 0.073 | −17.34 ± 62.31 | −4.85 ± 16.29 | +2.31 ± 7.73 |
| [Admit wider variable ranges](#why-did-so-many-application-batches-end-early), 1561 | −4.028 ± 0.085 | +1.37 ± 129.23 | −2.05 ± 55.54 | +0.93 ± 5.00 |

**Demand.** When a checked call produces the type its consumer needs,
can we leave its concrete result unbuilt? On Std the O2 prototype
saved 0.795% [0.786%, 0.804%] of instructions. A control recognized
the same calls and immediately constructed their results. Deferral
itself saved only 0.021% [0.009%, 0.033%] against that control. With
PGO and fat LTO the complete change **added** 0.986% [0.977%, 0.995%]
on Std. We changed the build recipe as a whole. This leaves the role
of any single flag open.

The [CSLib observer](evidence/graph-carry-counts.csv) recorded 907,314
markers and 136,014 requests to force a delayed result. Node index misses
fell by 492,356 out of 74,749,125. A marker can replace a hit, and
forcing can do fresh work. Subtracting forces from markers gives no
count of nodes saved. Two earlier versions failed review before timing.
One could bypass a blocked comparison with a lambda head. The other
could reconstruct a result from a different source. Keep the original
verified operands and test both failure paths before counting savings.

**Reader coverage.** Run
`python3 -B scripts/bench/retrospective.py --transfer std cslib`. In
1542 these proofs together used **0.491 ± 0.005% fewer instructions**.
The other 276 used **0.009 ± 0.004% more**. Choosing Mathlib and CSLib
instead gave −0.257 ± 0.006% on those two and +0.241 ± 0.005% on the
rest. For each block, sum the selected counts in each arm and subtract
them from that arm's total. Calculate the two percentage changes from
their own controls and subtract them within the block. The intervals
use arithmetic means. The groups share the run and scheduler.

On [Std and Con Leche](evidence/graph-carry-records.csv), 91% and 90%
of application records followed another application. Yet only 64% of
Con Leche's application records joined a batch compared with 94% on
Std. The new reader recognized 3,670,229 applications at the start of
a block on Con Leche that it could not publish there. It parsed those
rows again for scalar publication. [Instruction samples](evidence/graph-carry-sites.csv)
in the enclosing reader rose from 10,480 to 12,549. That symbol contains
multiple inlined operations. To isolate the cause, keep the existing
reader and vary which variable ranges it admits.

In one separate [Proofiler capture](evidence/graph-carry-trace.csv),
30.75 of 38.46 CPU-s of runnable shortfall came before Mathlib's team
started. Each physical core supplied 162.65–166.68 CPU-s across its
logical CPUs. The busiest Mathlib worker ran for 38.04 s against a
37.26 s team average. The eight spent 48.34 s ready for a CPU and
0.028 s in other off-CPU states. Their waits overlap. Even perfect
redistribution of all 657.47 CPU-s in this trace would take 82.18 s.

**Retention.** On CSLib, allowing graphs to survive while their projected
growth fit each worker's existing budget avoided nine capacity refusals.
The [observer](evidence/graph-carry-counts.csv) counted 5,426,584 fewer
node index misses. The optimized build saved 4.147% [4.147%, 4.148%]
of instructions. Peak RSS rose 37.7% [18.9%, 59.6%]. Managed peak capacity
increased from 4.32 to 6.97 GB. Each allocation still had to fit. We
changed which data survived to the next declaration.

Two [O2 controls](evidence/graph-carry-screens.csv) tested whether space
for the replacement index explained those savings. Keeping the live
quota and checking growth separately **added** 0.018% [0.018%, 0.019%]
of instructions. Growing eight index partitions separately added 1.405%
[1.398%, 1.411%]. The latter lowered peak RSS by 4.1% [1.3%, 6.8%]
while raising managed peak capacity to 5.41 GB. The budget combines
individual worker peaks. Process RSS measures simultaneous residency. Neither
control recovered the benefit of keeping more live state.

**What set the Mathlib peak?** Keeping the graphs reduced the number
of graph starts from 51 to 17. The [allocation breakdown](evidence/graph-carry-capacity.csv)
reconciles to the byte for each build. The coordinator charge stayed
at 2,377,048,380 bytes. Summing the eight worker peaks added 7.477 GiB,
including 2.750 GiB of row capacity and 2.438 GiB of node index storage.

All eight new peaks occurred as a worker replaced a 128 MiB index
with a 256 MiB one. The eight old tables contributed 1 GiB, up from
64 MiB at the control's peaks. The overlap difference explains only
0.938 GiB of the increase. Each [index](../../src/check/environment/kernel/node_index.rs)
grows at three quarters occupancy. At that point it has 12,582,912
entries. Each [graph row](../../src/check/environment/kernel/dag/heap.rs)
requires an entry before publication, and some bindings also take
entries. At 32 bytes per row, at most 384 MiB of each 512 MiB row
allocation was occupied. So at least 1 GiB of the 4 GiB row capacity
was spare. These bounds apply to the sum of individual peaks. Occupied
slots can still hold dead values.

On CSLib, seven of eight new worker peaks also occurred during index
growth. Here the replacement was 128 MiB. Row and index capacity
together rose by 1,952 MiB across the worker peaks.

Longer retention saved **36.43 ± 0.07 billion instructions** on Arena.
Mathlib and CSLib accounted for 27.46 ± 0.01 and 7.76 ± 0.02 billion,
respectively. The two candidate runs averaged 85.63 ± 7.69 s. Other
host activity was lower by 24.21 ± 73.66 CPU-s. The larger managed
peak repeated exactly. Keep the existing policy while testing which
parts of the graph justify their cost.

### Why did so many application batches end early?

The existing reader stops a batch when either child needs a wider
representation of the free variables it reads. A 32-bit mask represents
a subset of the first 32 variables. A range can represent deeper reads.
Its depth field also records which representation to use. Comparing
the encoded fields as if they were depths can give the wrong parent.
In 1561 I kept the mask operation for two ordinary children. Otherwise
I decoded the depths, checked the structural limit and combined the two
read summaries using the same rule as scalar append.

The [two observer runs per proof](evidence/graph-carry-ranges.csv) show
what that changed. On Con Leche only 7,584 out of 10,157,525 application
rows remained outside a batch, down from 3,677,796. On Std 5,912 out of
8,090,565 remained, down from 465,304. These counts use the existing
application reader in both arms. They isolate the effect on admission.
They cannot assign the entire cost of 1542 to wide ranges.

On Con Leche, process peak RSS rose 6.77% [4.68%, 8.91%] in the first
two pairs. I ran four new pairs to test that warning. They gave +3.10%
[−3.95%, +10.68%] for peak RSS, −1.07% [−1.07%, −1.06%] for instructions
and −1.45% [−5.59%, +2.88%] for elapsed time. The memory risk remains
uncertain. Neither set changed managed storage or charged work.

On Arena the change reduced instructions on all six named proofs.
Elapsed time changed direction between blocks. All verdicts and
charges matched. At the control's cost per
instruction the saving would close 1.34 ± 0.28% of the CPU gap.
Keep the original reader. Reuse this test when a larger change
removes a pass or releases work earlier.

## Next experiments, in order

1. **Extend the evaluator through a complete reduction.** The
   [substitution compiler](#which-substitutions-can-disappear) changed
   work across many different calls. [Passing registers between calls](#would-it-have-been-better-to-predict-no-gain)
   saved just 0.174% of instructions. Follow a demanded application from unfolding
   through its next reduction and comparison. Compile the repeated
   operations on different bindings after a verified-result miss.
   Stop at a data-dependent decision or reuse of an existing value.
   Compare with the same path materializing every intermediate. Count
   all source visits, values built, comparisons and fallback steps through
   the final consumer. Test discarded invalid arguments, changed universe
   instances, sparse captures, blocked conversions and retries. The
   program can describe a derivation. Only checking the original
   premises can establish it.
2. **Protect the last release.** [Four groups](#did-an-earlier-start-make-the-last-result-available-sooner)
   gave workers an early start at a cost in repeated work. A [single
   prefix](evidence/replication-screens.csv) reduced the extra
   instructions from 8.49% [8.49%, 8.50%] to 2.60% [2.60%, 2.61%]
   on Std. Lowering the early team's priority left the elapsed effect
   unresolved. Measure CPU and runnable wait for the reader, the size
   of the last group, time to its dispatch and the [actual last exit](#could-mathlib-alone-get-us-to-a-minute).
   If a faster reader still leaves too much work for the last group,
   change which independent jobs become available first. Preserve
   order of commitment, error positions, charges and failures.
3. **Retain the part of the graph worth rebuilding.** Compare the work
   immediately after an actual discard with the work when the graph
   survives. Identify the dependencies of the first expensive reused
   judgments. Keep a closed prefix only where all referenced rows and
   context still belong to it. Count bytes copied or kept, work saved
   after the boundary and changes to later releases. Replay the
   [original admission decisions](#did-the-smaller-table-cause-the-higher-peak)
   to isolate layout effects before testing the live policy.
4. **Decide on fresh checks.** Give each promising architecture a complete
   run early, even if a small input loses. Reprofile the new bottleneck.
   Confirm the integrated optimized binary against a fixed control with
   separately trained synthetic PGO and fat LTO. Run independent Zen 3
   checks on the appropriate budgets. Publish a speed claim only for the
   workload and build that support it.

Stop selecting cache sizes from aggregate hit rates, selecting a schedule
from first-team utilization or selecting a compiler from one elapsed run.
Use cheap isolated improvements when they enable a larger design or remove
verified costs with little complexity. Spend most implementation time
removing whole classes of evaluator work. In parallel, release the
largest proof sooner. Keep measurement and independent validation
running in the background.

## Audit trail

* **[Replication and streaming](evidence/replication-arena.csv).** Keep
  these 12 runs outside the 566 used to choose the strategy. Each
  executable passed 2,044 differential cases. Discarded one earlier
  streaming block in full after the measurement wrapper reported zero
  on a control rejection. The replacement blocks verified the reports,
  process outcomes, image hashes and input hashes.
* **[Screening tests](evidence/replication-screens.csv).** 74 checks on
  Std and CSLib give 32 contrasts. Each estimate uses two reversed
  blocks at O2 or four blocks at native O3 with synthetic PGO and fat
  LTO. Contrasts within a block share controls. Search by trial and
  control with `python3 -B scripts/bench/retrospective.py --find 1581 std`.
  On the same groups of eight hashes, AVX2 saved 0.736% [0.733%, 0.738%]
  instructions. Against the original layout the whole change added
  1.55% [1.54%, 1.56%] at O2. Keep the full cost of the layout in the
  decision. An earlier attempt to avoid constructing unused operands
  (1576) could repeat work on shared operators. The repair (1583)
  preserves that sharing but still added 0.64% [0.61%, 0.66%] on Std.

* **[Four full comparisons](evidence/graph-carry-arena.csv).** Sixteen
  fresh checks with the same 1489 executable as control, native O3,
  synthetic PGO, fat LTO and automatic proof teams. Three foreground
  jobs and five idle-priority jobs on eight logical CPUs. Reverse the
  order in block two and reserve the host for both arms of a block.
  Control and candidate were separate processes. The gaps between
  blocks include other builds and measurements. All five binaries
  passed 2,044 differential cases. All runs matched all 162 acceptances
  and 116 rejections. Both reader changes matched every charge. Work
  or peak capacity changed on eleven exports with deferred results
  and five with longer retention. Compare only within the same block.
* **[Smaller checks](evidence/graph-carry-screens.csv).** The 76 checks
  give 21 contrasts.
  Use one observation per group, input, block and arm. Contrasts can
  share observations. RSS here is process high-water memory. Arena
  samples aggregate RSS. The O2 and PGO controls share checker source.
  Deferred results at O2 and release differ only in tests.
* **[Observers](evidence/graph-carry-counts.csv).** One separate O2
  run per case and design. For [worker capacity](evidence/graph-carry-capacity.csv),
  A follows 1489 and B follows 1549. Count starts over each worker's
  lifetime. At each worker's maximum charged storage, include replaced
  tables until their charge is released. Add worker peaks to coordinator
  bytes and take the maximum with the previous peak. Work and peak
  matched the corresponding uninstrumented run in all four cases.
* **[Reader diagnostics](evidence/graph-carry-records.csv).** One
  observation per input. Count canonical prefixes separately from
  recognized rows and successful batch publication. A failed visit
  following a success can recur at the start of the next block.
  [Application counts](evidence/graph-carry-ranges.csv) distinguish
  the first row of each successful run from continuations. One
  `instructions:upp` recording per image on Con Leche used a 500,009
  event period. Group samples by the final function name. The
  [separate timeline](evidence/graph-carry-trace.csv) uses the first
  and last running Mathlib workers. Core totals include all exports.
  None of these observer or trace checks enter the paired times.
* **[Operand experiments](evidence/operand-arena.csv).** Ten new full
  checks, with the same optimized 1489 control as the lookup study.
  The first group compared 1523 with 1489 in BA then AB order.
  The second compared reusing the loaded expression row (1518, B)
  and adding longer programs to that change (1529, C) with 1489 (A).
  The orders were ACB then BCA. Both groups ran on the same host and
  alternated access. They shared no observations. There was an
  18-minute wait between the first two runs of the first group while
  other measurements and builds held the machine. Drift between arms
  can affect the timing intervals. Reserve the machine for a complete
  block next time. All four executables passed 2,044 differential
  cases, with 162 accepts and 116 rejects in each full check.
* **[Smaller tests](evidence/operand-screens.csv).** The 78 checks
  give 26 contrasts. Count each group, proof, block and arm once.
  1510 is the O2 build of the same source as 1489. Optimized Std uses
  four blocks. Other tests use two in reverse order. The separate
  [CSLib instruction samples](evidence/operand-sites.csv) used
  `instructions:upp` every 2,000,003 events and group locations by
  final function name. Counts describe one recording per executable.
* **[Demand](evidence/operand-counts.csv) and [capacity](evidence/operand-capacity.csv).**
  One observer run per input and design. For capacity, A is the
  original, B the longer programs. Add the coordinator to the sum of
  individual worker peaks, then take the maximum with the earlier
  peak. This reproduces the reported budget in all four runs. The
  [growth controls](evidence/operand-growth.csv) changed row growth
  only. None of these observations enter timing estimates.
* **[Work by proof](evidence/operand-contributions.csv)** uses the
  same decomposition and units as the earlier lookup comparisons.
  [Trace phases](evidence/operand-trace.csv) are delimited by the
  first and last running Mathlib workers. Core times include all
  concurrent exports. The [worker samples](evidence/operand-service.csv)
  follow the substitution study. A further 0.021 CPU-s of worker time
  had no sample. The two profiling runs are outside the paired checks.
* **[Later comparisons](evidence/lookup-arena.csv).** Fresh control
  1489 at `afebb91`, with the optional graph, native O3, synthetic PGO,
  fat LTO, automatic proof threads, three foreground files and five at
  idle priority. Each build passed 2,044 differential cases. The orders
  were BA then AB for 1491 and AB then BA for 1493, with separate control
  runs. Every run matched all 162 acceptances and 116 rejections. Both
  candidates stayed experimental. The [short tests](evidence/lookup-screens.csv)
  include earlier placement and prefetch trials against 1170. The 1491
  diagnostic had the same source digest as its timed image and separate
  counters. No diagnostic timings entered the comparisons.
* **[Proof contributions](evidence/lookup-contributions.csv).** All
  40 follow-up runs, including the three-arm blocks. For each comparison
  pass `--case mathlib` to `variation.py` with the complete pairs.
  Each row records the two instruction counts, both event totals and
  the three signed contributions for that part of the suite. Task clock
  is in ms. The other event units are individual counts. Sum contributions
  within each block before computing nominal 95% Student intervals.

* **[Substitution and reader tests](evidence/substitution-screens.csv).**
  68 Std and CSLib checks give 22 contrasts. The two optimized groups
  have four blocks each. The other groups use two mirrored O2 blocks.
  The hashes, execution order and comparison arms distinguish shared
  controls from independent repeats. Percentages use paired log ratios.
  The [eight observer checks](evidence/substitution-counts.csv) are separate.
  Version 1477 adds counters to the control. For 1479, adjacent
  applications can omit an index entry, so index admissions no longer
  count all graph rows. The CSLib 1479 observation has no timed counterpart.
* **[Additional full checks](evidence/substitution-arena.csv).**
  Intel native O3, independently trained synthetic PGO, fat LTO, automatic
  proof workers, three foreground and five low-priority files, no internal
  counters. Each executable matched 2,044 differential controls. The first
  attempt to enable system counters stopped before any check and was
  restarted. Two tests originally attributed all code growth to definition
  compilation, including storage for new signatures. The corrected tests
  isolate the reduction and hold the owner fixed. Builds 1486 and 1487
  match the timed code in `34b56d1` and `02ce15c` respectively. Test code
  and a profiling-only counter label changed after timing. Each of the
  sixteen runs checked 278 exports with 162 acceptances and 116
  rejections. The [RSS samples](evidence/substitution-peaks.csv) use the
  same run keys. The first and full Mathlib teams use the first observations
  of at least six and ten threads respectively. Use the midpoints of the
  brackets, including their widths when comparing small changes. In
  the four combined runs the widest bracket was 107 ms.
* **[Proofiler](evidence/substitution-waves.csv).** One separate capture
  per image. The comparison trace 1451B is the earlier binding build
  1438. The timed control was 1464. [Thread rows](evidence/substitution-lanes.csv)
  identify lanes within the trace. [Worker costs](evidence/substitution-service.csv)
  divide each worker's CPU time across its samples, counting the union
  of the three paths once. `own_` counts only the sampled instruction.
  In 1487E, 0.107 CPU-s of worker time had no samples. In 1465B one
  Init worker's unobserved endpoint could add at most 0.005724 CPU-s.
  Use only observed service for that trace and omit its deadline model.

<details>
<summary>Earlier worker budget for the sharing build</summary>

One separate Proofiler capture of the sharing build found 77.67 CPU-s
with too few ready threads. Of these, 37.90 came before the first worker
and 25.17 between CSLib's team and Mathlib's first worker at 31.32 s.
The four physical cores supplied 172.00–174.38 CPU-s each across their
two logical CPUs. Two uncertain exits left at most 0.0021 CPU-s unobserved.
Check the ordered input path before changing worker placement. Repeat
this attribution after a major change to the graph or input pipeline.

**How broad must a rewrite be?** In that 99.26 s capture, Proofiler
recorded 603.21 worker CPU-s. Weight each worker's service by its own
sample fractions. In `eval_new` itself I found 189.39 CPU-s, rising to
351.36 CPU-s with its callees. Even halving the latter leaves **64.66 s**
at full occupancy. Adding the inclusive costs of construction, type
derivation and equality would give 1,040.91 CPU-s, well beyond all
worker time. The same checks often visit all three on one stack.

| Worker CPU-s with a visible caller or current instruction | Before sharing | With sharing |
| --- | ---: | ---: |
| Construction, `::eval_new` | 366.08 | 351.36 |
| Type derivation, `::derive_miss` | 452.60 | 441.70 |
| Comparison, `::equal` | 252.83 | 247.85 |
| At least two of the three | 414.91 | 402.40 |
| Any of the three, counted once | 542.25 | 527.79 |

Halving the union leaves **53.64 s** at full occupancy or **66.27 s**
with the sharing run's gaps. The [Proofiler budget calculation](https://github.com/SaveTheRbtz/kefir-proofiler/blob/de59144/budget.py)
uses `--bound-exits --target 60 --factor 2 --under ::eval_new ::derive_miss ::equal`.
This assumes fixed cost elsewhere and no new overhead. The 43,419 and
42,462 worker samples come from one run per build and depend on visible
callers. Shared stacks locate related work. They cannot establish how
much is redundant. Test a change that eliminates complete traversals
and measure the ordered work in parallel.

</details>

* **[Follow-up screens](evidence/decision-screens.csv).** 96 fresh small
  checks in 12 groups, with 31 distinct candidate images. The 34
  comparisons include direct contrasts within the same group. The two
  optimized candidates 1431 and 1438 have four Std pairs each. The rest
  use two mirrored native O2 blocks. Peak is process high-water RSS.
  In three scratch builds Cargo reused a test executable. I rebuilt
  each crate explicitly, checked the source path and individual tests,
  and verified the timed images against their separate build records.
  Each image passed 2,044 differential controls. The earlier 1453
  failed the new targeted test and has no speed estimate.
* **[Follow-up Arena checks](evidence/decision-arena.csv).** Three
  foreground and five idle jobs on eight logical CPUs, automatic proof
  workers, no internal counters. A is the optional graph at `59b2f06`.
  B changes the reader in 1431 and binding lookup in 1438. Each row
  identifies the timed executable by SHA-256. Memory is the sampled
  combined RSS of concurrent files. Mathlib's launch estimate uses the
  [thread transition](#what-would-a-minute-require) as before.
* **[Trace phases](evidence/decision-phases.csv) and [time budget](evidence/decision-budget.csv).**
  A separate Linux perf capture of 1438B matched all 278 verdicts and
  charges of 1397. One incomplete exit leaves at most 0.00156 CPU-s
  unobserved. The two selections partition the same trace by all worker
  teams or by Mathlib's team alone. Gap measures CPU time outside the
  checker, shortfall the part with too few runnable threads. The budget
  keeps the suite and Mathlib rows from Proofiler with the
  [same union of stacks](#next-experiments-in-order). Suite and team
  service columns are divided by eight. Individual rows use thread time.

The inventory uses saved report completion times in the stated UTC window
and the branch history ending at `2744617`. The Intel runner used eight
logical CPUs, two foreground and six background jobs, automatic proof
workers, native O3, synthetic PGO and fat LTO. Inputs belong to Arena
`0dd088221d2a36ce0479ee4652ca35a09a16cb97`. These checks allow no
precomputed input-specific proof results.

* **[New Arena runs](evidence/retrospective-recheck-arena.csv).** A uses
  the graph through `3388f6c`. 1365B, 1379B and both arms from 1380
  onward use three foreground slots. 1377B and 1397B change the checker.
  1380B changes the worker count on ten exports, affecting their charges.
  1397B changes eleven managed peaks and four work totals. Each run
  returned the same 162 acceptances and 116 rejections as the
  optimized graph control. All events reported 100% coverage.
  `mathlib_start_s` estimates when the process reached eight
  threads, as [above](#what-would-a-minute-require). The longest bracket
  was 107 ms rounded up. Other start times mark process launches. The
  separate command-line replication (1379) omits the 100 ms memory and
  thread sampler. Missing values are blank.
* **[New checks on Std and CSLib](evidence/retrospective-recheck.csv).**
  Each row compares one arm with A in its own group. The order lists
  all arms. Builds use native O2 except in 1377 and 1397, which use
  native O3, synthetic PGO and fat LTO. The peak percentage uses the
  process high-water mark (`ru_maxrss`). The last two columns measure
  changes in the checker's work charge and peak managed bytes.
* **[Follow-up comparisons](evidence/retrospective-later.csv).** Starting
  with the completed 1065 group adds 70 distinct runs in 13 groups and
  14 comparisons, including one shared control in 1162. The five pending
  runs at the original cutoff count here only. The column names and
  intervals follow the first review. Versions 1170 and 1181 test the
  same images in separate blocks. The [broken accounting](#can-a-correct-report-hide-a-lifetime-bug)
  in 1210 invalidates it as a shipping candidate. Only two blocks of
  that planned four-block test ran. Keep those observations for the
  measurement replay. Group 1350 compares the two endpoints directly.
  It includes the effects of several earlier changes.
* **[Full runs](evidence/retrospective-runs.csv).** Of 413 report paths,
  ten reused observations. Five of the 403 distinct runs belonged to
  the pending 1065 comparison at the cutoff. The CSV preserves all 408
  assignments of the 398 remaining observations to 49 completed groups.
  Equal run numbers identify shared evidence. Count a run once for
  elapsed effort. Eight distinct runs in 416 have no PMU. The others
  report 100% minimum event coverage. Host traffic includes other tasks.
* **[Effects](evidence/retrospective-effects.csv).** Compare A with every
  other arm within the same numbered block. The 60 rows share some
  controls. The order column projects execution order onto each pair.
  148E has unequal order counts. 171B and 370B change scheduling on the
  same binary. Percentages are geometric ratios of paired observations
  minus one, multiplied by 100. Bounds use Student intervals in log space.
  Seconds and GiB differences are arithmetic. The three accounting terms
  come from [variation.py](variation.py). `_half95` is the half-width.
  The final `_difference` columns use seconds, billions of events or GiB.
* **[Screens](evidence/retrospective-pilots.csv).** Each of the 640 saved
  PMU reports contributes one row per challenger. Three rows had one
  block, four were cache-only. The 1,534 remaining rows cover 835 ordered
  image pairs. The inventory keeps the actual order, image hash prefixes
  and exceptions. Match on full hashes before shortening them for display.
  Use the first earlier eligible report for each of Init and Std, requiring
  matching relative order across the two. Small and full results are never
  pooled. An absent screen says nothing about speed.
* **[Process samples](evidence/retrospective-graph.csv).** Group 1041
  is the graph comparison. Group 1065 is the follow-up. Separate peak
  RSS at one instant from per-process high-water marks and the managed
  budget. The 52 verified profiling captures comprised 31 full suites,
  16 single inputs and five two-input recordings. They are outside the
  paired timing data. The retained logs include seven of 1,002 pilot
  build logs, two of 99 release logs and 17 of 509 unit test logs with
  error or failure markers. These can include retries. The 770 pilot
  and 51 release differential reports all use the same 2,044 inputs.
  This checks reproducibility on a fixed set. It gives no independent
  estimate of safety on new proofs. Compilation failures, incomplete
  pilots and overwritten scratch work cannot be assigned a speedup.
