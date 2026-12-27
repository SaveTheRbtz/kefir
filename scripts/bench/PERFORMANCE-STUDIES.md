# Kefir performance studies and tool reference

Use the [performance engineering guide](PERFORMANCE.md) to choose the next experiment. The studies below retain the alternative explanations, controls, uncertainty, raw observations and tool settings behind decisions on Kefir.

## What did the direct timing check establish?

**Fewer instructions are confirmed. The elapsed improvement remains
uncertain.** The [metered comparison](evidence/bodies403-blocks.csv)
saved 8.9775 ± 0.0035 billion user instructions and 4.975 ± 4.122
seconds. We then ran the same checkers without perf, Proofiler or
memory polling. This [direct series](evidence/direct418-runs.csv)
compares `a073ddb` (A) and `b9d5a79` (B) on eight Intel logical CPUs.
All 28 passes used three foreground and five background file slots,
automatic proof workers and tuned mimalloc. Each pass matched all
162 accepts, 116 rejections and the original per-arm resource charges.

| Qualified load | A (s) | B (s) | B − A (s) | Checker CPU change (CPU-s) |
|---|---:|---:|---:|---:|
| Idle | 64.16 ± 3.54 | 63.15 ± 2.78 | −1.01 ± 6.32 | −9.90 ± 43.31 |
| One CPU competitor | 70.72 ± 1.33 | 69.72 ± 3.09 | −1.00 ± 1.76 | −7.36 ± 1.43 |

We used two independent [build pairs](evidence/direct418-builds.csv)
and two reversed timing pairs per build and condition. Each arm used
native O3, fat LTO and a new profile trained on the same two generated
inputs. The four merged profiles had four different digests. Each
revision reproduced its earlier executable byte for byte both times.
This experiment found no variation in the final code from retraining
these revisions with this recipe.

For each condition we averaged repeated times within each build, then
estimated 95% Student intervals across the two build pairs, pairing
changes before estimating uncertainty. That leaves one degree of freedom.
All 16 qualified runs finished with Mathlib. The unpinned competitor
received 0.721 to 0.798 CPUs. Unrelated work occupied 0.105 to 0.199
CPUs across both conditions.

**Which measurements counted?** The [preflight log](evidence/direct418-preflight.csv)
records 13 busy windows that launched no checks. Two initial idle
batches passed preflight but exceeded 0.2 unrelated CPUs during checking.
We kept all eight observations for diagnosis. The second batch exceeded
the limit on only one run. We repeated each missed or excluded batch
in full. In execution order the qualified batches were contention 2
(ABBA), idle 1 (ABBA), contention 1 (BAAB) and idle 2 (BAAB).
The [weekly design](README.md#confirm-production-wall-time) crosses
both orders over four build pairs.

### What happened under unplanned load?

Four earlier direct checks used the original binaries on a shared
host. The elapsed effect changed sign when we reversed the order.

| Order | A (s) | B (s) | B − A (s) | Checker CPU change (CPU-s) | Other CPU change (CPU-s) |
|---|---:|---:|---:|---:|---:|
| BA | 103.86 | 121.50 | +17.63 | −3.34 | +142.95 |
| AB | 112.07 | 98.33 | −13.75 | −14.67 | −89.45 |

The candidate used less CPU service in both pairs. Elapsed time changed
by **+1.94 ± 199.37 s** and checker service by −9.00 ± 72.03 CPU-s.
These are paired 95% Student intervals with one degree of freedom.
Other work occupied 2.83 to 3.72 logical CPUs. It could delay the
checker and also accumulate more service during a longer check.
Subtracting it would assume the cause. These observations establish
neither an idle speedup nor the overhead of the profiler. Measuring
that overhead would require varying the wrapper within matched blocks.

## Proof checks and worker schedules

The first study follows a difficult declaration from a checkpoint stack to a controlled change in two checking strategies. The second asks how much of the suite deadline worker scheduling could recover, then holds useful work fixed to test whether each worker's CPU demand changes under load.

### Worked diagnosis of repeated proof checks

In a diagnostic build that retries declarations with increasing private limits, the original Windows GRH export reached a difficult declaration. `force_recipe` appeared in **72 of 75 stacks** for that declaration. Each stack was captured at a geometric step checkpoint or a private step limit. Optimizing that function and avoiding repeated attempts are different decisions consistent with these stacks. So is improving the ordinary checker that runs between private attempts. Each explanation calls for a different denominator.

| Question | Evidence from the same declaration | What the evidence establishes |
| --- | --- | --- |
| How much work did the retry schedule request? | Eleven private declaration attempts returned a step-limit result. The first ten consumed 275,018,636,828 local kernel steps and the eleventh consumed 275,290,528,984. | Earlier attempts contributed 49.98% of these 550,309,165,812 local steps. The cost of finishing the proof was still unknown. |
| Did the longer attempts resume earlier work? | The measured build clears its private graph on retry. Attempts ten and eleven reached step 137,438,958,221 with identical value, application-cell and environment counts and the same native stack. | There is direct evidence for reconstruction at a matched point. The snapshots leave the cost of the operations between them unresolved. |
| Which work delayed completion? | The preceding declaration’s successful private result to the eleventh private failure spanned 3,074.69–3,080.72 elapsed seconds. Both markers precede teardown. Intervening ordinary checks and cleanup lie inside the window. | This range comes from timestamp brackets in one run. Apportioning those seconds requires phase boundaries and CPU-time or wait measurements inside each phase. |

To separate replay from a change in which checker finishes, we varied the two engines' allowances independently in **one Linux diagnostic binary**. A geometric schedule spends one allowance at a time. The paired schedule combines two successive allowances. Every arm starts with the same small trial, the same proof and the same public resource limits. We measured thread CPU across the same declaration, whichever engine finished it. [GRH ledger, source identities and schedule definitions](evidence/grh-retry-prefix.json)

| Private schedule | Ordinary schedule | Engine completing the valid proof | Charged work for the file | CPU ms for the declaration, mean [95% CI] |
| --- | --- | --- | ---: | ---: |
| Geometric | Geometric | Ordinary | 6,098,059 | 31.48 [28.67, 34.28] |
| Geometric | Paired | Ordinary | 5,453,674 | 8.53 [4.20, 12.87] |
| Paired | Geometric | Private | 1,859,029 | 22.94 [21.02, 24.85] |
| Paired | Paired | Private | 1,886,100 | 22.79 [21.45, 24.14] |

With the ordinary allowance paired, switching the private schedule to geometric **saved 14.26 ms** on this declaration (paired 95% CI 10.61–17.91) while increasing the file's charged work. The winning engine changed. Holding the private schedule geometric, the larger ordinary allowance also ended checking earlier, so fewer private attempts ran even though their schedule stayed fixed. Four counterbalanced blocks supply the individual Student intervals. The four false controls rejected at the same record and declaration in all four arms. One false control's charged work rose from 140 million to 228 million under the schedule that used the least CPU on the valid proof. Record which path completed the work and test both outcomes before transferring a scheduling rule to a new workload. The Intel release uses a capped attempt followed by fallback and lacks the Windows diagnostic's doubling schedule. [All 32 Linux observations](evidence/retry-schedules.csv)

**What would transfer from GRH to Arena?** If the time spent *inside* incomplete private attempts explains the Intel gap, those calls must occupy a sizeable fraction of checker CPU across the 278 exports. We timed private declaration checks in `kernel::attempt` on their own threads through cleanup and classified the operation result before cleanup. Each run had **1,466,315 completed operations and 61 unsupported operations**, with zero exhausted step limits. Incomplete attempts used **0.77% [0.11, 1.44]** of checker CPU. Completed attempts used **92.09% [89.12, 95.06]**. These are run-level 95% Student intervals over two clocked runs in reversed clock-on/off pairs. All four runs matched the ordinary checker’s per-export verdict and resource charges. In a separate comparison the counter-only build changed retired instructions by +0.00005% [−0.0084, +0.0085] while its L2 line fills rose 2.65% [1.79, 3.52]. The clock shares describe the measured build. At eight logical CPUs, a minute allows 480 CPU-seconds. Even if every other measured cost vanished, the completed operations alone would have to use 57.86% [55.67, 60.06] less CPU to fit. Look inside those judgments for redundant requests, discarded partial computations and expensive necessary operations. Separate formation checks and ordinary fallback lie outside this clock. Changes to private attempts can also change those costs. [Full-suite and local observations](evidence/private-attempt-service.csv)

### Worked diagnosis of idle proof workers

**What happened when the producer released ready work?** The [proof sharing study](PERFORMANCE-SHARING.md) compares private copies, frozen slices and incremental publication. It measures how much memory disappears when workers borrow the original tables. Holding and releasing the same batches separates the cost of starting earlier from the cost of the publication mechanism.

Mathlib's proof workers first appeared about 49 s into an Intel Arena run of `60d24a8`. A Gantt chart alone admits several explanations. The reader might sleep on file I/O. It might spend the interval checking prerequisites. Some proofs might already be independent while the publication policy keeps them unavailable. A fourth possibility is that starting those proofs early slows the reader enough to delay the final result.

| Rival explanation | Observation or intervention that distinguishes it | Decision if the prediction holds |
| --- | --- | --- |
| Reads block the producer | Attribute the reader's off-CPU intervals to read completion. Check how much elapsed time remains after running and runnable time. | Estimate the recoverable time before changing I/O. |
| Required work has yet to finish | Mark the first point at which each proof's inputs and authority are complete. Compare that point with publication and worker start. | Investigate the work establishing readiness or the dependencies that require it. |
| Publication holds ready work | For the same legally complete prefix, release or hold it at a controlled boundary. Predict earlier worker service and a shorter final join. | Evaluate the publication rule with the ordinary full-suite endpoint. |
| Earlier work competes with the producer | In the same intervention, measure producer CPU service, runnable delay, controller bytes and the new finish. | Reconsider the overlap if useful work starts earlier but the new critical path grows. |

In a 47.343 s window before worker creation, Linux charged 42.362 s running and 4.496 s runnable to the reader. Only 0.484 s remained for sleep and accounting residual. This single observation rules out blocking reads as the dominant cost of that window. On-CPU time includes memory stalls. The records still permit both required computation and delayed publication. The next discriminating measurement is the first *legally ready* proof versus its actual release. It would be premature to select a queue or an I/O API from this trace. The figures are cumulative scheduler deltas between two polls in one run, with roughly 0.5 s resolution on the phase boundaries. [Linux scheduler statistics](https://docs.kernel.org/scheduler/sched-stats.html) · [Gregg's thread state analysis](https://www.brendangregg.com/tsamethod.html)

Check whether a proposed explanation can cover the size of the problem. In that run the last observed per-thread totals for Mathlib alone sum to at least 645.36 CPU-seconds. Eight logical CPUs supply at most 480 CPU-seconds in a minute. At unchanged service demand even immediate perfect scheduling would take at least 80.67 s for that one export. Reaching 60 s requires reducing its measured service demand by at least 25.6% or changing the conditions that produced it, with time also needed for the other 277 checks. Frequency, SMT interference, locality and redundant work can all change service demand. This is a conditional bound from one trace. It identifies what an ambitious design must explain. [MIT work and span analysis](https://ocw.mit.edu/courses/6-172-performance-engineering-of-software-systems-fall-2018/543e419bff1ed05b1a649115c24c44b3_MIT6_172F18_lec7.pdf)

An idle worker in one export can coincide with another export running on the same CPU. Test the scheduling explanation over the entire timed suite. Let `C` be the checkers' combined user and kernel CPU-seconds, `T` the suite elapsed time and `P` the available logical CPUs. At unchanged CPU demand, eliminating every idle slot recovers at most `T − C/P` seconds. A target of `G` seconds allows at most `P × G` CPU-seconds. This also works during overlap because each interval of checker CPU service is counted once.

Three unprofiled, fresh, 278-export runs on Intel averaged **163.31 s** (95% CI 160.94–165.68). The pool averaged 2.17 live checker processes (2.12–2.21). Their threads consumed 1,214.49 CPU-seconds (1,203.37–1,225.62), occupying **7.44 of 8 logical CPUs** (7.33–7.54). Filling every idle slot at that demand could recover at most **11.50 s** (9.25–13.75), or 11.13% (9.16–13.09%) of the gap to a minute. Hitting the target requires **60.48% less checker CPU service** (60.12–60.84%). Each interval is a two-sided Student estimate over three run-level values. Each run matched the 162 expected accepts and 116 expected rejects. [Fresh suite and local CPU measurements](evidence/arena-cpu-service.csv)

Three later ordinary runs on the native executable used for the resource and independent-checker comparisons (`69071691e8bc`) finished in **169.69, 169.40 and 169.45 s**. They matched all 278 outcomes and all per-export charges observed in the PMU reference for that executable. The 95% interval for mean elapsed time was 169.13–169.90 s. The older cohort used a different executable (`5015db620431`) in another time window. Neither cohort alone estimates the effect of changing executables. The conclusion about scheduling held in both. In the later series the minute target requires 61.10% [60.93, 61.26] less CPU service, even with every slot occupied. [Ordinary confirmation and input verification](evidence/ordinary-confirmation.csv)

Also test whether the proposed change reaches enough inputs. In two complete diagnostic runs, the 277 exports other than Mathlib consumed 535.0 and 540.4 CPU-seconds in completed private checks. Even granting Mathlib and every other operation for free, those checks alone would need 67.2 elapsed seconds [62.9, 71.5] on eight logical CPUs at unchanged service. A method discovered on Mathlib needs a mechanism that also reaches the other libraries. [Per-workload CPU observations](evidence/arena-completed-service-by-workload.csv)

This changes which questions deserve a long benchmark. Scheduling could still save CPU service by reducing spinning, repeated work or interference. Predict which cost will fall and by how much. For proof checking, two rival explanations for high service are repeated requests for equivalent judgments and expensive work on genuinely distinct judgments. Sample the operations responsible for CPU time, identify which requests could legally share a result in the same context, and estimate the service each explanation can account for. Counts of repeated requests alone give the same weight to cheap and expensive proofs.

Test the assumption of fixed service directly. On Intel we ran the same eight fresh, single-worker Mathlib-prefix checks at widths 1, 2, 4 and 8. Input, binary, public reports and proof charges matched. From width 1 to 8, batch time fell **74.59% [72.59, 76.44]**, while CPU seconds per check rose **89.57% [75.00, 105.36]**. The instruction change was within ±0.005%, L2 fills per check rose 24.55% [22.78, 26.34], and the ratio of core to reference cycles fell 23.88% [18.09, 29.27]. The second input, Arena's `perf/grind-ring-5`, also finished sooner and used more CPU per check. These intervals use four counterbalanced blocks with no pinning. The intervention establishes that overlap changes service on these inputs. To separate cache interference, frequency changes and shared execution resources, vary the competing work at the same width. Predict which measure should move in each case. The production suite mixes exports and shares some state within proof teams. [All 32 width measurements](evidence/fixed-work-width.csv) · [Xu et al. on isolating interference with competing workloads](https://arxiv.org/abs/2303.15763)

### Give the rival explanation its strongest test

Could the extra CPU time at width eight come entirely from a slower clock? Fixed cycles per instruction (CPI) is one possibility. Even a fixed wait in nanoseconds costs a different number of cycles when the clock changes. Allow both. Let `F` be user core cycles divided by user reference cycles, `c` the on-core cycles per instruction and `w` the exposed wait per instruction in reference cycles. If only the clock changes, `CPI = c + w × F` with fixed nonnegative `c` and `w`. So the new/old CPI ratio must lie between 1 and the new/old ratio of `F`. This simple model assumes stable instruction mix and overlap. [Choi et al. on separating on-chip and external work](https://www.cs.york.ac.uk/rts/docs/SIGDA-Compendium-1994-2004/papers/2004/islped04/pdffiles/p174.pdf)

In **each** of four blocks per input, `F` fell and CPI rose. On Mathlib the paired CPI change was **+44.24% [39.26, 49.41]** and on grind **+49.74% [33.79, 67.59]**. The clock model misses even the direction. This is a retrospective check on the same counts. CPI and `F` share the cycles counter. To distinguish changes in memory demand from competition for execution resources, keep the number of competitors fixed and vary what they do. [Per-run counts](evidence/fixed-work-width.csv) · [Bubble-Up on pressure and sensitivity](https://www.cs.virginia.edu/~skadron/Papers/mars_micro2011.pdf)

### Verify the load a controlled experiment delivers

We checked `perf/grind-ring-5` with one proof worker on the i5-10210U. Six blocks covered every order of three conditions, once each. The checker ran alone or alongside seven identical readers, each using 16 KiB (half the L1 data cache) or 16 MiB (the next power of two above twice the 6 MiB shared cache). Each reader warmed a private array, then repeatedly loaded one volatile 64-bit word per 64-byte line in ascending order, wrapping with a mask. All seven signalled readiness before timing. The OS placed the processes on the eight available logical CPUs.

The primary comparison changed only the array size supplied to the readers. The fixed-CPI prediction failed in all six blocks, as did the broader fixed-wait model above. Results below compare large with small arrays using paired log ratios and two-sided 95% Student intervals. The means in physical units are arithmetic.

| Measure | Small | Large | Paired change |
| --- | ---: | ---: | ---: |
| Controller reads, all clients (MiB/s) | 3,583 | 17,760 | +428% [264, 666] |
| Logical CPUs used by the seven readers | 6.43 | 5.58 | −12.9% [−24.7, +0.8] |
| Checker user instructions (million) | 1,601.95 | 1,602.02 | +0.004% [−0.017, +0.026] |
| Checker core cycles per reference cycle | 1.370 | 0.592 | −58.6% [−70.3, −42.2] |
| Checker user cycles per instruction | 1.296 | 2.112 | **+62.6% [47.8, 78.8]** |
| Checker demand reads served by local DRAM (million) | 2.68 | 5.30 | +99.0% [79.7, 120.2] |
| Checker cycles stalled with an L3 miss per instruction | 0.259 | 0.699 | +164% [116, 223] |
| Profiled elapsed time (s) | 0.812 | 3.954 | +377% [265, 522] |

Equal process counts still delivered different CPU service. The result establishes sensitivity to this competing workload. Changing the footprint also changed frequency, cache residency, scheduling and competition between hardware threads. To claim bandwidth saturation in an ordinary run, vary intensity at fixed footprint and read/write mix. Locate the application's traffic and latency on the resulting curve. Then reduce bytes inside an actual check and test the predicted effect on the finish. [Mess measurements and implementation](https://github.com/bsc-mem/Mess) · [Latency and throughput limits](https://travisdowns.github.io/blog/2019/06/11/speed-limits.html)

The first six-event collection missed the 95% coverage floor before completing a block. We split it into two fresh executions per condition, reversing their order in alternate blocks. Both counted user instructions. The primary pass counted cycles, reference cycles and local DRAM demand reads. The other counted L2 fills and `cycle_activity.stalls_l3_miss`. Each ratio uses its own pass. Reader CPU comes from process tick deltas around the primary pass. All 36 executions had 100% reported counter coverage and identical accepted reports, work and capacity. The checker and input hashes match the grind rows in the width study. [Paired observations](evidence/competing-reads.csv) · [Input and binary identities](evidence/fixed-work-width.csv) · [Intel event definitions](https://cdrdv2-public.intel.com/671378/335279-performance-monitoring-events-guide.pdf)

## Specify the experiment

1. **Define the work.** Use the original input bytes, a fresh checker process per export, the ordinary CLI, the same resource contract and the public expected results. Check the status, diagnostics and first failing declaration. Record any change in charged work or peak managed capacity. Check input hashes. The runner times report comparison and records the subsequent hash-verification time separately. A fresh process can read from the OS page cache. Record the cache state and run order.
2. **Draw the boundary around precomputation.** Compiler work, synthetic PGO training and tables derived solely from checker rules can be reused. Parsing a measured export, indexing its declarations, normalizing its terms or saving a previous proof result belongs inside its fresh check. A common prefix across exports is still input. Keep compilation, fixture generation, input verification and checking times identifiable.
3. **Identify the run.** Save the parent and candidate source inventories, executable SHA-256, compiler and LLVM versions, target features, allocator version and configuration, input hashes, resource profile, available CPUs, worker policy and PMU event coverage. On Windows also record the OS build, binary type and the original export path on D:. Keep the exact commands and run order with the raw receipts. Two executables built from the same Rust files can use different machine instructions.
4. **Name a falsifiable prediction.** For example, publishing fully validated source prefixes during reading should let proof workers complete more declarations by end of input. It should reduce the final join time after allowing for extra copying and memory traffic. Measure all three quantities as well as suite wall time. An alternative explanation is that extra readers and provers compete for memory bandwidth.

Start with the production-sized job. Use a small fixture to isolate the mechanism once the data identify it. Test a true claim and a nearby false claim, a real export that exercises the path, the full suite and an independent workload. Retain enough raw observations to diagnose a reversal between those levels. [Ousterhout, *Always Measure One Level Deeper*](https://web.stanford.edu/~ouster/cgi-bin/papers/measureDeeper.pdf) · [Meta's BrowserLab regression experiments](https://engineering.fb.com/2016/08/31/web/browserlab-automated-regression-detection-for-the-web/)

### Test what the workload actually varies

The two `magma-list-pair` descriptions in Arena revision `0dd08822` name a linear list lookup. In both pinned exports the body of `countermodel.op` constructs a finite value from `(0 * x.val + 0 * y.val) % n` and a proof that the result is in range. Following the expression IDs from the declaration to its operands establishes which operation Kefir received. The five-variable certificate at domain 7 and the four-variable certificate at domain 21 also use different equations. Their nominal assignment counts are 16,807 and 194,481. Comparing their timings varies the domain, arity and equation together. [Seven-element Arena case](https://github.com/leanprover/lean-kernel-arena/blob/0dd088221d2a36ce0479ee4652ca35a09a16cb97/tests/perf/magma-list-pair-n7.yaml) · [Twenty-one-element case](https://github.com/leanprover/lean-kernel-arena/blob/0dd088221d2a36ce0479ee4652ca35a09a16cb97/tests/perf/magma-list-pair-n21.yaml)

Across two complete fresh Arena runs, these cases together retired **0.8067% of suite instructions** (95% CI 0.8065–0.8070%). Even eliminating both would leave over 99% of the measured instructions. Their size makes them affordable places to distinguish explanations. A change motivated by either proof needs evidence of the same opportunity in other libraries to explain a large suite-wide gain. [Full-suite observations](evidence/magma-arena-scope.csv)

Two explanations for the expensive final certificate suggest different work. Recomputing the operation could dominate, or checking the assignments could remain expensive even with a cheap operation. For each equation we varied the domain and replaced the arithmetic body with a typed function that returns zero. Both functions give the same finite answer for every input. Both bodies and a first-projection control occur in every matched file. One expression ID chooses which body defines the operation. Returning the first operand makes the certificate false. Omitting just the final declaration measures the cost of preparing the corresponding prefix. [Generator for the matched exports](magma_controls.py)

For a scaling prediction, let `I(n)` be full retired instructions minus instructions for the matching prefix. Within each equation and operation, predict `I(n) = c × n^arity` using the geometric mean of the per-assignment costs at domains 4, 6 and 8. Freeze the prediction before examining domains 10 and 12. Require both predictions to come within 20% of observation. This tolerance is a decision criterion. Sampling uncertainty comes from four separate blocks with the run order reversed within each pair of blocks. A fit predicts how work grows in that range. The equation supplies the number of possible assignments. Counting reductions Kefir actually performs would also have to account for sharing and early exits. [Goldsmith et al. on empirical computational complexity](https://theory.stanford.edu/~aiken/publications/papers/fse07.pdf) · [Copik et al. on choosing performance-relevant parameters](https://arxiv.org/abs/2012.15592)

The eight held-out predictions overestimated the observed instruction counts by **2.43% to 9.94%**. All eight passed the 20% criterion with simultaneous 95% intervals. We used four log prediction errors for each case and a Bonferroni adjustment across the eight cases (Student critical value 6.895, three degrees of freedom). The largest error was +9.94% [+9.82, +10.06], for arithmetic on the four-variable equation at domain 12. Both presentations therefore followed the predicted scaling over these sizes. [Individual runs, positions and input hashes](evidence/magma-presentation.csv)

At the original domains, the competing explanation predicted that replacing the arithmetic would remove more than half of the extra instructions above setup. Here each pair uses the *same equation and domain*.

| Domain and variables | Final check above setup, arithmetic → constant zero (billion instructions) | Paired instruction change, 95% CI | Ordinary whole-file elapsed change, 95% CI |
| --- | ---: | ---: | ---: |
| 7, five variables | 1.105 → 1.088 | −1.50% [−1.52, −1.48] | −0.91% [−4.59, +2.92] |
| 21, four variables | 13.542 → 13.308 | −1.72% [−1.74, −1.71] | −2.19% [−3.71, −0.64] |

The body change recovered much less than half in both cases. Compared with the untouched exports, constructing the matched arithmetic controls changed whole-file instructions by −0.248% [−0.277, −0.218] at domain 7 and −0.002% [−0.010, +0.006] at domain 21. Kefir and an independent Gruszka check accepted all 26 distinct complete true inputs and rejected all 12 first-projection controls. The CSV contains four fresh PMU blocks of 50 cells, 24 separate ordinary timings and the 12 negative controls. The final 74 PMU observations used groups of up to ten successive runs per machine reservation, preserving the planned order and every earlier observation. [Measurements and independent verdicts](evidence/magma-presentation.csv) · [Independent checker and packer identities](evidence/native-checker-costs.csv)

Which claim does the intervention establish? Replacing the operation changes the proof term, the arguments the checker may force, and the intermediate results it can share. Its measured effect includes all those consequences. Attributing that difference to arithmetic itself would require counting the reductions actually demanded and intervening on their implementation while keeping the proof fixed. This distinction also applies to a cache improvement that changes worker scheduling. An experiment can identify the total effect of enabling the cache while its effect through synchronization remains open. [Imai, Keele and Tingley on identifying mechanisms](https://dtingley.scholars.harvard.edu/sites/g/files/omnuum8551/files/dtingley/files/pm-mediation.pdf)

Ask where corroborating observations came from. A dashboard and a benchmark manifest can repeat one author's description. The decoded term, a checker that accepts an alternative implementation of the same operation, and a checker that rejects a deliberately false certificate supply different evidence. To audit a workload collection, draw cases before inspecting their timings and trace their advertised operations into the pinned inputs. Count mismatches in that sample. These two selected cases establish a specific discrepancy and give no estimate of its prevalence.

## Find what determines the finish

Three views answer different questions. A CPU profile attributes running time to code. A Gantt chart shows when work could overlap and which jobs actually finished last. A dependency graph explains which of those intervals could move earlier. On Linux capture wakeups and context switches and associate PID, TID and phase with an export. On Windows use ETW CPU sampling for stacks and context-switch/ready events for scheduling. Record source publication, proof ready/start/finish, queue empty, blocking reason and worker join at phase boundaries. Use monotonic timestamps within a host. [Gregg's flame graphs](https://www.brendangregg.com/flamegraphs.html) · [Perfetto scheduling traces](https://perfetto.dev/docs/data-sources/cpu-scheduling) · [Windows CPU analysis](https://learn.microsoft.com/en-us/windows-hardware/test/wpt/cpu-analysis)

Walk backwards from a verified report. At a wait, find the event that satisfied it, identify who produced that event, then follow that producer. Distinguish the thread that issued a wakeup from the operation that made the proof ready. A queue can already contain a runnable job when an unrelated wakeup occurs. Use a stable job ID across submit, dequeue, retry and completion. Mark an edge as unknown when a trace loses an event. Test the proposed chain on a second trace where the same result finishes sooner. [CRISP on tracing contributing paths](https://sites.engineering.ucsb.edu/~sherwood/pubs/ATC-22-CRISP.pdf) · [Comparing request flows](https://raja.cs.tufts.edu/assets/pdf/sambasivan2011vw_paper.pdf)

At the final join let `E₁` and `E₂` be the latest and second-latest returns, and `B₁` the start of the last finisher. With fixed starts and other jobs, reducing its duration by `d` saves `min(d, E₁ − max(B₁, E₂))`. The runner reports this upper limit as `last_checker_alone_seconds`. For shared code, recompute the maximum over **all** affected and unaffected paths. For a queue, changing a completion can also change who takes the next job. Replay that decision or rerun the queue. [Parallel performance metrics](https://www.cs.umd.edu/~hollings/papers/sc92.pdf) · [TaskProf](https://arxiv.org/abs/1705.01522)

This Gantt chart is from one complete candidate run recorded with commit `b3fc123`. It shows four of the 278 checks. One column is about five seconds. The numbers at right are the measured start and finish in seconds.

```text
                      0         50        100       150       200
mathlib               |=======================================    0.0–199.5
cslib                 |===========                                0.0–57.7
navier-stokes-euler   |           =============                  57.7–121.6
perf/magma-list-pair  | ========================================= 4.9–208.3
```

The last row is `perf/magma-list-pair-n21`. In the second run `perf/grind-ring-5` finished last. Mathlib, CSLib and Navier–Stokes–Euler together accounted for 78.4% of retired user instructions in the candidate pair. Improving Mathlib alone can leave another export on the critical path. Conversely, reducing its CPU or memory demand may free resources for those exports. Preserve concurrent starts and finishes when evaluating either prediction.

The pair averaged 208.38 s and 1.837 trillion user instructions. At this work count the 60 s budget requires 30.6 billion instructions per second across the machine, versus the observed 8.82 billion. This ratio gives the scale of the required change. The actual budget can also be met by eliminating instructions or increasing useful overlap. In a separate isolated Mathlib profile, reader samples spanned 45.76 s before the proof team appeared, in a 128.53 s run. That single trace locates a possible serial interval. A before/after suite measures what removing it buys.

The original Windows Navier–Stokes supplies a second observation. Across four runs, 15.41 s (95% CI 15.28–15.54) elapsed before the proof team appeared. The checker used 1.11 of 24 logical CPUs in that interval (1.03–1.19), 22.40 during the middle (22.36–22.44) and 16.67 during the drain (16.42–16.92). The first interval accounted for 82.56% (82.27–82.84%) of unused checker CPU capacity across all phases. Sampled phase boundaries have about one sampling interval of additional uncertainty. Earlier publication is a higher-leverage experiment here than further balancing during the middle. Its wall-time effect depends on whether those earlier proofs compete with the reader.

Start with a lower bound from total work divided by attainable processing capacity and another from the longest dependency chain. Model a proposed speedup with the fraction of the measured endpoint it can affect. For a sequential fraction `f` improved by `r`, the estimated speedup is `1 / (1 - f + f/r)`. For overlapping work, recalculate the finish times and check where the critical path moves. Causal profiling can prioritize candidate sites by estimating the effect of accelerating them. Validate the prediction with a real change. [Cilkprof work/span analysis](https://people.csail.mit.edu/bradley/papers/SchardlKuLe15.pdf) · [Coz causal profiling](https://arxiv.org/abs/1608.03676) · [Critical-path-aware optimization research](https://arxiv.org/abs/2609.17179)

## Diagnose the limiting resource

Use the USE method on each relevant resource. Ask how busy it was, what waited for it, and what errors or retries it incurred. At the workload level, use rate, errors and duration for exports, declarations and proof phases. An expected rejection is a successful check. Record a wrong verdict, a timeout, a resource decline and an internal retry separately. [Gregg's USE method](https://www.brendangregg.com/usemethod.html) · [RED instrumentation](https://grafana.com/blog/the-red-method-how-to-instrument-your-services/)

| Observation | Discriminating measurement | Candidate experiment |
| --- | --- | --- |
| Cores idle during reading | Timeline of committed source, ready proofs, bytes read, faults and I/O wait | Publish immutable prefixes earlier, check dependent work as it becomes ready, measure bytes copied per publication |
| Some workers finish early | Per-worker useful CPU seconds, runnable and blocked spans, cost of the final ranges, queue depth and steal attempts | Compare static ranges, owner push and idle-worker batch stealing at equal worker count |
| Many cycles in the kernel or scheduler | Context switches, runnable delay, futex wait/wake stacks, spinning CPU stacks | Localize ownership, publish at a coarser boundary, repeat off-CPU and on-CPU measurements |
| Many load stalls | Dependent-load stacks, cache-level misses, outstanding requests, controller GiB/s versus a measured sustainable rate | Reduce pointer traversals for latency, bytes per proof for bandwidth, or overlap independent loads |
| Stores scale poorly | Contested cache-line addresses, participating writers and field offsets | Move write-mostly state to a worker or separate independent hot fields, compare transfers and wall time |
| Memory or disk pressure | Simultaneous resident footprint, faults, reclaim stalls, allocator committed bytes, I/O queue and bytes | Shorten allocation lifetimes, remove copies or overlap useful compute with I/O |

Linux PSI reports time lost to contention. Scheduler traces distinguish runnable delay from sleeping. Off-CPU stacks help explain sleeping and their wakers. A high hit rate can coexist with large cache traffic, and a fully occupied CPU can spend most of its time spinning or repeating failed work. Count accomplished proof work alongside busy time. [Linux pressure stall information](https://docs.kernel.org/accounting/psi.html) · [Off-CPU analysis](https://www.brendangregg.com/offcpuanalysis.html) · [Linux false-sharing guide](https://docs.kernel.org/kernel-hacking/false-sharing.html)

For a matched phase, start with user instructions per required result, user cycles per instruction and user cycles per running second. Multiply the first two and divide by the third to recover user CPU seconds per result. Reconcile this with an independent CPU clock and account for kernel service and waits separately. A constant fraction of stalled slots can accompany twice as many instructions. A larger percentage in one stack can simply reflect time removed elsewhere. Compare absolute cost per result, then split it into calls per result and cost per call within the same input classes. A class that vanishes or appears needs its own total. [Wang et al. on limits of top-down attribution, preprint](https://arxiv.org/abs/2610.21387) · [Strobelight on sampling weights and symbolization](https://engineering.fb.com/2025/01/21/production-engineering/strobelight-a-profiling-service-built-on-open-source-technology/)

On Intel, apply Top-Down Microarchitecture Analysis to the hot phase. Split pipeline slots into retiring, bad speculation, frontend bound and backend bound. Descend into the dominant category, such as instruction delivery, branch recovery, core execution or the memory hierarchy. Resolve the costly loads or branches to the shipped machine code. Record the CPU model, event encoding, user/kernel scope, enabled/running coverage and sampling limitations. Use a small simultaneous event group, then a second pass for other events. On Zen 3 use the supported AMD counters and instruction-based sampling (IBS) where available. ETW provides an independent timeline even when a PMU metric is unavailable. [Intel top-down cookbook](https://www.intel.com/content/www/us/en/docs/vtune-profiler/cookbook/2023-1/top-down-microarchitecture-analysis-method.html) · [Intel model-specific events](https://github.com/intel/perfmon) · [AMD uProf profile types](https://docs.amd.com/r/en-US/57368-uProf-user-guide/Profile-Types)

Distinguish event counts, bytes and rates. L2 fills and writebacks measure line traffic at that level. Use the documented line size and event semantics to convert to bytes. The runner's Intel memory-controller read/write events report MiB directly. Divide those totals by elapsed time and 1,024 for GiB/s. They include other socket users. Record per-process instructions, simultaneous high-water RSS and checker-charged capacity independently. For a bandwidth hypothesis, estimate operations per transferred byte and compare the implied rate with the machine's sustainable bandwidth for a similar access pattern. [Roofline model](https://www2.eecs.berkeley.edu/Pubs/TechRpts/2008/EECS-2008-134.html) · [Linux perf stat](https://man7.org/linux/man-pages/man1/perf-stat.1.html)

For a shared hardware counter, measure an adjacent window without the checker and identify other clients where the PMU permits. With the ordinary Intel Init check, the paired controller read rate rose by 8,068 MiB/s [6,128, 10,009] and the write rate by 2,947 MiB/s [2,220, 3,674]. CPU-client requests rose in the same windows. The graphics and I/O client differences included zero. These four pairs describe traffic on this host. A claim about saturation also needs its sustainable rate and the throughput response to changing the demand. [Raw controller totals, durations and host CPU ticks](evidence/controller-clients.csv)

### Which cost does a cache line explain?

Suppose a lookup dominates the last-level cache miss profile. Is the table making too many requests, are the requests dependent, or is the program doing too many lookups? Shorter keys, independent probes and eliminating lookups are different projects. First check **what fraction of which event** led us to that table. Then predict how much of it the proposed edit could remove. [Microarchitectural sensitivity analysis](https://arxiv.org/abs/2412.13207) · [Memory traffic](https://abseil.io/fast/62) · [Dependencies and throughput](https://abseil.io/fast/83)

Two profiles of all 278 exports on Intel gave these shares of samples in the checker executable. Each address contributes to at most one row, using its innermost Kefir source location. The intervals describe variation between the two whole runs. They cannot measure systematic error in the event or source attribution.

| Lookup site | Retired instructions | Cycle samples | Retired loads missing L2 | Retired loads missing L3 |
| --- | ---: | ---: | ---: | ---: |
| Evaluation slot | 1.14% [1.12, 1.16] | 7.56% [7.20, 7.91] | 11.59% [9.73, 13.46] | 20.31% [19.96, 20.67] |
| Direct-mapped cache slot | 0.97% [0.86, 1.08] | 7.32% [6.14, 8.49] | 11.61% [7.82, 15.39] | 19.67% [19.26, 20.08] |
| Graph index slot | 0.40% [0.16, 0.65] | 3.63% [3.48, 3.79] | 5.95% [5.66, 6.24] | 9.40% [8.99, 9.80] |
| Inference cache | 0.61% [0.38, 0.83] | 3.45% [3.38, 3.53] | 4.64% [2.22, 7.06] | 6.25% [5.98, 6.53] |
| Union | 3.13% [2.79, 3.47] | 21.96% [21.06, 22.85] | 33.79% [30.27, 37.31] | 55.63% [55.45, 55.82] |

These four sites are good places to look for avoidable memory requests. The rows do **not** assign elapsed seconds to individual misses. A load can cross two lines, a second load can use a request already in flight, and a long wait can coincide with useful work. A cycle sample near the load cannot distinguish these cases. The table also pools several caches that share one generic implementation. Follow the inline chain to the caller before proposing a change to any one cache.

**Predict the scale before comparing builds.** A 20-byte slot starting at a uniformly distributed four-byte offset in a 64-byte line crosses the boundary at four of sixteen positions. Reading every word of an isolated cold slot would need 1.25 lines on average. A one-line layout could eliminate one fifth of those references. If the loads missing L3 at the evaluation slot scaled with those references, the whole checker's count would fall by roughly four percent. Short-circuiting on a vacancy, neighboring probes and reuse all weaken that translation. Test the count, the traffic at another level, CPU service and the finish separately.

**Price the supporting change.** The original table starts at one hashed slot and walks forward. To keep three full slots in a line, we first changed the home and search order to groups of three. The control stores each group in 60 consecutive bytes. The candidate aligns the same group to 64 bytes. A third variant tests all three lanes together. Each group holds three 16-byte keys and three four-byte answers. Five aligned groups cost exactly as much as sixteen old slots. All variants keep the original growth thresholds and compare full keys. The comparison between groups isolates the combined effects of padding, alignment and address calculation, including the cost of the larger footprint. Comparing the aligned table with the original also includes the cost of grouping. [Vectorized hash tables and experiments](https://github.com/hpides/vectorized-hash-tables)

**Which comparison should guide the next design?** In four order-balanced blocks per library the aligned layout reduced the number of retired loads missing L3 on both inputs relative to the packed groups. A comparison with the original table tells a different story about the size of that benefit.

| Change | Retired loads missing L3 | Demand data reads from local DRAM | L2 fills | User instructions |
| --- | ---: | ---: | ---: | ---: |
| Init, packed groups → aligned | −9.45% [−9.68, −9.22] | −11.53% [−12.05, −11.00] | +3.14% [+2.50, +3.79] | +0.11% [+0.106, +0.112] |
| Init, original → aligned | −0.92% [−3.24, +1.45] | −3.23% [−3.49, −2.97] | +3.22% [+2.83, +3.61] | +0.69% [+0.69, +0.70] |
| Std, packed groups → aligned | −9.51% [−10.28, −8.72] | −11.09% [−12.77, −9.38] | +2.87% [+1.38, +4.39] | +0.08% [+0.07, +0.08] |
| Std, original → aligned | −1.77% [−2.31, −1.23] | −3.07% [−4.09, −2.04] | +3.89% [+2.72, +5.06] | +0.78% [+0.78, +0.79] |
| All 278, original → aligned | −1.97% [−6.27, +2.52] | −3.32% [−3.89, −2.75] | +3.96% [+3.44, +4.49] | +0.94% [+0.94, +0.95] |

Most of the local saving recovered the cost of introducing groups. On Std, the packed groups alone **added** 8.55% [7.97, 9.13] to the original retired load miss count. On the full suite, the two pairs counting retired loads missing L3 allow both the four-percent forecast and zero. Demand reads came down more clearly. Counting a different event cannot resolve the forecast.

**Did the complete design pay off?** Across all four full pairs under counters, elapsed time went from 149.78 to 153.35 s, +2.38% [+0.19, +4.62]. Child CPU service rose 1.64% [1.29, 1.99]. Every verdict, work count and peak charge matched. The socket read rate fell 2.31% [0.60, 3.99], while total socket reads changed by +0.02% [−1.82, +1.89]. Almost the entire fall in the measured rate follows from taking longer. We kept the original layout. The results leave open how much of the added service came from instructions, L2 traffic or another cost.

**Can we get the saving without paying for groups?** A [second experiment](evidence/lookup-tails.csv) preserved the original probe order. Three key words and the result fit in a 16-byte row. Moving the fourth word to a separate array (`tail`) raised demand reads by 4.43% [3.54, 5.33] on Init and 4.05% [3.28, 4.82] on Std. A flag can encode a zero fourth word (`zero`). Another flag lets the fourth word take the place of a known second word, `2 << 30` (`fold`). With both flags, Std demand reads changed by −0.65% [−1.47, +0.17] against the original and L2 fills rose 5.22% [3.54, 6.93]. An aligned first read alone tells us little about the cost of obtaining a complete answer.

The [group comparisons](evidence/lookup-layout.csv) identify the original as `base`, 60-byte groups as `cross`, aligned groups as `line` and simultaneous comparisons as `lanes`. Each group's home was `floor(5 × original_home / 16)` with cyclic linear search. Each local experiment ran in the orders ABDC, BCAD, CDBA and DACB, with A through D in the order listed for that experiment and A always the original. Full blocks ran CA, AC, AC and CA. The last two replaced dirty L2 evictions with `mem_load_retired.l3_miss:u` to test the forecast directly. Only full runs included socket counters. Use the ratio within each block, form a two-sided 95% Student interval over log ratios and transform back. The intervals describe individual comparisons.

<details>
<summary>Reproduce the profile shares</summary>

At `f6f9f3c`, use the synthetic PGO release recipe with native code generation and `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`. The profiled binary (`674b33aac8cc`) and release (`f0627f4872d8`) differed by 32 bytes of text size. Only use each binary's own symbols. Run the fresh suite under `perf record` with the four user events below, changing periods between runs. Both runs reproduced every verdict, work count and peak charge. For this i5-10210U the event and mask pairs in hexadecimal were `3c/00`, `c0/00`, `d1/10` and `d1/20`. For example, the first event used `-e cpu/event=0x3c,umask=0,period=26000041,name=ret_cycles/upp`. Check event definitions for the actual CPU. Precise IP requests still leave sampling bias. [Intel event definitions](https://github.com/intel/perfmon) · [Linux event modifiers](https://github.com/torvalds/linux/blob/master/tools/perf/Documentation/perf-list.txt) · [Rust release symbols](https://nnethercote.github.io/perf-book/profiling.html)

Resolve each executable address with `llvm-symbolizer --inlines`. In the kernel the sites are `table.rs:401`, `table.rs:155`, `node_index.rs:84` and `infer.rs:174` in table order. [Counts and periods](evidence/lookup-samples.csv) include unmapped checker samples in each denominator and exclude other executables and shared libraries. The recordings reported 240 and 113 out-of-order records and no lost samples. This analysis uses unordered counts. Divide each count or within-run sum by `checker_samples`, then take a mean and a two-sided 95% Student interval over the two shares.

</details>

### Which work must run in sequence?

Following a binding to its parent takes a loop test and a load. Grouping four steps saves tests. If loop control limits progress, cycles per extra step should fall. If each load has to supply the address of the next, a cheaper loop can still take just as long. We need two different experiments to distinguish work from dependence. [Abel and Reineke on operand dependencies and throughput](https://arxiv.org/abs/1810.04610)

**Change the distance.** Under one binder of type `E` and 256 of type `D`, start with a bound variable `x` and repeat `body = pair x body` 1,536 times, sharing the prefix `pair x` where `pair : D → D → D`. Change only the index of `x`. Both builds and Gruszka accepted all 14 tested indices from 0 to 255 and rejected shorter controls with the wrong type (256) or no binder (257).

On the Intel i5-10210U, run one proof worker in a fresh process at each distance, shuffling distances within four blocks. Compare the parent `e8385bc` (A) and grouped walk `7ea584a` (B) in order AB, BA, BA, AB. For each build and block, take the difference in user counters between depths 252 and 64 and divide by `(252 − 64) × 1,537`. These two depths have equal remainders modulo four. This exploratory slope includes any work induced elsewhere in the check. [Raw distance pairs](evidence/binding-distances.csv) · [Differencing in nanoBench](https://github.com/andreas-abel/nanoBench)

| Per additional source link | A | B | Paired difference B − A, 95% Student interval |
| --- | ---: | ---: | ---: |
| Instructions | 9.016 | 6.018 | −2.997 [−3.002, −2.993] |
| Branches | 3.003 | 1.753 | −1.249 [−1.251, −1.248] |
| Cycles | 6.071 | 6.226 | +0.155 [−0.418, +0.728] |

**Change the independence.** Can we detect overlap at all? In native Rust 1.95.0 at O3, link 256 contiguous `[u32; 3]` rows in a ring with first word `(i + 255) % 256`. Start cursors at 0, 64, 128 and 192. In each of 2²⁴ groups, advance cursor `j % width` for `j = 0..4` using safe indexing. Specialize the width at compile time, pass inputs through `black_box` and verify the final cursors. Assembly confirmed four loads per group. Every address gets the same number of visits at each width.

One, two and four cursors took 6.28, 3.27 and 1.52 user cycles per read. Across all six orders, four versus one changed cycles by −75.78% [−76.04, −75.52] and instructions by +13.0322% [+13.0321, +13.0324] (paired 95% Student intervals on log ratios). [Raw cursor runs](evidence/independent-chains.csv)

The ring demonstrates overlap when independent addresses are available. A single lookup still has one cursor. Before batching, count how often another required lookup is already known and what would wait for the batch. Across two reversed pairs of all 278 exports, grouping alone changed instructions by −0.814% [−0.817, −0.810] and elapsed time by −0.351% [−1.046, +0.349]. The latter leaves the speedup unresolved.

### Would a faster instruction cache fix a frontend bottleneck?

The first top-down run on the i5-10210U measured each event for only 49–50% of the interval. When the PMU switches between groups, one group might observe mostly reading while another observes checking. We split the events into two groups and repeated retired slots and active cycles in both. Coverage reached 100%. Across four pairs in both orders, the groups' retiring shares differed by +0.13 percentage points [−0.17, +0.42] on Init and −0.01 [−0.32, +0.29] on the concurrent panel. Other events could still have differed.

| System-wide share of slots, mean and 95% interval | Init, automatic workers | Eight simultaneous Mathlib 64 MiB checks, one worker each |
| --- | ---: | ---: |
| Retiring | 29.38% [29.17, 29.60] | 32.08% [32.00, 32.16] |
| Frontend bound | 32.56% [31.86, 33.27] | 35.51% [34.39, 36.62] |
| Bad speculation | 16.72% [16.58, 16.86] | 17.40% [17.05, 17.75] |
| Backend bound, by subtraction | 21.33% [20.52, 22.14] | 15.01% [14.02, 16.01] |

Both panels used the same synthetic PGO binary and verified every output. The input and schedule differ, so comparing columns cannot isolate a concurrency effect. With two SMT siblings, summing `CPU_CLK_UNHALTED.THREAD_ANY` across logical CPUs counted each active core cycle twice. This CPU has four slots per core cycle. Each group's denominator was twice its summed count. Following the local `perf list --details` formulas, average retired shares within each pair. Divide undelivered micro-ops by slots in the supply group. In the other group divide issued minus retired micro-ops plus twice the summed any-thread recovery cycles by slots. [Paired group counts](evidence/topdown.csv)

**Predict the next two effects.** If code placement wastes much of that time through instruction-cache misses, better placement should reduce the absolute shortfall in delivered micro-ops and shorten the verified check. We used [LLVM BOLT](https://github.com/llvm/llvm-project/blob/main/bolt/README.md) to reorder and split code after linking. Each block included stock, its byte-identical rebuild, the rebuild with relocation records and the reordered executable. Across four blocks each build followed every other build once. Changes below use paired log ratios and Student 95% intervals. On Init the rewrite reduced user-mode cycles stalled on L1 instruction fetches by **3.51% [1.79, 5.20]** relative to the relocation build. Undelivered micro-ops changed by **+0.03% [−0.57, +0.64]** and elapsed time by **−0.13% [−3.77, +3.65]**. Relative to stock even the fetch-stall change was uncertain at −1.07% [−2.61, +0.50].

**Check what the intervention reached.** The reordered hot section accounted for 99.975% [99.968, 99.981] of sampled checker instructions on the generated positive workload, 73.73% [73.60, 73.86] on Init and 73.36% [73.30, 73.42] on the concurrent panel. These are means and Student intervals over four sampling periods, conditional on samples inside the executable. We mapped [sample offsets](https://man7.org/linux/man-pages/man1/perf-script.1.html) to ELF sections. This measures execution in each section. It cannot tell us how much delay that code caused.

**Measure the change in training.** Raising the number of generated rounds from 8 to 32 actually reduced the number of samples retained by `perf2bolt` from 30,005 to 23,439. More training time and denser profiles are different experiments. We collected five equal batches at a longer sampling period. The first contained 25,039 usable samples. Merging all five gave 124,493. Relative to the first batch, the merged profile reduced undelivered micro-ops on Init by 2.54% [1.78, 3.30]. Elapsed time changed by −1.23% [−8.43, +6.53] on Init and +1.08% [−8.92, +12.17] on the concurrent panel. Those intervals describe repeated executions with fixed profiles. Estimating variation across training sessions would require independent profiles.

We also tested a different explanation. Separating infrequently executed code might hurt other inputs that exercise it often. We crossed the two original profiles with splitting on and off. With functions kept intact, undelivered micro-ops fell 3.50% [1.70, 5.27] on the concurrent panel and changed by −0.42% [−0.95, +0.11] on Init. These comparisons use the geometric mean across profiles in each block. This finding motivated a separate full-suite test.

**Follow through to the finish.** We compared each layout with stock in two reversed pairs of all 278 fresh checks. All eight runs matched 162 accepts, 116 rejects and every per-file resource charge. The split layout changed elapsed time by +0.23% [−0.95, +1.43]. The intact layout changed it by −0.38% [−6.68, +6.34]. In the intact comparison, undelivered micro-ops changed by +1.50% [−0.29, +3.32] against stock. The local comparison had used split code as its baseline. Keeping functions together can improve delivery relative to splitting them without improving on the original executable. We kept the stock layout.

<details>
<summary>Reproduce the layout comparisons</summary>

The Intel control predates the projection change at `d377420`. Its checker sources and training scripts match `60d24a8`. With rustc 1.95.0, run the [synthetic PGO build](../pgo/build.sh) with automatic workers, `short-graph-hash,large-graph-cache`, native CPU and fat LTO. Use the same mimalloc settings for all checks. Confirm that the ordinary rebuild matches the control. Link again with `--emit-relocs` using the same compiler profile. We used [BOLT](https://arxiv.org/abs/1807.06735) from LLVM 23.1.7 with [ExtTSP](https://arxiv.org/abs/1809.04676) for blocks and `cdsort` for functions. The split arm enables `--split-functions --split-all-cold --split-eh`. The intact arm disables all three.

One training round runs the generated valid and invalid files with one proof worker and again in automatic single-pass mode. Only generated inputs train either optimizer. The first two profiles sampled user cycles with branch stacks every 10,007 cycles. For the density test we used a period of 4,000,037 cycles and five 40-round batches. Within each batch we ran eight independent serial checks or four automatic checks concurrently. Compare the first batch against the merged profile only within that protocol.

The location survey samples retired instructions at four periods. Each observation combines 18 single-worker executions of the generated positive case, one ordinary Init check, or eight simultaneous single-worker Mathlib prefix checks. Divide hot samples by the sum of hot, cold and original-text samples. Per-process counters in the layout comparisons cover user mode. Memory-controller rates include all clients. Each interval applies to one contrast. The local panels explored multiple alternatives. [Training counts and profile hashes](evidence/layout-training.csv) · [Observations in run order](evidence/layout.csv)

</details>

### Can a larger executable explain extra cache traffic?

A miss in the instruction cache can be served by L2. To blame direct code fetches for **additional L2 fills**, look for instruction fetches that also miss L2. A larger working set could instead evict useful data. Or changed code generation might make the stack busier. Each explanation leads to a different edit. [Microflow’s example of a displaced line, simulation preprint](https://arxiv.org/html/2607.13184v2) · [Intel family and model table](https://github.com/intel/perfmon/blob/main/mapfile.csv) · [Event definitions for 06-8E](https://github.com/intel/perfmon/blob/main/SKL/events/skylake_core.json)

We compared `ead5f3a` with an evaluator that retains an empty hash slot across recursive calls. The new executable’s `.text` grew by 112,336 bytes. On Init the evaluator retired 0.737% fewer instructions [0.733, 0.740] and filled 19.50 million more L2 lines [4.20, 34.81]. A separate comparison found 5.32% more L1 instruction-cache tag misses [4.33, 6.31]. Undelivered micro-ops when the backend could accept them changed by −0.61% [−1.73, +0.53].

Before collecting L2 requests, we asked whether extra code misses could explain **half** the extra fills. Measure both events together in fresh pairs. For each pair subtract half the change in fills from the change in code misses. This keeps the covariance between the two counts and avoids dividing by a noisy change. Positive values meet the proposed scale under a model of one extra fill per extra miss. Requests and fills are different events. Prefetching and merged requests can break that model.

| Millions of events per verified check, paired change [95% CI] | Init | Std |
| --- | ---: | ---: |
| L2 fills | +10.48 [−1.86, +22.82] | +24.49 [−10.29, +59.26] |
| Code reads missing L2 | +0.16 [−8.98, +9.31] | +0.71 [−12.24, +13.66] |
| Change in code misses less half the change in fills | −5.08 [−11.80, +1.65] | **−11.53 [−17.36, −5.71]** |
| Data reads missing L2 | +0.67 [−1.24, +2.58] | +3.02 [−2.80, +8.84] |
| Reads for ownership missing L2 | +3.01 [+1.37, +4.65] | +5.66 [+3.57, +7.74] |

On Std both individual intervals include zero, yet the paired contrast rules out the proposed scale in this model. Init remains inconclusive. Both inputs point to a different question. Did the change cause stores to touch more cold lines? Count stores and locate the addresses. A request for ownership alone cannot identify the writer.

**Check the proposed remedy.** Marking fallback insertion `#[cold]` reduced `.text` by 68,608 bytes. On Init it **increased** code reads missing L2 by 19.99 million [14.98, 24.99] and fills by 31.48 million [20.36, 42.61]. In another comparison this smaller layout raised L1 instruction-cache tag misses by 4.80% [4.29, 5.32]. Relaxing forced inlining on the lookup alone reduced `.text` by 63,392 bytes and lowered tag misses by 7.82% [6.83, 8.79]. Neither variant demonstrated fewer cycles. Total code size cannot tell us which instructions execute together.

**Follow the data traffic.** The initial stack reservation in `thunk_general` rose from 248 to 792 bytes. Keeping just the refined-key calculation in its own function reduced it to 216 bytes. Against the original prototype (`reuse`) this reduced reads for ownership missing L2 by 11.86% [10.27, 13.43] on Init and 12.52% [10.64, 14.35] on Std. User cycles fell 1.29% [0.18, 2.39] and 0.84% [0.32, 1.36] respectively.

**Did the stack explain the reversal?** In all six orders of the three builds on Init, direct counts showed 3.6319% more retired stores in the prototype than the parent [3.6317, 3.6321] and a drop of 4.7164% [4.7163, 4.7164] from prototype to revision. Independent sampling put the change in stores close to the stack pointer at +3.60% [−2.17, +9.71] and −6.26% [−10.81, −1.49] respectively. The corresponding changes in nearby *loads missing L2* were +27.1% [−8.7, +77.1] and −10.6% [−38.1, +29.3]. The measured store count reversed. The evidence for cold stack loads is much weaker. The compiler also changed code placement and register allocation.

<details>
<summary>Check the address evidence and repeat the comparisons</summary>

For [the address experiment](evidence/stack-distance.csv), run `perf record -d --intr-regs=sp` on each Init check with precise user events for retired stores and loads missing L2 (Intel 06-8E event/mask pairs D0/82 and D1/10 in hex). We discarded a throttled trial and increased both periods about fourfold. Verify actual periods and addresses in `perf script -F event,period,addr,iregs`. Check `perf script -D` for lost or throttled records before analysis. The direct event counts use separate `perf stat` runs. [Linux perf record](https://man7.org/linux/man-pages/man1/perf-record.1.html)

Use addresses from SP − 128 through SP + 4095 inclusive. The two wider checks extend the upper limit to 64 KiB and 1 MiB above SP, exclusive. Zero addresses count toward the total samples only. Multiply each sample count by its recorded period within the run. Vary the periods across blocks, keeping them equal within each pair. Estimate uncertainty across the four pairs. Proximity to SP is a proxy for the stack. A precise address does not identify the cause of a cache eviction.

[Raw observations](evidence/cache-fetches.csv) include collection order, executable hashes and PMU event names. Use four blocks per comparison, differences for counts and log ratios for relative changes. Intervals are two-sided 95% Student intervals per contrast. On the Intel i5-10210U we used automatic workers, tuned mimalloc and synthetic native fat-LTO PGO. The shipped revision `c9b4f8d` is `refinement`. To reproduce the `reuse` prototype, change only the annotation on `evaluation_read_key` back to `#[inline]`. Refresh the source inventory for each build. All checks preserved the public outcome and both resource charges. In the CSV, blank event fields indicate a different counter group.

- The screen shows the parent and `reuse` arms of a four-way comparison. The other two arms tested an earlier evaluator and a different way of retaining the key.
- In the layout panel rotate the starting variant through `reuse`, `cold`, `inline` and `both`, ordering each block by offsets 0, 1, 3, 2. The latter three mark `Exact::insert` cold, switch `probe_source` from `#[inline(always)]` to `#[inline]`, or do both.
- Use the same design for the outline panel. Start from `reuse`, set `#[inline(never)]` on `evaluation_read_key`, on `source_memo_key` or on both. Inspect the initial stack adjustment with `objdump -Cd`.
- The delivery and request comparisons run AB, BA, BA, AB.

</details>

### Test what triggered a limit

On original GRH, speculative universe substitution asked for the next 16-byte expression row at declaration 831,973. The later public result was a storage decline at **829,257**, where ordinary projection inference asked for a row while binding a constructor parameter. A stack from either path correctly identifies one requester. Which explanation predicts both refusals?

| Charged capacity at the append | Speculative check | Public decline |
| --- | ---: | ---: |
| Old array retained during growth | 32 GiB | 32 GiB |
| Replacement requested | 64 GiB | 64 GiB |
| Other live capacity | 3,522,876,431 B | 3,252,603,307 B |
| Limit | 96 GiB | 96 GiB |

The old and new arrays alone exactly filled the budget. Any positive charge for other live objects made the append impossible under this rule. The ledger charged **34,359,738,369 work units** for a potential copy before testing the limit. In a small replay, budgets one byte apart produced the same work charge and different allocator call counts. Changing the physical allocator while preserving this ledger would reproduce the refusal. Avoiding the append and changing the published charging rule are different interventions with different correctness obligations. [Both symbolized events, the public report and replay controls](evidence/grh-allocation-boundary.json)

What happens if we remove one caller's work? We extracted declaration 829,257 with its dependencies. Its selected field type spans five source nodes. The constructor telescope after the parameter spans 1,859. A candidate instantiated just the selected field type. In a separate Windows experiment with a 2 GiB job limit, the original checker's failing allocation came from projection inference. The candidate's came from reading back a normalized term. Both requested the same 2 GiB replacement, and both rejected a false proof at the same declaration. Removing work on the first path exposed another path to the same limit. The operating-system allocation failure in this smaller experiment and the full proof's 96 GiB ledger refusal occurred at different boundaries. [Matched input, allocation stacks and all four outcomes](evidence/grh-allocation-boundary.json)

We tested that local explanation by making an *unused* field type more expensive while keeping the selected field type fixed. At each size, both controls decoded the same projection. Only one final declaration used it. With 0, 16, 64 and 128 identity wrappers on the unused field, demanding the projection added **658, 1,199, 3,388 and 6,357** portable work units in the parent. The candidate charged **539 at every size**. Both Kefir builds and Gruszka accepted all eight inputs. These are deterministic ledger differences. The controls establish that the field-specific work disappeared while leaving its contribution to elapsed time on the original proof open. [Eight matched inputs and their charges](evidence/grh-allocation-boundary.json)

Why did the checker reach this size? Before the public refusal, 32 regularly spaced windows of the live store contained 229,030 application rows and 215,877 distinct pairs of child IDs. That establishes repeated constructors in those windows. Their deterministic placement leaves the total number of reusable rows unknown. To test a sharing policy, follow admissions, exact matches and lifetimes across the growing store. Then measure whether it avoids the boundary on the original proof and what each lookup costs on proofs that already finish. The original decline took 19,341.7 seconds in one run. Its elapsed variability and the result after a representation change remain open. [Live-row sample and run identity](evidence/grh-allocation-boundary.json)

### Does a longer reduction path finish the proof?

On the Windows Ryzen 9 5900X we rebuilt `0d6f6db` twice, changing only
`REDUCTION_PATH` and the resulting inventory. We reused the original PGO
profile, fat LTO, 16 GiB managed limit, checker arguments and byte-identical
OpenAI exports. Both larger limits produced `resource.reduction_path` at
exactly the original input record and declaration. [Receipts and build identities](evidence/reduction-path.json)

| Export | First unfinished declaration | Work at 2²² | Work at 2²³ | Work at 2²⁴ | Managed peak at all three limits (bytes) |
| --- | ---: | ---: | ---: | ---: | ---: |
| LogspaceEquality | 47,774 | 2,815,532,949 | 2,987,854,781 | 3,333,620,644 | 3,513,355,157 |
| PlanarL1 | 46,458 | 1,593,116,014 | 2,315,836,688 | 3,809,227,415 | 649,219,292 |

Linux reproduced the four new verdicts, locations, checked counts, charges and
managed peaks. The Windows controls come from the pinned series. Each larger limit ran once per host and export. Charges are
exact checker counters. These concurrent functional tests provide no estimate
of elapsed time or run-to-run variation.

A separate Linux trace of `142a84a` at 2²⁴ shows how the theorem
`OAI.ExactDerandomization.Vessel.Sleigh.Wax.Good.remains` reached that limit.

1. The value kernel ran out of worker storage twice, including a retry with its previous graph released.
2. After the workers joined, the kernel retried with the full budget. Its two progress checks counted 327 checked entries at both 268,436,507 and 536,872,227 private steps. The second check ended the attempt.
3. The ordinary checker reached 16,777,216 and requested one more step while substituting a binder. The file restarted serially. The private attempt on the replay stopped after 268,436,213 steps and the ordinary checker reached the same boundary again.

The final report covers the replay. Private steps, the public path and charged
work measure different things. The separate inductive declaration
`OAI.PlanarL1.Columns.Model.CoupledState` reached the same substitution site.
The denied reservation gives a lower bound of 16,777,217 for continuing each
observed route. Neither proof finished on that route. We kept the default at 2²².

#### Which calculation exhausted the path?

Two different computations ended at the same substitution routine. We changed
how the checker reached it and repeated the checks with the original 2²²
limit. Both complete exports passed on the Intel laptop and on Zen 3.

* **LogspaceEquality.** Both projected fields hid applications of
  `OAI.ExactDerandomization.Relay.Fare.limit`. Fully reducing either field
  first lost the chance to compare the common head. Comparing the whole
  structures still hit the limit. Exposing both fields and resuming the
  original typed comparison let the private evaluator finish declaration
  47,774 in 343,134 serial steps. A regression test compares fields at
  different indices. It accepts equal values that compute differently
  and rejects unequal ones.
* **PlanarL1.** Changing projection order alone left the decline at 46,458.
  While forming the inductive family, the checker was expanding definitions
  of natural number arithmetic. It can now use previously verified addition,
  multiplication, exponentiation and subtraction. The current inductive
  group cannot provide those definitions. In directed tests we replaced
  each operator with a function that returns its first argument, keeping
  its name and type. The checker followed the replacement body in every
  case. It accepted matching indices and declined mismatches.

The public path has a separate maximum. In serial and automatic Linux traces
of LogspaceEquality it reached **1,158,469**. Separate serial builds accepted
at that limit and declined at **1,158,468** on declaration 41,768. This
boundary applies to this evaluation order. An optional inequality check
asked for space for 32,768 steps after 1,158,340. Its request raised the
observed maximum to 1,191,108 if counted. Denying it at 1,191,107 still
allowed the proof to finish. Both PlanarL1 traces peaked at 274.

[Follow-up receipts](evidence/reduction-path.json) record the optimized
builds and the diagnostic variants separately. The Zen 3 checks used fresh
synthetic PGO and fat LTO. Each ran once outside the timed series. Finishing
the files raised the managed peaks to 4.50 GiB and 2.96 GiB respectively
on Zen 3. The earlier declines processed only part of each file.

On the i5-10210U, three serial checks per build started a fresh process
with the same input and options. Means and two-sided 95% Student intervals
describe time and resources to **each outcome**. Only the completed checks
processed every record. The instruction counts cover user mode. Peak RSS
comes from the OS and differs from managed capacity.

| Export | Change | Outcome | Wall (s) | Instructions (G) | Peak RSS (GiB) |
| --- | --- | --- | ---: | ---: | ---: |
| LogspaceEquality | Control | Stopped at 47,774 | 103.09 ± 2.95 | 314.233 ± 0.010 | 3.952 ± 0.003 |
| LogspaceEquality | Compare fields | Checked 50,662 | 31.84 ± 0.15 | 120.405 ± 0.006 | 2.313 ± 0.011 |
| PlanarL1 | Compare fields | Stopped at 46,458 | 13.36 ± 0.17 | 55.715 ± 0.002 | 1.052 ± <0.001 |
| PlanarL1 | Also use certified arithmetic | Checked 53,582 | 12.63 ± 0.13 | 41.385 ± <0.001 | 0.728 ± <0.001 |

### How much space does the next append need?

At the [GRH refusal](#test-what-triggered-a-limit), one more row needed 64 GiB of new capacity while 32 GiB was still live. A useful design test is to state three costs separately. How much can the store leave unused? What additional space does growth require? What does an ordinary lookup pay? [Tarjan and Zwick](https://arxiv.org/abs/2211.11009) distinguish steady and temporary space. A [segment directory](https://github.com/uxlfoundation/oneTBB/blob/master/include/oneapi/tbb/detail/_segment_table.h) also offers constant-time access, but selecting a segment adds work to a dependent read.

Kefir already used chunks of 2²⁰ rows on Wasm. At 16 bytes per row that gives a 16 MiB growth unit and at most 4,096 chunks across the 32-bit ID space. [Charging revision 18](../../src/syntax/expressions/nodes.rs) keeps geometric growth for small stores. It includes both allocations and copy work when moving the prefix into the first chunk. Beyond it a single append at capacity charges one more chunk and one work unit. Bulk requests round up once. Unused capacity above the **high-water mark** stays below one chunk. Rolling back to an earlier mark retains capacity for reuse.

The native hot path still checks a bound and indexes a single base pointer. Linux streaming uses [mremap](https://man7.org/linux/man-pages/man2/mremap.2.html) to extend an anonymous mapping. The base can move while the store is exclusively borrowed. Renumbered stores keep their preassigned mapping. On 64-bit Windows, Kefir [reserves addresses once and commits the prefix as needed](https://learn.microsoft.com/en-us/windows/win32/memory/reserving-and-committing-memory). The other targets use a chunk directory. Managed capacity, virtual address space, commit charge and peak resident bytes answer different questions.

**Try to break the design.** Under a 4 GiB Linux address-space cap the first prototype failed on record 524,290 because it tried to reserve 16 GiB up front. The parent and the revised streaming store both accepted under that cap and without it. Their respective managed peaks were 102,312,298 and 53,029,226 bytes in both environments. To replay, take the metadata line from a supported export, write 2,097,153 successive `sort 0` expression records starting at slot zero and one named axiom using the last slot. Run with `--single-pass --proof-threads=1 --axiom-policy=allow-all-declared-axioms`. At the actual 32 GiB frontier, a separate Linux probe mapped a sparse anonymous array, wrote the first and last rows, grew by one chunk and wrote the first new row. All five moves preserved the old rows. With the address-space limit set to 32 GiB plus 8 MiB, all five growth attempts failed and the old rows remained readable.

**What does this predict for GRH?** Hold other charges fixed at the original public decline. The new total would be 32 GiB + 16 MiB + 3,252,603,307 bytes, about 35.04 GiB instead of 99.03 GiB. This fits the 96 GiB diagnostic profile. The default 16 GiB profile still cannot hold a 32 GiB prefix. A different live set, the ID limit or another growing table can still stop the full check. At this boundary [the optional exact memo](../../src/check/environment/kernel/table.rs) also starts bypassing keys whose source ID needs the high bit. None of the ordinary Arena runs measures the cost of that path on GRH.

**How do we tell whether the saving reached the machine?** [The trials](evidence/expression-growth.csv) compare the parent and chunked source inventories `e8580ca1f82f` and `065191d89e82`. They use Rust 1.95, native O3, fat LTO, synthetic PGO, `short-graph-hash,large-graph-cache` and mimalloc with `MIMALLOC_PURGE_DELAY=-1 MIMALLOC_ARENA_EAGER_COMMIT=1 MIMALLOC_ALLOW_THP=2` on the eight logical CPUs of an i5-10210U. Use [the paired runner](README.md) with `--allow-accounting-changes`. Each pair starts fresh processes. Run blocks with the candidate first where its position is 1. CPU service includes the wrappers in counter runs. Intervals are separate 95% paired log-ratio t intervals from [variation.py](variation.py).

| Comparison | Pairs | Elapsed seconds, parent → chunks | Change [95% interval] |
| --- | ---: | ---: | ---: |
| Init, single pass, one worker | 4 | 10.432 → 10.431 | −0.01% [−0.51, +0.50] |
| Std, automatic, counters | 4 | 6.504 → 6.653 | +2.31% [−1.46, +6.22] |
| Std, automatic, ordinary | 8 | 6.721 → 6.591 | −1.92% [−4.15, +0.36] |
| All 278, automatic, counters | 2 | 149.944 → 148.786 | −0.77% [−9.33, +8.59] |
| All 278, automatic, first ordinary batch | 4 | 148.945 → 149.323 | +0.25% [−1.75, +2.30] |
| All 278, automatic, second ordinary batch | 4 | 179.124 → 182.628 | +1.97% [−8.68, +13.85] |
| All 278, automatic, both ordinary batches | 8 | 164.034 → 165.975 | +1.11% [−2.79, +5.16] |

The first two ordinary pairs left a regression plausible, so we added a second batch of four pairs before the first batch finished. Each batch balanced which arm came first. The table gives arithmetic means and paired geometric percentage changes. We kept every run. The observer estimated 0.17 other busy CPUs in the first batch and 0.84 in the second by subtracting checker service from host active time. Paired CPU service changed +0.52% [−1.82, +2.91] across both. Host conditions changed, and the combined interval allows a slowdown. No throughput gain is established.

The four single-worker Init pairs measured each child’s peak RSS with `wait4`. It fell from 933.1 to 870.9 MiB, −6.66% [−6.68, −6.64]. The initial Std interval admitted a slowdown, so we added eight pairs without the profiler and kept those results separate. Across the full suite the counter pairs gave −0.0205% [−0.0290, −0.0119] user instructions and +0.12% [−5.34, +5.90] L2 fills. The socket recorded −1.35% [−1.70, −1.00] write traffic, including other processes.

Where did the instruction count change? The seven exports with lower charges together retired 341 million fewer user instructions [204, 479 million fewer]. The other 271 changed by +1.5 million [−3.3, +6.2 million]. Each observation sums the same files within a full suite. This split checks whether the change is concentrated where the store grew. It cannot time kernel page management, which is one reason to keep the ordinary wall measurement.

All full runs matched 162 accepts and 116 rejects. [Seven managed peaks fell](evidence/expression-growth-charges.csv), including 400 MiB on Mathlib and 384 MiB on CSLib. The other 271 stayed fixed. Because the maximum of a sum depends on when the processes overlap, we also [sampled the checker pool](evidence/expression-growth-pool.csv). Twice a second an external observer summed Linux `VmRSS` across the live checker children and separately recorded the largest individual `VmHWM`. A sum can count shared pages more than once and polling can miss a short peak. Across the eight ordinary pairs, the sampled sum peaked at 13.51 → 13.43 GiB, −0.59% [−2.22, +1.07]. The highest individual reading was 8.89 → 8.95 GiB, +0.74% [−1.23, +2.74]. The streaming Init saving did not establish lower pool RSS.

**What if only the new design must grow?** Run the single-worker streaming generator above at two and three chunks, once exactly full and once with one extra row. Both designs must grow at two chunks. At three the parent has room for another million rows. We rotated the input order and balanced the starting arm within each input. [Every process, binary and input digest](evidence/expression-growth-edges.csv)

| Final rows | Initial elapsed change, 8 pairs | Confirmation elapsed change, 16 pairs | Confirmation peak RSS, MiB |
| ---: | ---: | ---: | ---: |
| 2,097,152 | +1.18% [+0.50, +1.87] | −0.83% [−2.04, +0.41] | 78.07 → 57.86 |
| 2,097,153 | −3.44% [−4.48, −2.39] | −2.98% [−4.28, −1.67] | 111.83 → 59.89 |
| 3,145,728 | −1.64% [−2.80, −0.47] | −4.18% [−7.14, −1.12] | 127.71 → 73.86 |
| 3,145,729 | −2.20% [−3.85, −0.53] | −3.08% [−4.49, −1.64] | 128.11 → 75.88 |

The initial two-chunk slowdown did not repeat. We omitted the initial RSS readings because many were pinned at the same 113.96 MiB. The second launcher streamed input hashes and ran an empty control first (19.41 MiB). At 2,097,153 rows the RSS change was −46.45% [−46.63, −46.26]. Whole inputs include earlier growth events. To isolate the extra row, subtract the two versions’ paired elapsed changes across each boundary. At three chunks this gave +3.94 ms [−9.97, +17.84] in confirmation. The sign of the individual growth cost is unresolved.

[Eight four-way blocks at 2,097,152 rows](evidence/expression-growth-counters.csv) also varied the allocator. User cycles changed −0.94% [−2.03, +0.16] with mimalloc and +1.63% [+0.96, +2.30] with the system allocator. L2 fills changed −19.83% [−22.16, −17.44] and +23.86% [+12.76, +36.06] respectively. These are local counter results. Keep the allocator fixed when comparing across input sizes.

**Does that predict lower memory on another workload?** [Four paired comparisons on Windows Zen 3](evidence/expression-growth-zen.csv) checked the original 7,856,803,652-byte Navier–Stokes export. This is a separate input from Arena’s Navier–Stokes–Euler. Both MSVC builds used Rust 1.95, znver3, O3, fat LTO, synthetic PGO and the default 24 logical CPUs. Each fresh invocation used `--single-pass --axiom-policy=allow-all-declared-axioms`. We alternated which binary ran first and checked both against the same public reference, allowing the two profile digests and corresponding charges.

All eight runs accepted 747,561 declarations. Work fell from 28,646,985,160 to 26,516,278,848 units, yet the managed peak was **17,093,879,631 bytes in every run**. Sampled peak private memory was 12.05 → 12.06 GiB, +0.14% [−4.29, +4.78]. Wall time was 38.36 → 38.17 s, −0.49% [−3.84, +2.97]. Process CPU time was 478.32 → 484.85 s, +1.36% [−0.34, +3.09]. Avoiding a transient reservation cannot lower the overall peak if another phase sets it.

Both versions used about one logical CPU during the first ten seconds, with a paired difference of 0.000 [−0.002, +0.002]. During seconds 20–30 they used 21.26 → 21.47, a difference of +0.20 [−0.39, +0.79]. We linearly interpolated cumulative process CPU time from the first sample, with gaps up to 434 ms. Growing the array more cheaply left the long initial period of serial work in place.

**How many generated rows were live?** Chunked storage passed the old growth boundary and later reached capacity for 2³² rows. The [expression lifetime study](PERFORMANCE-LIFETIMES.md) traces a full GRH failure to one declaration, tests reachability at different points in the checker, and compares the cost of collecting expressions, binding histories and universe levels. It includes the complete 278-export regression series and the separate Windows controls.

### Move the expense to another proof

An instruction profile placed `Nat.cast_add` among the most expensive declarations on a 32 MiB CSLib prefix. Its own checking took 5,538 kernel steps. Was the proof unusually expensive, or had previous proofs filled a table? The distinction matters. Optimizing the proof could make a different declaration pay for exactly the same resize.

We counted user instructions on the checking thread around each private attempt, then inside the growth of the evaluation memo. We moved just the doubling from 524,288 to 1,048,576 slots. The same diagnostic executable triggered it at 253,952 occupied slots instead of 262,144. Moving it 8,192 inserts earlier put the boundary before the original proof. The prediction was that **both the resize and the spike would move**. A drop at the old site alone would leave open the possibility that we had eliminated work.

| Single-worker input | Original trigger, million instructions before → after | Earlier trigger, million instructions before → after | Whole process change, paired 95% interval |
| --- | --- | --- | ---: |
| CSLib 32 MiB | `Nat.cast_add` 12.25 → 0.72 | `Function.Surjective.addGroup._proof_1` 1.01 → 12.36 | −0.0154% [−0.0299, −0.0010] |
| Mathlib 64 MiB | `LinearMap.instFunLike._proof_1` 15.36 → 3.79 | `AddHom.funLike._proof_1` 0.86 → 12.21 | −0.0086% [−0.0542, +0.0371] |

The resize moved back 127 and 50 private attempts respectively in both orders. Each input saw exactly one such resize. We matched all 6,204 and 13,958 attempts by order, internal identifier, status and steps within Kefir. Both public reports, including work and peak, stayed fixed. To compare with another checker, first resolve each identifier to an unambiguous name in the original export. In the CSLib comparison, 4,029 of 4,030 matched theorems had different internal and source identifiers.

Two reversed pairs on each prefix quantify run variation in this diagnostic build. Median adjacent counter reads cost 59 instructions. The intervals exclude uncertainty from instrumenting both builds and selecting these examples. The small change in total work can include different probing costs while the table sizes differ. **A local profile can improve sharply with almost no gain for the user.** Evaluate a different table design across its lifetime, including probes at the new load, migration, concurrent storage and the verified finish. [All eight measurements](evidence/growth-trigger.csv) · [Per-thread performance counters](https://man7.org/linux/man-pages/man2/perf_event_open.2.html) · [Incremental growth in Go maps](https://go.dev/blog/swisstable) · [Dynamic space-efficient hashing](https://arxiv.org/abs/1705.00997)

## Choose changes from their cost model

**Which calls could the proposed change actually shorten?** Write down the information the caller already has, which checks it still owes and where the proposed operation begins and ends. Instrument that boundary. Count an interval nested inside another eligible interval only once. A reliable profile can put a large number on the wrong side of this boundary. [Abseil on estimating the cost an optimization can remove](https://abseil.io/fast/90)

For example, the declared type of a fully applied Lean constant can end in a known sort. A shortcut could answer a question about the result sort. A caller checking an original proof must also verify the arguments. Lean itself treats checking and inferring the type of an already well-typed application differently. We classified actual calls in Kefir by which question the caller asked. [Lean application type checking](https://github.com/leanprover/lean4/blob/611c117bfaf7b7ae1cfcf246ce6fba31e8f509e9/src/kernel/type_checker.cpp#L160-L191)

| Share of selected theorem steps in a development build | Mathlib prefix, 1,271 theorems | CSLib prefix, 484 theorems |
| --- | ---: | ---: |
| Checking matching source applications, including their arguments | 25.35% [22.65, 28.19] | 22.41% [17.53, 33.94] |
| Inferring the type of matching source applications already known to be well typed | 0.0180% [0.0111, 0.0250] | 0.0515% [0.0121, 0.0684] |
| Computing the type of a matching evaluated value after a type-cache miss | 0.0028% [0.0009, 0.0050] | 0.0012% [0.0001, 0.0047] |

Each share counts nested step intervals once and divides by all steps in the selected successful theorem attempts. The rows can overlap. The brackets give 95% resampling intervals over 16 contiguous groups of theorems within each prefix. The first row includes the work to establish that an argument is well typed. A shortcut that knows the result sort still owes that work. [Individual blocks and denominators](evidence/terminal-sort-blocks.csv)

Does the step count predict the CPU cost of the eligible calls? In an optimized build the evaluated-value calls charged **76 of 2,736,694 steps** in Mathlib and **18 of 1,600,925** in CSLib. They took **0.50% [0.35, 0.65]** and **0.52% [0.18, 1.30]** of selected theorem thread CPU, respectively. We timed calls before classifying them to avoid warming their inputs, subtracted a paired empty clock reading, and checked the call identities against the same binary with site timing disabled. Before clock correction the shares were 0.67% and 0.65%. These measurements give the scale of a shortcut confined to this work on these prefixes. They leave open the cost of argument checking and the value of changing the algorithm that requests it. [Timing blocks](evidence/terminal-sort-clock-blocks.csv) · [Probe design, inputs and uncertainty](evidence/terminal-sort-timing.json)

**Eliminate proof work first.** Count calls, unique inputs, applications actually forced, repeated reductions, private attempts that fall back, and the costs of success and failure. Separate an expensive inclusive caller from the primitive doing the work. Sample by both time and semantic operation. Check whether a cheaper test or a previously established judgment can discharge the same obligation. A valid cache key includes the relevant environment, levels, scope and comparison direction. Preserve ordered failures, replay/fallback behavior and resource guards. Probe a true and a one-step-false witness that take the new path. The independently developed Lean checker con-leche uses sharing information to guide memoization and reports parse, install and check phases on identical inputs. [con-leche performance experiments](https://github.com/leanprover/con-leche/blob/master/PERF.md)

Consider sharing evaluations across successive proof graphs. In the CSLib prefix, source expression `(#3 #1)` produced ordinary equality (`Eq`) at declaration 499 and heterogeneous equality (`HEq`) at declaration 6,699. A read of the same syntax can demand a different result. A single-worker probe tracked the evaluated source, universe arguments, typed local bindings and whether a previous result could be reconstructed in the new graph. It timed nested eligible evaluations once and preserved the successful theorem step counts and signed outputs. [Input, counterexample and probe definitions](evidence/owner-cross-graph-provenance.json)

| Share of selected successful theorem CPU | CSLib prefix, 484 theorems | Mathlib prefix, 1,271 theorems |
| --- | ---: | ---: |
| Calls whose source ran in an earlier graph | 6.71% [5.03, 9.98] | 6.54% [4.21, 10.26] |
| Calls with an earlier matching result reconstructible under the tested rule | 0.039% [0.007, 0.109] | 0.014% [0.005, 0.026] |
| Within the first row, service that the probe could not classify because of its encoding limits, excluding matched intervals | 2.67% [1.12, 3.73] | 1.81% [1.37, 2.27] |

The sparse clock timed only the 66 and 64 matching calls. Its effect on whole-theorem CPU relative to the same binary with site clocks off was −0.33% [−1.01, +0.30] and −0.28% [−0.99, +0.35]. The intervals resample 16 contiguous theorem groups in each prefix. The second row is the service those calls currently consume, before charging for a cache lookup or result reconstruction. The first row bounds a same-source strategy on the measured lane. A different equivalence test could recognize further matches even among the encodable values. Concurrent workers and the remainder of both libraries remain open. [Per-block observations](evidence/owner-cross-graph-blocks.csv)

**Select data structures from the access trace.** Measure key sizes, probe lengths, hit/miss costs, reuse distance, admissions, evictions, bytes owned/copied and repetition across workers. Compare tables at the same useful capacity and policies at the same byte budget and admission rule. SwissTable control bytes screen groups of candidate keys before full equality. SIEVE can mark an entry on access and do replacement work at eviction. Count metadata writes and scans as well as hit rate. Trace replay can narrow a cache-size or policy search cheaply. A live run captures interactions with the CPU caches, allocator and worker schedules. A useful admission pays for its lookup, storage, evictions and synchronization through the future work it actually saves. [SwissTable design](https://abseil.io/about/design/swisstables) · [SIEVE, NSDI 2024](https://www.usenix.org/conference/nsdi24/presentation/zhang-yazhuo) · [libCacheSim](https://github.com/1a1a11a/libCacheSim)

**Account for communication.** Begin with the CPU set granted to the process. Record effective parallelism as process CPU seconds divided by elapsed seconds for the whole run and per phase. Observe queue pressure, producer stalls, starvation, steals, failed steals and migrated bytes. Compare owner-local contiguous processing, push to another worker and pull by idle workers. Measure both balance and loss of locality. If claiming a batch has fixed cost `H` and one item costs `C`, a batch of at least `H(1-ε)/(εC)` items keeps claiming below fraction `ε` under that model. Bound its size again by tail imbalance and cache footprint. Give already demanded work priority over speculative eager evaluation. Count eager results consumed, discarded and still running when required work arrives. [Crossbeam work-stealing deque](https://docs.rs/crossbeam-deque/latest/crossbeam_deque/) · [Tokio's scheduler experiments](https://tokio.rs/blog/2019-10-scheduler)

**Charge observation to the experiment.** Prefer per-thread write-mostly counters merged at a natural join. Sample rare expensive paths or enable detailed counters in a diagnostic build. Measure the same revision with observations off and on before trusting service times. Capture scheduling data when idle gaps matter and sampled stacks when the CPU is busy. Use a diagnostically instrumented run to find a mechanism and an ordinary run to measure its end-to-end effect. [Latency attribution with LDB](https://www.usenix.org/conference/nsdi24/presentation/cho)

### How expensive could the measuring instrument be?

A proposed checker rewrite could leave some operations in the existing kernel. Before choosing the boundary, estimate how much CPU time those calls would still require. Time the **union** of their intervals on each running thread. A helper that calls another helper contributes only once. Attribute the whole interval, including any callback to the caller. If the rewrite could avoid some of those calls or shorten a callback, repeat the estimate with that work moved across the boundary.

We tested a design that changes type checking, the comparison of function arguments and the loop that decides which definition to unfold next. It still calls the old kernel to unfold one definition, reduce projections and recursors, compute primitives, check eta equality, identify proofs and compare universes. A per-thread CPU timer recorded which groups of these functions were active. We kept samples inside successfully completed private kernel attempts. Both recordings at different sampling periods cover the same 1,466,315 attempts and 14,742,104,758 steps in the full 278-export suite, with matching verdicts, work and peak charges. A sample observes the mask when the signal arrives, which can lag its scheduled time.

For each of two earlier [CPU budgets](evidence/arena-completed-service-by-workload.csv), hold service outside completed attempts fixed and grant the rewrite all remaining time on eight CPUs. Even an arbitrarily fast replacement has to fit the unchanged helpers into 385.67 or 378.59 CPU-seconds. We chose the second sampling period after seeing that the first estimate was close to that limit.

| Sampling period | CPU budget left for proofs | CPU in retained calls, 95% range | Lower endpoint over budget |
| --- | ---: | ---: | ---: |
| 3.109 ms | 385.67 s | 405.65 s [391.10, 416.48] | 5.43 s |
| 3.109 ms | 378.59 s | 410.10 s [394.47, 420.98] | 15.88 s |
| 5.033 ms | 385.67 s | 404.56 s [389.14, 415.03] | 3.47 s |
| 5.033 ms | 378.59 s | 408.99 s [392.10, 419.55] | 13.51 s |

Each recording appears twice, once per budget. The central numbers give the proposed design the benefit of every ambiguous observation. The ranges resample 16 contiguous groups within each of seven large libraries and 16 groups of the remaining files, then use the original library weights. They describe variation across this corpus. The lower endpoint assigns all ambiguous ticks and wholly unsampled files to work the new checker could eliminate. The upper endpoint assigns them to work it retains. [Source counts](evidence/helper-intervals.csv) · [Helper membership, weights, calibration runs and sensitivity calculations](evidence/helper-costs.json)

**What size of error would reverse the decision?** Suppose the observed fraction of private CPU in unchanged helpers is `p`, their budget fraction is `b`, and the observer adds `h` times the original total private CPU. If all that extra service lands in the helpers, their original fraction is `p − h(1 − p)`. It reaches the budget at `h = (p − b)/(1 − p)`. This is a stress test. It assumes additive overhead and unchanged call order. A profiler can also change code generation and the relative timing of workers. [Malony et al. on instrumentation overhead in parallel programs](https://apps.fz-juelich.de/jsc-pubsystem/aigaion/attachments/malony_ea2007measurementoverheadcompensation.pdf-badd32fbe895659688351beb541a4245.pdf)

At the first cadence, the central estimates cross their limits at **2.74% and 4.29%** overhead. Four paired one-worker calibrations found a total process CPU increase of **2.42% [1.77, 3.08]** on CSLib 32 MiB and **5.49% [0.21, 11.05]** on Mathlib 64 MiB for the instrumented build versus production. These measure a different denominator and input mix. They neither locate the extra time nor establish the full-suite bias. A stable result at another cadence can coexist with a common cost of entering and leaving every scope. Test a boundary with more margin, or measure the disputed calls using an independent method, before ruling out this design.

**Which boundary is worth implementing first?** In the first recording, also taking over type inference for values left 31% of private service in the retained calls. On the central estimates, the rest would have to run 24× or 37× as fast. We then explored wider changes. Replacing single-step unfolding as well brought the required factors to 7.72× and 8.57×. Including ordinary projections and recursor reductions brought them to 3.55× and 3.68×. These are requirements under the fixed-service model. A prototype still has to demonstrate that the operations get cheaper together. Measure changes in the number of calls and the CPU time of the remaining helpers alongside the verified finish.

## Follow Rust code down to the machine

| Question | Investigation |
| --- | --- |
| Where does a proof allocate or copy? | Capture allocation sizes, allocation stacks, lifetimes, vector growth and bytes copied. Inspect clones, temporary collections and reference-count traffic. Try a representation that removes the allocation, then vary the allocator under the same workload. |
| Can a hot scan use SIMD? | Measure the actual length, alignment, match position and early-exit distribution. Inspect LLVM loop and SLP vectorization remarks and the release assembly. Benchmark the common short input and the bulk path. Test empty, short, tail and unaligned inputs, runtime dispatch and scalar fallback. |
| Will a compiler change help? | Record the Rust/LLVM and linker versions. Compare optimization levels, target CPU and tuning, codegen units, ThinLTO/fat LTO and PGO on a fixed source. Inspect text size, inlining, instruction counts, branch misses and frontend stalls. Keep native artifacts identified per host. |
| Is the build slowing the experiment loop? | Use Cargo's build dependency timeline and rustc self-profile for compiler time. Compile exploratory sources on spare capacity and serialize competing benchmark runs. Train PGO on reusable, library-independent generated workloads and test on unseen proof inputs. |

Preserve the **data dependency** in a small benchmark. In a proof graph, a lookup can deliver the key for the next lookup. Run that chain alongside a batch of independent keys at the same hit rate and footprint. Include the first use of each result so a deferred load or copy stays inside the measurement. A benefit limited to the batch requires independent demand in the real traversal. Identify where it would come from, and charge for buffering it. The same test distinguishes scalar latency from SIMD throughput. [Abseil on dependency chains](https://abseil.io/fast/75) · [Costs shifted across a benchmark boundary](https://abseil.io/fast/39)

Follow a sampled address through its inlined callers to the concrete Rust instantiation. Check the hot branch, bounds checks, generated drops, copies and vector tail in the linked executable. Use MIR or LLVM IR to find where a transformation occurred. `black_box` is a best-effort hint. Inspect whether the loop, dependency and output actually survived optimization. The repository's `profiling` Cargo profile adds line tables to release settings. Match features and code generation to the measured build, then verify the ordinary release separately. [Rust profiling](https://nnethercote.github.io/perf-book/profiling.html) · [cargo-show-asm](https://github.com/pacak/cargo-show-asm) · [Rust's black_box contract](https://doc.rust-lang.org/stable/std/hint/fn.black_box.html) · [Kefir profiles](../../Cargo.toml)

Inspect the **shipped profile** with symbols for the exact binary. Frame pointers, instrumentation and debuginfo settings can change code layout or unwinding. Compare a production reference when enabling them. Disassemble the hot instantiation of a generic function. A static throughput model can explain port pressure in a loop. Real branch behavior and cache misses require measurements. [Rust Performance Book](https://nnethercote.github.io/perf-book/profiling.html) · [Rust codegen options](https://doc.rust-lang.org/rustc/codegen-options/index.html) · [LLVM vectorizers](https://llvm.org/docs/Vectorizers.html) · [llvm-mca](https://llvm.org/docs/CommandGuide/llvm-mca.html)

Select the next tool by the unresolved question. On Linux, Heaptrack records allocation stacks and lifetimes, `perf c2c` can identify cache lines shared by writers on supported PMUs, and `perf sched timehist` reconstructs waiting, runnable delay and running intervals from a scheduling recording. In WPA align CPU Usage (Sampled) with CPU Usage (Precise) and the checker's phase markers. Save symbols for the measured Rust executable so inclusive time can be traced through generic functions. [Heaptrack](https://github.com/KDE/heaptrack) · [perf sched](https://man7.org/linux/man-pages/man1/perf-sched.1.html) · [Microsoft's WPA exercise](https://learn.microsoft.com/en-us/windows-hardware/test/wpt/optimizing-performance-and-responsiveness-exercise-3)

For PGO, use the matching LLVM profile tools, retain the training recipe, merge the profiles and inspect missing-profile warnings. For allocator comparisons, record the implementation actually loaded, its version, throughput settings and peak memory. The jemalloc high-resource guidance includes background purging, metadata THP and longer dirty/muzzy decay where supported. For mimalloc, check which eager-commit, purge and large-page options the selected version supports on that OS. Check effective settings and page availability. Compare instructions, time, faults, committed memory and sustained controller traffic. [Rust PGO guide](https://doc.rust-lang.org/rustc/profile-guided-optimization.html) · [Cargo build timings](https://doc.rust-lang.org/cargo/reference/timings.html) · [jemalloc tuning](https://github.com/jemalloc/jemalloc/blob/5.4.0/TUNING.md) · [mimalloc options](https://github.com/microsoft/mimalloc/blob/v3.7.1/readme.md#environment-options)

Recent research offers experiments to reproduce. FerroScope follows Rust abstractions through compiler transformations and measurements across a set of Rust/C programs. Apply that technique to a hot monomorphization and verify the resulting instruction stream on Kefir. Meanwhile, warehouse-scale profiles show how broadly shared code and individual workload behavior can both influence the cost. Sample by library and proof family before extrapolating. [FerroScope preprint](https://arxiv.org/abs/2611.33490) · [Google's warehouse-scale profiles](https://research.google/pubs/profiling-a-warehouse-scale-computer/)

### Would a shorter trace change the proposed rewrite?

**Count sample records before reading the tree.** A cycle profile of the release executable on Init yielded 1,757 records but only 231 with any frames in `perf script`. Separate trials with 8 KiB and 48 KiB DWARF stack captures yielded 199 of 1,724 and 390 of 1,763. Treating those small subsets as representative would require an explanation for the omissions. We switched to Intel last branch records. They retain a limited history, so ask which conclusions depend on its depth. [Linux perf call graph modes](https://github.com/torvalds/linux/blob/master/tools/perf/Documentation/perf-record.txt)

**Change what the analyst sees while holding execution fixed.** On each trace, count the samples with an evaluator frame anywhere. Repeat with the union of evaluation and inference frames, counting each sample once. Recompute both after hiding all but the four frames nearest the sampled instruction.

| Added share of all user-cycle samples when restoring deeper frames, percentage points [95% CI] | Evaluation | Evaluation or inference |
| --- | ---: | ---: |
| Init | +0.49 [0.20, 0.78] | +15.83 [14.62, 17.03] |
| Std | +0.46 [0.33, 0.59] | +16.27 [14.96, 17.58] |
| All 278 exports | +1.03 [0.83, 1.24] | +17.23 [17.19, 17.27] |

On the full suite, the longer trace showed an evaluation frame in 42.93% of sampled user cycles [42.86, 43.00] and either kind of frame in 86.70% [85.55, 87.86]. None of the 116,240 records was empty. We would still miss much of the second group with a short trace. This changes where we look for a larger improvement. Follow how inference requests evaluation and how comparison demands values. When estimating what a rewrite could save, subtract the work it would still delegate. An ancestor receives credit for every visible descendant in this survey, including work a new implementation might have to keep.

<details>
<summary>Reproduce the visibility test</summary>

[Raw counts](evidence/profile-depth.csv) come from four Init, four Std and two full-suite runs of the same synthetic-PGO release build on the i5-10210U. Set the recorded period for `perf record -e cycles:u --call-graph lbr`. Read `perf script --no-inline -F period,ip,sym` from the leaf outward. The full runs include the benchmark launcher and all child processes. The input-hash audit follows collection. Use every sample record in the denominator. Local truncation counts raw frame positions, suite truncation skips unknown symbols before counting positions. For each run divide the additional matching records by total records, then form a two-sided Student interval across runs.

Match the final component of symbols containing `kefir::check::environment::kernel`. The evaluation group uses `apply_many`, `delayed_source`, `eval`, `eval_decoded`, `eval_inner`, `eval_memoized`, `force`, `force_recipe`, `probe_source`, `small_application`, `spilled_application` and `thunk_general`. The inference group uses `check_expr`, `check_here`, `check_inner`, `infer`, `infer_arguments`, `infer_inner`, `infer_miss` and `infer_miss_body`. To classify the nearest caller outside the evaluation group, skip unknown and non-Kefir frames. Count `defeq`, `defeq_inner`, `defeq_types`, `defeq_with`, `lazy_delta`, `spines`, `syn_eq`, `unfold_value`, `whnf`, `whnf_after` and `whnf_core` as conversion or reduction. Other callers remain separate. Keep the sets fixed when comparing depths. Inlining, tail calls and finite branch history can hide a source-level caller.

</details>

### Does a hot lookup mean the hash is bad?

A profile can hide work in a caller. It can also make a good lookup look expensive because the caller asks for it too often. First change **how we group the same samples**. Then change **the cause that would justify a rewrite**.

For each sampled instruction, ask which Kefir source file owns the outermost frame and which owns the innermost frame after expanding inlined functions. Count the two files [table.rs](../../src/check/environment/kernel/table.rs) and [node_index.rs](../../src/check/environment/kernel/node_index.rs) together. Both views use every sample mapped to the checker executable as their denominator, including those without a Kefir frame.

| Share of user cycle samples, mean [95% CI] | Outermost | Innermost | Change in percentage points |
| --- | ---: | ---: | ---: |
| Init | 2.31 [1.80, 2.81] | 34.28 [32.15, 36.42] | +31.98 [29.62, 34.34] |
| Std | 2.30 [2.05, 2.56] | 33.14 [31.33, 34.95] | +30.84 [29.10, 32.57] |
| All 278 exports | 2.04 [1.92, 2.16] | 31.39 [30.07, 32.71] | +29.35 [27.91, 30.79] |

The files also contain allocation and growth helpers. Narrow the attribution to three lookup functions. On Arena the innermost Kefir frame was `Exact::probe_key` for 9.09% [8.83, 9.35] of cycle samples, `Lossy::candidate_hashed` for 7.74% [7.62, 7.86] and `NodeIndex::probe` for 6.45% [5.58, 7.33]. Together they received **23.28% [22.04, 24.53] of cycles and 5.99% [4.88, 7.10] of instructions** sampled in the executable. The sampled instruction may depend on an earlier load. These shares locate code to investigate. They tell us little about the saving from a new hash.

**Which cost could a different bucket choice remove?** One explanation is that structured keys cluster in the low bits. Another is that the collision policy produces long searches even with well distributed starting buckets. Mix the existing 32-bit signatures with four seeds before selecting the initial bucket. Keep growth rules, input order, signatures and full-key comparisons fixed. The two probing tables support this control. The direct-mapped cache can change which entries survive a collision, so leave it alone.

| Export and table | Slots per lookup, original | Share of visits after slot eight | Change in total slots visited after mixing [95% CI] |
| --- | ---: | ---: | ---: |
| Init, evaluation memo | 1.618 | 1.84% | +0.15% [+0.02, +0.28] |
| Std, evaluation memo | 2.070 | 10.90% | +0.05% [−0.20, +0.30] |
| Init, node index | 2.586 | 15.68% | +0.76% [+0.63, +0.90] |
| Std, node index | 2.583 | 15.82% | +1.22% [+1.02, +1.42] |

We chose a 5% reduction in visits as the threshold for pursuing a hash change. None of these controls came close. On Std, more than 15 million node-index visits occurred beyond the eighth slot of a search. Test whether a vector comparison can skip several occupied slots at once. Measure the extra metadata access on short searches too. Compare that design with avoiding whole queries, and time both on the full workload. A different signature could still resolve collisions between identical tags, and the same number of visits can have different memory costs. [Abseil's group lookup design](https://abseil.io/about/design/swisstables) · [Nicaud and Rotondo on SIMD probing](https://arxiv.org/abs/2610.02385)

**Do fewer branch misses advance the finish?** We tried three AVX2 designs for the node index. The one that compared eight tags at once cut branch misses on Init by 3.51% [3.31, 3.71] and retired loads by 1.39% [1.36, 1.41]. On Std it reduced cycles by 1.32% [0.56, 2.08]. On all 278 exports, dirty L2 evictions fell 3.01% [1.47, 4.53] while user instructions rose 0.37% [0.36, 0.39]. In four new ordinary pairs the mean fell from 153.591 to 152.754 s, a change of **−0.54% [−1.69, +0.62]**. Keep the scalar index for now. The timing still allows a small win or a regression. A new layout and a target-specific implementation need stronger evidence. The eight-tag design changes both how data is stored and how it is searched. Isolate those effects before crediting vector instructions alone. [Böther et al. on vectorized hash tables](https://hpi.de/fileadmin/user_upload/fachgebiete/rabl/publications/2023/vectorized_hash_tables_vldb23.pdf)

<details>
<summary>Reproduce the attribution, bucket control and probe trials</summary>

[Sample counts](evidence/table-attribution.csv) cover four runs per library and two full runs at `5d03e60` on the i5-10210U. Add `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` to the native synthetic PGO build. Use `perf record -c PERIOD -e cycles:upp -e instructions:upp -- COMMAND` around the runner, with each period in the file. Use `perf script --no-inline --no-demangle -F period,event,ip,sym,symoff,dso`. For each address in the executable add the symbol offset to the symbol's link address and query `llvm-symbolizer --obj=BINARY --inlines --output-style=JSON`. Restrict the frame chain to the checkout's `src/` tree. Count each sample once per view. Form each difference within a run and use two-sided Student intervals over runs. The two suite traces reported 30 and 57 out-of-order events. This analysis uses only histograms and makes no claims about event order. [Linux precise sampling](https://man7.org/linux/man-pages/man1/perf-list.1.html) · [LLVM symbolization](https://llvm.org/docs/CommandGuide/llvm-symbolizer.html)

Check whether the observer changed the code. The diagnostic executable's `.text` was 16 bytes shorter than the release. For 1,562 of 1,565 demangled names, the sorted list of symbol sizes agreed. Among unique Kefir symbols with matching sizes, the 35 with the most cycle samples accounted for 154,510 of 179,720 mapped cycle records. Their disassembly matched at all 128,610 decoded positions after comparing function-relative offsets, dropping RIP-relative displacements and keeping named branch targets in place of their addresses. This checks instruction shape. Addresses, data targets and layout effects can still differ. Use the original release for timing.

[Bucket counts](evidence/bucket-remap.csv) come from a separate native build with thread-local counters. Run the ordinary mapping before and after four treatments. For a nonzero seed, add it to the zero-extended signature modulo 2⁶⁴, apply the [SplitMix64 finalizer](https://prng.di.unimi.it/splitmix64.c) and mask by capacity minus one. Use that rule on lookup, insertion and growth. In the diagnostic build use native O2 with the same graph features and automatic workers. The signature is `key[0]` for the evaluation memo and the stored hash for the node index. On every lookup in a nonempty table count slots through the match or first vacancy. The `displaced` and `long` columns count queries taking more than one and eight slots, respectively. The `past8` columns sum only the visits beyond eight. Count mismatching keys with an equal signature in `same_tag`. Record growth separately. Hit and miss counts, charged work, peak capacity and verdicts matched for all six runs per export. Both original runs gave identical counts. Divide each treatment's hit plus miss visits by the original total and take a two-sided Student interval on the four percentage changes. These intervals describe sensitivity to the choice of mapping on each input. The controls supply no elapsed-time estimate.

[Probe trials](evidence/index-probes.csv) compare the timed release from `5d03e60` with three experimental builds from `7fa86fd` using the same Rust sources apart from `node_index.rs`. Train each separately with native synthetic PGO. Keep the original linear probe order, verify every matching tag against the full key and stop at the first vacant ID. In `quad` compare four adjacent tag and ID pairs with the requested tag and zero respectively. Start at the containing four-slot group and mask earlier positions. In `after` try the first slot with scalar code and vectorize the continuation. In `lane` store eight 32-bit tags followed by their eight IDs on one aligned 64-byte line. Compare all tags against the query and zero, then visit candidates in order. A zero tag can also name a real entry.

For each local series, compare builds within each of four blocks, balancing positions. The initial five-event pilot multiplexed and failed the 95% coverage check. The recorded branch series uses four events. In two reversed full-suite triples compare `lane` and `after` with `base`. We selected `lane` because it used less CPU service and added fewer instructions than `after`. We then timed four new ordinary pairs. Compute a two-sided 95% Student interval on the paired log ratios and transform back to percentages. All variants matched verdicts, charged work and peak capacities on the inputs they ran.

</details>

### Did the work disappear or change callers?

Suppose a profile suggests that forcing delayed arguments is expensive. One explanation predicts that earlier evaluation avoids repeating the work. Another predicts that the work moves to the ordinary evaluator. Both predict a drop in calls from the forcing path. They disagree about **all** entries to the evaluator. Choose the shared operation before choosing the counter.

In `c8e2dcc` two new rules let the checker stop inspecting an argument when it reaches a suspended application or a binder. On full Init these are the counts with neither rule and with both. Each evaluation enters [`eval_inner`](../../src/check/environment/kernel/eval.rs) through exactly one of the first two paths.

| Init, one proof worker | Neither | Both | Change |
| --- | ---: | ---: | ---: |
| Entered from `force_recipe` | 1,797,999 | 1,005,122 | −792,877 |
| Entered from `eval_memoized` | 6,226,602 | 6,962,574 | +735,972 |
| All entries | 8,024,601 | 7,967,696 | −56,905 |
| New value records | 11,416,998 | 10,126,411 | −1,290,587 |

The first row falls 44.1%. The total falls 0.71%. On a 64 MiB Mathlib prefix total entries even rise by 9,038 while the checker builds 81,766 fewer values. These counts show how much work moved in aggregate. They cannot identify which individual requests moved or how costly each one was.

**Check the explanation one boundary further.** In [`defeq_with`](../../src/check/environment/kernel/defeq.rs), every request either returns immediately for identical value IDs, fails to enter a checking frame, or reaches `defeq_inner`. Measure all three. Init received 393,684 fewer requests and took 99,817 more identity shortcuts. Failed entries went from 46 to 35. That accounts for the entire reduction of 493,490 inner calls (`393,684 + 99,817 − 11`). Giving the identity shortcut credit for all of them would direct attention away from the callers. Follow the change in demand upstream. Recursive calls mean that an earlier shortcut can itself reduce later demand.

**Could a screen that tests one edit at a time miss the result?** Measure neither rule, each alone and both. For an event count, subtract the sum of the two individual savings from the joint saving. On the Mathlib prefix the two changes saved 1,230 and 2,164 inner calls separately, and 31,753 together. On Init the joint saving fell 112,743 calls short of the sum. Even the direction of the interaction depends on the input. [NIST on interactions](https://www.itl.nist.gov/div898/handbook/pri/section2/pri212.htm) · [Lesoil et al. on varying inputs and configurations](https://arxiv.org/abs/2112.07279)

Before counting on full Std we predicted that the net saving in evaluations would be under a tenth of the drop through the forcing path. We also recorded the competing predictions from Mathlib and Init about the interaction. Forced entries fell by 1,425,190 and total evaluations by **66,408** (4.66% of the first drop). The joint saving in inner comparisons fell 176,508 short of the sum, as the Init result suggested. The event counts support looking for fewer value constructions and comparison requests. To decide how much time they save, vary the construction or comparison cost while keeping the route fixed.

[Counts for all four configurations on four inputs](evidence/evaluation-routes.csv) come from two matching observations per cell. Starting from the grouped binding walk, independently enable the zero-ordinal application and binder cases in [`neutral_operand`](../../src/syntax/expressions.rs). Use `-C instrument-coverage`, one proof worker, `--single-pass` and the Arena axiom policy. Read function counts and the exact call and return regions from `llvm-cov export` with matching LLVM tools. Reconcile both identities on every run and verify the verdicts against the ordinary executable. Retries count each time. The repeats check deterministic counts. The separate ordinary release comparison across 278 exports gave −0.56% elapsed [−5.31, +4.44] in two reversed pairs. The time saving remains uncertain. [Rust coverage](https://doc.rust-lang.org/rustc/instrument-coverage.html) · [How rustc maps counters to source regions](https://rustc-dev-guide.rust-lang.org/llvm-coverage-instrumentation.html)

### Does the optimization change the trace?

Suppose a smaller index speeds up the checker. Did it save time on the same sequence of requests, or did it change which requests the checker made? To lower lookup cost, study the dependent loads. To reduce proof work, study which results survive between declarations.

In `fba81f2` an untyped parent can link directly to its first untyped child. The shared index now stores fewer entries. The kernel charges the allocation when the index grows. Separately, [graph retention](../../src/check/environment/kernel/retention.rs) uses the index size when deciding whether to keep a graph, drop optional indexes or discard the graph. In this configuration the quota is 512 MiB. Keeping a graph changes what the next declaration can reuse and how much state it starts with.

**Intervene at the decision.** Keep the direct links, lookups, allocations, budget checks and quota. At each retention decision, reconstruct the previous index size for the *current* graph. Count one omitted entry per embedded link. For the resulting entry count, start at zero slots for an empty table or 16 otherwise and double until the count fits at 75% occupancy. Add eight bytes per missing slot to the footprint used **only** for that decision. Compare both decisions on each graph, follow one rule to completion, then start over and follow the other rule. After the first divergence, the two runs may visit different graphs. Replaying a list of past decisions by ordinal would answer a different question. [Trace feedback in storage](https://www.usenix.org/legacy/event/fast07/tech/full_papers/mesnier/mesnier.pdf) · [How algorithms bias their own traces](https://www.usenix.org/conference/nsdi23/presentation/alomar)

| Full input | Lookup key | Disagreements following previous size | Disagreements following actual size | Work with previous size | Work with actual size |
| --- | --- | ---: | ---: | ---: | ---: |
| Init | Original | 0 | 0 | 1,219,732,543 | 1,219,732,543 |
| Std | Original | 2 | 1,450 | 2,158,731,481 | 2,158,450,953 |
| Init | Compact | 0 | 0 | 1,213,182,996 | 1,213,182,996 |
| Std | Compact | 3 | 1,421 | 2,146,660,868 | 2,145,996,995 |

Both repeats of each cell agreed. The previous size reproduced the work counts of the corresponding builds without links. The actual size reproduced those of the builds with links. Init exercises the new lookup without changing any retention decision. On Std the old execution would have shown very few opportunities. The new one shows many, including repeated decisions about retained state. **Neither count measures the number of independent savings.** The intervention explains a change in the work ledger. Estimating its share of the time saving would require timing a cheap version of that intervention.

**Test the explanation beyond the example.** We ran the same compact-key diagnostic twice on the 278 original exports, once under each rule. Using the previous size reproduced all 278 work counts without links. Using the actual size reproduced all 278 work counts and managed peaks with links. The rules disagreed on six exports. Summed across them, they differed at 4,875 decisions on the first path and 197,457 on the second. [Decision counts and ledgers](evidence/retention-replay.csv) include all six, Init and the local repeats. Each full pass checked 162 expected accepts and 116 expected rejections. These are accounting checks. Walking the entire environment to reconstruct the old index makes this probe unsuitable for timing.

**Look for a case the explanation misses.** Relative to compact keys alone, direct links raised Mathlib’s managed peak by 447 MiB. With the previous size used for retention the same links instead saved 128 MiB. On `perf/shared-subterm`, the two retention rules always agreed, yet the peak rose from 14,611,215 to 15,471,495 bytes. The same 2 MiB index allocation occurred later, with 13,374,343 bytes already live instead of 8,131,463. Adding the request to the second build’s live bytes predicts its peak exactly. Graph retention explains the reversal on Mathlib. The timing of growth explains this smaller counterexample. These are managed capacity figures. In parallel batches the checker sums worker peaks even if they occurred at different times.

**What would a hit counter miss?** With compact keys on Init, 3,239,806 of 15,987,853 direct probes hit. The shared index also saw 4,593,305 fewer misses, because the first child can be *created* without probing it. Total probes there fell by 7,833,111. For a follow-up, measure the cost of direct checks that still reach the shared index. [Two matching observations per build](evidence/binding-growth.csv) use the `cache-stats` feature and `--cache-stats`. For the small fixtures, record the work, live capacity and running peak around the largest request in [index growth](../../src/check/environment/kernel/node_index.rs). Break ties by higher work at the time of the request. The optional counters and probe are absent in the timing builds.

**Check the decision against the finish.** Before seeing a full result, the local tests led us to predict that direct links alone would execute more instructions than compact keys alone and still finish earlier. They did. Compared with compact keys alone, direct links alone retired 1.12% more instructions [1.11, 1.13] and issued 5.05% fewer demand reads to local DRAM [2.06, 7.95]. In ordinary runs they used 1.30% less CPU time [1.16, 1.44] and finished 0.58% sooner [0.35, 0.81]. Ranking by instruction count would have picked the slower build. Several explanations remain open, including changes in lookup dependencies, code layout and the cost of keeping graphs. To isolate the role of retention, keep the graph decisions fixed while varying the lookup path. [Rust benchmarking and metric choice](https://nnethercote.github.io/perf-book/benchmarking.html) · [Using counter observations to challenge a model](https://arxiv.org/abs/2601.01265)

[All four builds](evidence/binding-choices.csv) use native Rust 1.95.0, O3, fat LTO, synthetic PGO, `short-graph-hash`, `large-graph-cache` and mimalloc on Intel. Compare the base checker from `5d03e60`, compact keys in `a649d4d`, direct links applied to the base, and both in `fba81f2`. Pair runs by input, measurement mode and block. We used four blocks per library, two reverse-order full blocks with counters and four ordinary full blocks. The second profiled base run overlapped verification and transfer of the Windows sources. Treat its elapsed time and socket totals cautiously. Intervals are two-sided 95% Student intervals on paired log changes or absolute means for these binaries.

Both changes together reduced the ordinary mean from 153.65 to **148.61 seconds [147.66, 149.56]**, a 3.28% saving [2.78, 3.78]. At unchanged demand even perfect use of eight CPUs would take at least 138.34 seconds [137.52, 139.17]. To reach one minute, look for changes that remove over half the CPU service across several proof families.

### How can a smaller record raise the peak?

A persistent list of arguments normally stores an item, length, previous ID and projection tag in 16 bytes. Most links go to the immediately preceding entry or to the root. We tried eight bytes for the item and length with an extra eight-byte row before a projection or a nonadjacent link. Two single-worker counts on Std each found 29,538,836 appends and 1,163,309 required extensions. Replaying just these appends would save 48.03% of their payload. That calculation ignores capacity rounding and decisions that can change the next append. [Counts on Init and Std](evidence/spine-demand.csv)

With automatic workers the compact representation reduced Std’s reported peak by 252,996,312 bytes. On CSLib it **increased** the peak by 943,986,776 bytes. Every compact worker reached its own peak when [growing the evaluation table](../../src/check/environment/kernel/table.rs) by reserving a replacement with 8,388,608 slots of 20 bytes each. Was the table growing because the compact representation changed the IDs used in other caches? Or did enough graphs survive between declarations to make that growth necessary?

We predicted that restoring the previous size calculation for retention would recover at least half the increase. At each decision we computed both sizes for the graph actually present. For the original, count the extensions the compact encoding would need. For compact rows, count just the entries that own IDs. In both cases include the root, round each row count up to a power of two with a minimum of four and multiply by its row size. Substitute only this component of the size compared with the 512 MiB graph quota. All storage reservations still use real sizes and the original public limit.

| CSLib representation | Size used for retention | Charged peak in bytes | Workers peaking at the 160 MiB reservation | Work charged |
| --- | --- | ---: | ---: | ---: |
| Original | Original | 6,430,533,750 | 0/8 | 8,940,401,482 |
| Compact | Original | 5,878,058,954 | 0/8 | 8,939,619,357 |
| Original | Compact | 7,907,788,350 | 8/8 | 8,902,693,794 |
| Compact | Compact | 7,374,520,526 | 8/8 | 8,904,314,415 |

Holding the old size rule fixed, compact storage **saved 552,474,796 bytes**. Changing just the rule on those compact rows **added 1,496,461,572 bytes**. Together these reproduce the observed increase. Taking the other path through the table gives a similar estimate for the rule, +1,477,254,600 bytes. The exact split depends on which change comes first. The sharp rise follows the decision in both directions. Work still differs at a fixed rule, so the decision alone does not reproduce the whole computation.

[Worker records](evidence/spine-retention.csv) let us check the sum. Both runs of every configuration agreed exactly. Each time, the [reader](../../src/check/environment/frozen.rs) held 1,395,598,496 bytes when it charged the sum of eight worker peaks. No proof needed serial repair. The peaks occurred at different declarations. This account measures the checker's portable capacity limit. Simultaneous physical memory use needs a separate timeline. The faster diagnostic counts only rows added since restoring the graph. On the two unmodified policies we compared it with a scan of every relevant list and matched all 371 and 70,259 disagreements between the size rules respectively.

**How far does this explanation travel?** Across [all 278 exports](evidence/spine-rows.csv), 48 peaks fell and three rose. The largest single export peak fell by 140,983,888 bytes on Mathlib. In the four ordinary pairs, CPU service fell by 0.47% [0.13, 0.81], while elapsed time changed by −0.62% [−2.96, +1.78]. The new representation reached 147.81 s [144.74, 150.88]. The timing uncertainty and the increase on CSLib led us to keep the current representation and test the expense of growing the table separately.

For the local comparisons A through D were `base`, `links`, `runs` and `chain`. The two intermediate layouts store an explicit predecessor on every entry or on every standalone entry respectively. Rotate the starting arm through four blocks in the order ABDC. Full runs compared `base` with `chain`, two pairs with counters followed by four without. Use a two-sided 95% Student interval over whole runs for the mean and over paired log ratios for changes. The separate decision diagnostics used eight workers, native Rust at O2 and the same graph quota. Their counts test the mechanism. All time estimates use the release builds.

**Does removing the allocation also remove delay?** [DySECT](https://arxiv.org/abs/1705.00997) and [Go's split tables](https://go.dev/blog/swisstable) suggest separating the amount grown from the number of keys already stored. We tested a simpler variant. When doubling a dense evaluation table would take the current reservations past the retention quota, leave the old keys in place and grow a second exact table for new keys. A miss in the first table can now require a second probe.

In [four balanced blocks on CSLib](evidence/spine-layers.csv), adding this policy to compact rows lowered the charged peak by 1,075,555,104 bytes every time. User instructions rose 0.12% [0.11, 0.12], L2 fills changed by +0.55% [−0.85, +1.97] and elapsed time changed by −0.01% [−1.39, +1.38]. We had a good explanation for the peak. Removing it bought little time on this input.

We crossed the original and compact rows with both growth policies (`base`, `chain`, `layer`, `packedlayer` in the same rotation as above). On the full suite we compared the complete design with the original in two reversed counter pairs. Charged peaks fell on 51 exports and rose on none. The largest, Mathlib, fell from 9,063,280,056 to 8,178,946,177 bytes. Instructions rose 0.586% [0.580, 0.592] while L2 fills fell 0.44% [0.20, 0.68]. The two elapsed differences had opposite signs, +2.14 s and −5.46 s. With the extra lookup cost and an uncertain finish we kept the original layout. The design remains an option if the deciding constraint becomes capacity.

### What happens if we put the work back?

Looking up a result before decoding its operands saved instructions. Should we look for more validation to skip, or simplify the callers around other lookups? Skipping repeated validation and avoiding the general lookup path both predict a cheaper hit. They disagree about how much of the saving should return when we put validation back. Changes to inlining, register allocation and code layout can also affect the cost of a new path. [Mytkowicz et al. on measurement bias](https://www2.ccs.neu.edu/racket/Performance/mytkowicz.pdf)

**Where can the consumer reuse a result?** Does the producer finish in time, is the key exact, does its result survive, and what work remains on a hit? In Kefir a type judgment and an evaluated value answer different questions, even for identical input slots. A constant or sort reads no term bindings. Its source row is immutable and its cache key fixes the universe instance. A successful lookup therefore identifies the result of a previous evaluation with the same inputs. For a shared cache, also measure when each result becomes available. A request can still wait for an unfinished computation even if every later lookup hits. [MemoizeIt](https://software-lab.org/publications/oopsla2015.pdf) · [Yuan et al. on locality](https://arxiv.org/abs/1802.01254) · [Keren et al. on delayed hits](https://www.usenix.org/system/files/nsdi26-keren.pdf)

**Put back one operation while holding the lookup fixed.** On a hit for a constant or sort, the diagnostic either resolves and checks the original operands again or takes the cached value immediately. Both paths count the hit in thread-local storage and return the same value. A miss always goes through normal validation. Compare the two modes in one executable. Separately compare two independently trained releases. Let `G` be the extra user instructions with validation restored and `P` the saving between releases. If restoring validation reproduces most of the saving, we should see `G − P/2 > 0`.

| Complete export | Hits per diagnostic run | Extra instructions per hit | Release saving `P` | Restored cost `G` | `G − P/2`, millions |
| --- | ---: | ---: | ---: | ---: | ---: |
| Init | 15,441,124 | 21.08 [20.91, 21.25] | 661.0 M | 325.5 M | −5.00 [−11.02, +1.02] |
| Std | 24,758,196 | 21.02 [20.95, 21.09] | 1,131.5 M | 520.3 M | −45.45 [−49.79, −41.12] |

Restoring validation reproduces 49.2% of the Init saving [48.3%, 50.2%] and 46.0% on Std [45.6%, 46.4%]. Init straddles the threshold. Std falls short even though the per-hit costs agree closely. **How sensitive is the conclusion to the way we restored validation?** On Std, another 1.84 instructions per hit would close the gap to half. The diagnostic checks the decoded kind and discards its payload. The original caller could also spend instructions assembling that payload or dispatching on it. Treat the observed gap as a reason to investigate those callers. Dividing it among inlining, materialization and cache traffic requires further controls.

<details>
<summary>Reproduce the two comparisons</summary>

[Run records](evidence/leaf-validation.csv) cover four balanced blocks per comparison on the Intel host. Use synthetic native PGO, automatic workers and a fresh check of one complete export per run. The release rows compare `base` (the executable from `c9b4f8d`) and `raw` (the change in `5d03e60`). Their positions refer to a four-way screen that also included two other variants.

In a separate build of the variant, use a thread-local flag fixed for the process. In [`eval_leaf`](../../src/check/environment/kernel/eval.rs), count each hit by cache and kind. Count misses of both caches together in the `cold` columns. On a hit in mode A call `node.kind(...)?` and require a constant or sort. In B issue only the equivalent table lookup observations. Leave both lookups, cache publication and the ordinary miss path unchanged. Use BA, AB, AB, BA. All runs matched the verdict, work and peak capacity within each export. The eight diagnostic runs on each export agreed on every count, including misses.

Compute within-block differences in each experiment. Keep the two experiments separate. For each of the four means use the sample standard deviation of its four differences and a two-sided 98.75% Student interval (`mean ± 5.392 × sd / 2`). Combine endpoints as `[G_low − P_high/2, G_high − P_low/2]`. For the fraction restored, use `[G_low / P_high, G_high / P_low]` since the intervals are positive. The [Bonferroni bound](https://www.itl.nist.gov/div898/handbook/prc/section4/prc473.htm) gives at least 95% simultaneous coverage for the four means and hence the derived differences and fractions, assuming independent, normally distributed block differences within each comparison. For the per-hit column, divide a separate paired 95% interval on restored instructions by the fixed hit count.

These intervals describe repeatability for the selected binaries. They exclude selection effects, systematic differences in generated code and transfer to another input.

</details>

### When does one change alter the payoff of another?

The evaluator can recognize an application before decoding other expression kinds. Independently, a cached value can say whether the evaluator might still have to force a suspension. Both changes affect the same function. Would comparing each with the original tell us what to ship?

**Check the denominator first.** One [diagnostic run over all 278 exports](evidence/application-states.csv) inspected the actual value at every relevant lookup. Of 588,698,370 application probes in the evaluator, 281,395,536 hit. Of those, 279,502,103 already named a finished value. The remaining hits found 114,764 suspensions and 1,778,669 indirections. The shortcut reached 99.33% of hits and 47.48% of probes. It avoids reading the value to check its state. Finding the cache entry still costs work. A [small proof](../../tests/dependent_arguments.rs) exercised each state once. Substituting a distinct type made it reject.

**Measure the conditional effects.** In [four balanced blocks](evidence/application-comparison.csv) per input, let A be the original, B the tag alone, C the decoder alone and D both (`base`, `ready`, `operand`, `readyop`). Run ABDC, BCAD, CDBA and DACB. For each block compare the effect of decoding without the tag, C/A, to the effect with the tag, D/B. Pass those two ratios as a pair to [`variation.estimate`](variation.py). Its percentage change measures the interaction. Averaging four separate columns first loses the pairing.

| Effect of the decoder | Without the tag | With the tag | Interaction, paired 95% interval |
| --- | ---: | ---: | ---: |
| Init instructions | +0.008% | −0.131% | −0.139% [−0.142, −0.136] |
| Std instructions | −0.045% | −0.153% | −0.108% [−0.113, −0.102] |
| Std L2 fills | +1.59% | −1.03% | −2.58% [−4.02, −1.12] |
| Std elapsed | −2.34% | +0.30% | +2.70% [−0.52, +6.03] |

A rule that discarded a decoder whenever it increased L2 traffic by itself would miss the reversal on Std. We can attribute this interaction to the combination of the two edits **as built**. These four executables also differ in generated code and synthetic training. To explain the interaction itself, check the emitted instructions in the affected function and repeat with those compiler choices controlled. The wall-time result on Std still admits either direction. [Full factorial designs](https://www.itl.nist.gov/div898/handbook/pri/section3/pri3331.htm) · [Weber et al. on locating configuration effects](https://arxiv.org/abs/2102.06395)

**What happened under ordinary load?** The full 278-export comparison measured A and D. It estimates the combined effect only. Four ordinary pairs averaged 153.29 and 148.77 seconds, a change of −2.90% [−9.05, +3.67]. Estimated activity outside the checker fell by 0.13 logical CPUs [−0.39, +0.13]. Both of the largest elapsed improvements occurred with more outside activity in A. We kept every ordinary pair. To estimate that activity, subtract child CPU from host active CPU seconds and divide by wall seconds. Host seconds use two-second samples of Linux user, nice, system, IRQ and soft IRQ ticks interpolated to each report's approximate recording window. They include measurement and launch costs.

The two full counter pairs gave −0.5403% [−0.5404, −0.5401] user instructions and −2.24% [−4.77, +0.36] demand reads. A previous input hash check overlapped the first launch by about 7.9 seconds. Before either result was available we scheduled a replacement for that entire pair in the same order. Substituting the original `arena-overlap` pair for its replacement gives −0.5405% [−0.5440, −0.5371] instructions and −1.26% [−15.29, +15.09] demand reads.

**Does the final build support the same claim?** Two further reversed pairs used the exact release executable from `09517af` after adding the regression test and revising comments. The checker statements were unchanged but the executables had different digests. In these pairs elapsed time went from 155.12 to 156.56 seconds, +0.95% [−4.09, +6.24], and CPU time changed by +0.08% [−1.05, +1.23]. All full runs agreed on 162 accepts, 116 rejects, charged work and peak capacity. Keep the claim about instruction savings specific to the measured builds. Neither set of ordinary runs establishes an elapsed improvement.

### Check what a fixed setting delivers to each build

A cache with the same byte budget can hold a different number of entries after a representation change. The same thread count can deliver different useful parallelism. The same PGO file can supply weights to different functions after an edit. Specify the comparison that answers the deployment question. If releases train each revision, fix the training inputs, toolchain, settings and procedure, then train each revision on its own instrumented build. If releases reuse an older profile file, freeze that file and test its transfer explicitly.

When those build policies disagree, cross two source revisions with profiles trained on each revision. Compare the sources within each profile column and the profiles within each source row. Comparing the two self-trained builds measures the effect a user gets under that release policy. A different source effect between columns indicates an interaction for the recorded artifacts. To diagnose it, check exact instrumented function names, control-flow hashes and counter counts in both indexed profiles. A match makes weights available to the compiler. The weights themselves can differ. Report zero-count regions separately, and use the ordinary workload to find which functions matter to elapsed time. The number of names left in an optimized executable depends on inlining and dead-code elimination. [LLVM instrumentation profile format](https://llvm.org/docs/InstrProfileFormat.html) · [LLVM profile tools](https://llvm.org/docs/CommandGuide/llvm-profdata.html)

With the LLVM tools from the measured Rust toolchain, run `llvm-profdata overlap parent.profdata edit.profdata`. Inspect a disputed function on each side with `llvm-profdata show --function=eval_inner --counts PROFILE`. On a diagnostic profile-use build, `-Cllvm-args=-pgo-warn-missing-function` exposes missing functions. Keep the index, compiler diagnostics and training input digests with the benchmark receipts. [Rust PGO troubleshooting](https://doc.rust-lang.org/rustc/profile-guided-optimization.html#troubleshooting)

We trained the parent `60d24a8` and a small change to the kernel's stack guard on the same generated inputs with Rust 1.95 and LLVM 22. Each profile had 2,319 function records. Of those, 2,119 matched by name, control-flow hash and counter count. All 74,038 edge-counter values in the matching records were identical. Those matches covered only 48.71% of the parent's training counter increments and 49.12% of the edit's.

Why did the other records fail to transfer? Rust's legacy symbol mangler hashes function signatures, so a receiver change can rename methods whose source bodies stayed the same. Removing only the trailing symbol hash gave unique counterparts for 189 of the 200 missing names. In 172 the control-flow hash and every edge count matched. In 17 even the instrumented control flow changed. For example, `infer_inner` preserved all 448 counters, while `eval_inner` went from 613 to 605 and `thunk_general` from 338 to 332. Giving those last two records their new names would still leave incompatible weights. Training-counter coverage alone cannot tell us the cost on real proofs. [Rust 1.95 symbol mangling](https://github.com/rust-lang/rust/blob/59807616e1fa2540724bfbac14d7976d7e4a3860/compiler/rustc_symbol_mangling/src/legacy.rs#L124-L154) · [Rust 1.95 struct hashing](https://github.com/rust-lang/rust/blob/59807616e1fa2540724bfbac14d7976d7e4a3860/compiler/rustc_middle/src/ty/adt.rs#L138-L158)

On the full 278-export Arena suite, the conclusion about the edit depended on which profile the compiler could use. Each row gives the change from parent to edit and its paired 95% Student interval over two blocks in opposite order. All runs returned the same 162 accepts, 116 rejects and per-export resource charges.

| Release policy | User instructions | Suite elapsed time |
| --- | ---: | ---: |
| Use the parent's profile for both builds | +4.874% [+4.866, +4.883] | +14.27% [+4.00, +25.55] |
| Train each source on the same inputs | −0.702% [−0.714, −0.690] | −0.94% [−5.94, +4.34] |

On a three-input panel we built all four combinations, using the same absolute profile-use path each time. Across four counterbalanced blocks the edit's instruction change was +5.009% [+4.999, +5.020] under the parent's profile and −5.796% [−5.805, −5.788] under the edit's profile. This isolates an interaction between these sources and profile artifacts. It leaves open how much each missing or incompatible function contributed.

An A/A control also mattered. Two checkout paths produced byte-identical parent executables. Across four local blocks, L2 line fills still differed by +2.96% [+1.75, +4.18]. A narrow interval quantifies variation within the sampled blocks. It cannot correct a systematic difference in when or how the arms ran. The full-suite self-trained result supports fewer retired instructions. Elapsed benefit and variation across independent training runs remain open. [Source, profile and executable hashes with the benchmark blocks](evidence/pgo-controls.csv)

## Obtain a decision with bounded measurement time

Use fresh paired blocks on one machine. Alternate which build goes first and vary the starting order across experiments. Keep workload, execution mode, allocator and counter set fixed within a pair. Record frequency policy, competing work and thermal or memory pressure. Establish A/A variability when introducing a host, runner or probe. If process layout or PGO training varies across builds, replicate at that level too. Repeating a short loop inside a single process measures only within-process variability. [Kalibera and Jones, *Rigorous Benchmarking in Reasonable Time*](https://kar.kent.ac.uk/33611/) · [Effect-size confidence intervals](https://arxiv.org/abs/2007.10899)

**Can one run change the next?** A fresh process inherits the host's page cache, temperature and memory pressure. Balancing AB and BA controls position, yet A may inherit a different state after B than after A. Log the previous workload, including builds and profilers, the gap and the initial state. If that matters at the size of the proposed gain, randomize short AA and BA blocks with the same gap and compare the second A. Repeat with B as the probe when needed. For an isolated-run claim, match the starting histories. For sustained throughput, compare longer all-A and all-B periods including transitions relevant to the workload. [Duplyakin et al. on experiment ordering](https://www.usenix.org/conference/atc23/presentation/duplyakin) · [Wen et al. on carryover](https://proceedings.mlr.press/v267/wen25d.html) · [Google Benchmark interleaving](https://github.com/google/benchmark/blob/main/docs/random_interleaving.md)

The runner gives arithmetic means in physical units. For relative effects it pairs the log of candidate/parent within a block, takes a two-sided 95% Student interval over independent blocks and transforms it back to percent. State the number of pairs and what the interval describes. Treat cases in one concurrent suite, SMT siblings, and samples from the same trace as dependent. For exploratory trace proportions, resample contiguous time blocks and state the block size. Export-level tails and suite-level means answer different questions.

Plan the decision before running. For a cheap screen, four pairs and a semantic counter can distinguish a mechanism from noise. Two expensive full pairs can expose a regression or show that a larger confirmation is worthwhile. A wide interval that spans a worthwhile improvement and a worthwhile regression leaves the question open. Preserve individual observations. Declare environmental exclusions by cause and rerun the complete affected pair. Select a fixed confirmation size from observed variability and the smallest worthwhile effect. Repeatedly inspecting conventional intervals and stopping at the first favorable one changes their coverage. For continuous sequential decisions, use a suitable time-uniform procedure and its assumptions. [Howard et al., confidence sequences](https://arxiv.org/abs/1810.08240)

For the minute target, publish the individual fresh absolute times, a 95% interval for the mean and the complete verdict counts on a confirmation series. Report the first observed sub-minute run separately from the evidence for typical completion under 60 s. Check the ordinary endpoint without sampling overhead. On Windows, record the original input hashes, verdicts, exact build/resource profile, time, CPU service and memory. For a proof still in progress, report its last observed declaration and elapsed time. An accepted entire export is a distinct milestone.

### Audit the screen against a simple forecast

Suppose the first pair retires 1% fewer instructions. Predicting a 1% faster finish assumes that instructions per second across the whole suite stay constant. How well would that rule have forecast the second pair? Use the ratio of candidate to parent in each pair. Score a forecast `p` against the observed elapsed ratio `r` by `100 × |log(p / r)|`. This loss gives reciprocal errors equal weight. Each of the 38 archived comparisons contributes one score. [Observations for both pairs](evidence/arena-repeatability.csv) · [Hyndman on testing genuine forecasts](https://robjhyndman.com/papers/forecast-accuracy.pdf)

| Forecast for the second elapsed ratio | Mean absolute log error × 100 | Paired excess error over predicting equal times |
| --- | ---: | ---: |
| Equal times | 2.84 [1.93, 4.31] | 0 |
| First pair's instruction ratio | 2.72 [2.06, 3.52] | −0.12 [−1.39, +0.51] |
| First pair's elapsed ratio | 5.95 [4.22, 7.46] | +3.11 [+0.33, +5.24] |

Twenty-one of the 38 elapsed comparisons reversed direction between pairs. All first pairs had the parent first. Several candidates shared the same parent observations. The brackets are 95% percentile intervals over 10,000 resamples of the 11 parent executables as groups (seed 4868027). They describe sensitivity to which parent groups are represented. The archive contains selected experiments and cannot establish accuracy for future candidates or isolate the cause of the reversals. A timing forecast that succeeds would still leave open *which change in the program* produced that finish. [Forecast evaluation pitfalls](https://pmc.ncbi.nlm.nih.gov/articles/PMC9718476/)

We reserved the second ordinary four-build Arena block to check this prospectively. For two frozen executables, we predicted elapsed ratios of 0.996214 and 0.996404 from two earlier PMU pairs. The competing forecast was 1 for both. We scored both rules on the same unprofiled parent and candidate runs. The first ordinary block had already started when we wrote these forecasts. [Frozen predictions, executable hashes and source runs](evidence/arena-screen-forecasts.csv)

On the reserved block, the saturated-type candidate finished at 1.006766 times the parent and the settled-evaluator candidate at 0.993427 times the parent. The instruction forecast's two absolute log errors were **1.054 and 0.299**. Predicting equal times scored **0.674 and 0.659**. Each rule won once. These candidates share their parent and were selected for lower instructions, so the scores describe this one held-out block. [Frozen predictions](evidence/arena-screen-forecasts.csv) · [Ordinary measurements](evidence/arena-screen-confirmation.csv)

The first combined run overlapped a single-core archive analysis for at least ten seconds. We kept the original observations and repeated the entire first block in its original order. Block two, reserved for scoring the forecasts, was free of that known overlap. The table shows the effect of each executable on all 278 original exports. Every run reproduced 162 accepts and 116 rejects.

| Change to the checker | Original blocks 1 and 2, paired wall change (95% CI) | Blocks 2 and 3, paired wall change (95% CI) |
| --- | ---: | ---: |
| Compare saturated inductive types directly | +0.05% [−7.53, +8.26] | −0.03% [−8.58, +9.32] |
| Reuse the evaluated head at the next check | +0.53% [−13.61, +16.99] | −0.54% [−1.97, +0.90] |
| Both changes together | +0.76% [−8.12, +10.51] | −0.83% [−11.16, +10.70] |

Across the three blocks the parent took 164.843, 164.665 and 166.217 seconds (mean 165.242, 95% CI 163.131–167.352). The estimated interaction between the two changes on the elapsed ratio was −0.06% [−1.14, +1.02]. The wide time intervals leave small improvements open. [All observations, program identities and known overlap](evidence/arena-screen-confirmation.csv)

We also tested a candidate the small panel had left undecided. We drew one of three such candidates before seeing their full results, using SHA-256 of `unconfirmed full-screen audit ` followed by the binary commit ID `bdec2b7` (full ID in Git). The digest modulo three chose `inference` from the ordered list `inference, mixed, twin`. Specializing type inference reduced branches on the five-file panel by 0.201% [0.200, 0.203], while cycles changed by +0.56% [−2.54, +3.76]. Two ordinary full-suite pairs changed elapsed by −0.27% [−3.26, +2.81]. Two further PMU pairs retired 0.101% fewer instructions [0.097, 0.106]. This audit gives one otherwise unmeasured outcome. The interval still admits a useful gain as well as a loss. Estimating a screening rule's missed gains requires auditing further candidates and retaining the cost of those runs. [Full-suite audit measurements](evidence/arena-screen-confirmation.csv)

The settled evaluator provides a second kind of prediction. Removing a repeated check on an already evaluated result should preserve portable work and managed peak exactly. Four original Navier–Stokes pairs on the 24-worker Zen 3 host verified **29,042,004,614 work units** and **16,985,668,090 bytes** in both arms and accepted all 747,561 declarations. Wall time changed by +0.23% [−0.69, +1.15]. A separate comparison on the same proof found that reusing an identical proof at its earliest valid declaration reduced elapsed time by 0.84% [0.21, 1.47]. These results identify which prediction survived on each change. Inferring a common cause from the sign of either time measurement would require additional evidence. [Original Windows pairs](evidence/ns-judgment-pairs.csv)

## Test whether the explanation travels

Before collecting confirmation, freeze the source, binary, input set and predicted mechanism. Write what should persist across inputs and what should vary with proof depth, sharing, lifetime or memory pressure. Repeating Arena estimates repeatability on those same 278 exports. The original GRH and Navier–Stokes runs test another workload on another platform. If results on either family guided the design, disclose that history. Fresh observations on it can still refute a prediction. Reserve a previously unused family for a claim about unseen proofs. [Dwork et al. on adaptive reuse of validation data](https://arxiv.org/abs/1506.02629) · [Mühlbauer et al. on workload and configuration interactions](https://www.se.cs.uni-saarland.de/publications/docs/MSK%2B23.pdf)

If the Intel and Windows results disagree, run a tractable *identical input* on both hosts and keep comparisons paired within each host. Check that the intended operation occurred with similar frequency before explaining a reversal through hardware. Intel/Linux versus Zen/Windows also changes the OS, compiler target and allocator behavior. A crossed input helps separate proof mix from that bundle. An architectural explanation needs a controlled comparison or instruction-level evidence for the proposed difference. Code layout can change effects across release builds. [Mytkowicz et al. on measurement bias](https://sape.inf.usi.ch/publications/asplos09.html) · [Stabilizer's layout experiments](https://people.cs.umass.edu/~emery/pubs/stabilizer-asplos13.pdf)

### Compare algorithms across implementations

For an independent checker, put input-dependent conversion inside the measured boundary. Starting from identical Arena NDJSON on the Intel host, each Gruszka arm first ran a fresh native `susz pack --no-index`, checked the packed file with all eight available workers and removed it. Kefir used its ordinary CLI and automatic workers. Each arm had to reproduce its own published exit status and semantic output. The binaries differ in proof strategy, representation, compilation and resource reporting. Each phase ran under `perf stat` for the table below. Its elapsed and child CPU totals therefore include two profiler launches for Gruszka and one for Kefir. [Gruszka at the tested revision](https://github.com/jasisz/gruszka/blob/55cc010c13e8810e0e07f7337bbc23778282279c/README.md) · [Susz format and packer](https://github.com/jasisz/susz)

| Original Arena export | Correct outcome | Kefir mean elapsed | Gruszka including packing | Paired elapsed change, 95% CI |
| --- | --- | ---: | ---: | ---: |
| `perf/short-circuit-and` | Accept | 0.117 s | 0.079 s | −33.12% [−40.33, −25.03] |
| `perf/short-circuit-and-bad` | Reject | 0.595 s | 2.384 s | +300.67% [+274.16, +329.06] |
| Init | Accept | 3.588 s | 1.898 s | −47.11% [−47.61, −46.60] |
| Full Mathlib | Accept | 94.745 s | 44.047 s | −53.52% [−60.34, −45.52] |

There are four alternating-order pairs on each small case and two on Mathlib. The starting arm was assigned before collection per export. On Mathlib, CPU service including packing fell **49.70% [46.77, 52.46]** and user instructions fell **42.02% [41.31, 42.72]**. On the accepted short-circuit proof, the faster checker used **105.42% more CPU [97.57, 113.59]**. On the rejected case its CPU rose **355.67% [327.44, 385.77]**. A theory that attributes every faster finish to less total CPU service fails this comparison. These four selected cases identify questions to test. To estimate a particular algorithm's contribution, enable or disable it within one checker. Include an input on which its alternative derivation should succeed and a similar input on which it cannot. Record which strategy finishes, the work abandoned by its rival, and time to the verified result. [All 28 runs, including pack and check counters](evidence/native-checker-costs.csv) · [Courant and Leroy on alternative derivations in convertibility checking](https://arxiv.org/abs/2510.18418)

We crossed checker and profiler in four further blocks on each short-circuit export. On the accepted file, the unprofiled Gruszka package finished **49.56% sooner [45.41, 53.40]** while using **110.68% more CPU [89.14, 134.68]**. Profiling increased the Gruszka-to-Kefir elapsed ratio by **35.16% [13.52, 60.92]**. On the rejected file the unprofiled Gruszka package took **293.13% longer [244.19, 349.03]**. Thus the observer changed the size of the small valid case's advantage, while both rank orderings survived its removal. The two exports share 77,474 initial records, then add three successful theorems versus one failing theorem. Changing a single judgment supplies a tighter semantic control. [All 32 direct and profiled observations](evidence/native-checker-observer.csv)

### Test how much of the gap a strategy explains

Gruszka can interleave ways to establish that two terms are definitionally equal. For example, it can compare the arguments of a common head or reduce both heads until the terms meet. Before timing, we specified the claim that the racing policy explains **at least half the fresh-program instruction gap** on full Init, then specified a separate confirmation on full Mathlib. One native Gruszka executable ran each input with the ordinary racing budget or its reference order. Selecting reference order removes the initial budgeting and reachable inner race along with the outer race. Its ordinary reduction and congruence heuristics still operate. Both arms read the same freshly prepared packed input. The separate gap between released programs includes all packing instructions. [Algorithm and reference order in Gruszka](https://github.com/jasisz/gruszka/blob/55cc010c13e8810e0e07f7337bbc23778282279c/src/tc.rs#L8962-L8986)

On the accepted short-circuit export, disabling the policy took **38.096 times** as many instructions (paired 95% CI 38.09589–38.09604). The nearby rejection got cheaper. On a different fixture, the diagnostic counted congruence winning the only slow race, yet disabling racing cut the complete check's instructions by 10.850% [10.846, 10.855]. A win within the configured race leaves open how cheaply its reference route could finish alone. A tighter semantic control changed just the body of a function from returning zero to returning its argument. Both checkers then rejected the same final theorem that the original accepted. [Strategy pairs](evidence/conversion-strategy-pairs.csv) · [Control, executable identities and independent winner counts](evidence/conversion-strategy.json)

To test the majority claim, let `D` be the paired additional instructions when racing is disabled, and `G` the paired gap between released programs. A majority requires `D − G/2 ≥ 0`. For a one-sided 95% upper confidence bound, subtract half the lower limit for `G` from the upper limit for `D`, taking the appropriate ends of their two-sided 95% Student intervals. Each one-sided limit has 97.5% nominal coverage under its assumptions, so the probability that either limit misses is at most 5%. This comparison can use separately collected blocks. The default-on selector build and the released checker may still differ systematically. Compare their check-only instruction counts as an additional control. [NIST on simultaneous confidence bounds](https://www.itl.nist.gov/div898/handbook/prc/section4/prc473.htm) · [Released program observations](evidence/native-checker-costs.csv)

| Complete library | Released instruction gap `G` | Instructions with racing disabled relative to enabled, paired 95% CI | One-sided 95% upper bound on `D − G/2` |
| --- | ---: | ---: | ---: |
| Init | 7.843 billion | −0.050% [−0.311, +0.213] | −3.85 billion |
| Mathlib | 389.010 billion | −0.447% [−0.602, −0.293] | −192.72 billion |

The majority prediction failed on both libraries. With normal racing enabled, the selector build's mean check-only instruction count was within 0.13% of the released Gruszka checker on each library. All eight Mathlib selector runs accepted. Its elapsed change with racing disabled was +1.82% [−5.65, +9.87]. These runs distinguish a demonstrated shortcut on a particular judgment from an explanation of the full-library instruction gap. Its contribution to full-library elapsed time remains uncertain, as does the effect of implementing it in Kefir. [Pairs and hardware counters](evidence/conversion-strategy-pairs.csv) · [Release comparisons, controls and calculations](evidence/conversion-strategy.json)

### Use independent evidence and comparable intervals

An early-publication prototype verified all 747,561 declarations of the original Navier–Stokes export in 35.33 s versus 37.68 s for its control, a change of −6.23% (paired 95% CI −7.48% to −4.96%, four pairs). Checker CPU service **rose** 3.42% (+2.00% to +4.87%). These measurements rule out a net saving in CPU-seconds on this workload. Mean busy CPUs rose 10.29%. That third figure follows algebraically from the first two because mean busy CPUs equal CPU-seconds divided by elapsed seconds. Counting it again would give the explanation more evidence than we collected.

Starting each measurement at its own first worker instead gives a 13.53% drop in mean busy CPUs (−15.54% to −11.46%). Early publication moves the event that starts this interval. A comparison on a common clock reveals what happened during the same elapsed windows.

| Seconds from first sample | Control, mean busy CPUs | Early release, mean busy CPUs | Paired difference, pointwise 95% CI |
| --- | ---: | ---: | ---: |
| 0–10 | 3.50 | 11.64 | +8.13 [+7.62, +8.64] |
| 10–20 | 20.64 | 14.71 | −5.93 [−6.89, −4.97] |
| 20–30 | 19.40 | 21.51 | +2.11 [+1.02, +3.21] |

For each of the four pairs, interpolate cumulative process CPU at the window boundaries and divide the difference by ten seconds. Using the neighboring polls as bounds preserves the sign in every pair and window. The change shifts the timing of CPU service. Identifying *which* judgments moved requires markers for the same logical progress on both runs. Isolating how much earlier release contributed to the finish requires varying release time with the rest of the implementation fixed. [Source samples for the window estimates](evidence/ns-cpu-windows.csv)

A later pipeline experiment distinguished faster input from earlier computation. On the original 7,856,803,652-byte Navier–Stokes export, workers could request a fresh batch after exhausting the published work. Four balanced pairs on 24 logical CPUs finished in **34.59 → 30.44 seconds**, a change of −12.01% [−14.40, −9.55]. The last input transfer happened **4.45 seconds later** [+4.02, +4.87]. Wall time after that transfer fell **8.60 seconds** [7.78, 9.42]. The intervals use paired run blocks and poll-bracket midpoints. Process CPU fell 1.75% [1.02, 2.48]. Each arm accepted all 747,561 declarations with identical charged work. Its portable peak rose 4.25% to 14,367,282,239 bytes. [Eight runs, poll brackets and executable identities](evidence/ns-refill-windows.csv)

**Could the later input boundary alone explain the extra CPU service measured there?** At most 24 CPU-seconds can accrue per additional wall second. Within each pair, subtract the largest possible service in that extra interval from the smallest observed increase at the two input boundaries. Even using opposite ends of the polling brackets, the candidate had accumulated at least **40.0, 56.3, 55.4 and 54.1** more CPU-seconds by the parent's last-read time. The longer read interval alone cannot account for the difference. Some earlier service could have paid for extra copies or synchronization. Count completed proof jobs at that common time to distinguish useful progress from overhead. The comparison measures one revision of the online-publication prototype. Separate repeats of a known-valid 4,302-declaration proof at the same worker width exposed schedule-dependent peak charges of 35,972,778 and 36,955,786 bytes. Test whether that difference changes the verdict on proofs near a memory limit. [Matched schedule control](evidence/refill-schedule-control.csv) · [Original phase observations](evidence/ns-refill-windows.csv) · [Saidi et al. on dependencies in overlapping stages](https://tnm.engin.umich.edu/wp-content/uploads/sites/353/2017/12/2009.6.End-to-end_performance_ISCA.pdf)

To test transfer, we fixed one Arena input of 1,559,685,706 bytes (SHA-256 prefix `632943fca6795d48`) and the same two source inventories on both machines. Compare one proof worker, which disables early publication, with eight, which allows it. Give each width four adjacent, order-balanced pairs and score elapsed time separately by width and host. A difference at one worker calls for investigating build layout, training or run conditions. A larger saving at eight would support a benefit when the pipeline can activate. A difference between operating systems at the same width still leaves hardware and toolchain effects entangled. The full Linux suite is a separate endpoint with several active files. The 24-worker Windows discovery runs used automatic workers and single-pass mode. The common input uses explicit worker counts through the ordinary CLI. [Input revision](https://github.com/leanprover/lean-kernel-arena/blob/0dd088221d2a36ce0479ee4652ca35a09a16cb97/tests/navier-stokes-euler.yaml) · [Pearl and Bareinboim on which causal relationships transfer](https://arxiv.org/abs/1503.01603)

### Which program actually ran first?

Reconstruct a reversed block from the executable back to its build and forward to its report. Check the input hash, process identity and a result that should follow the executable through a reversal. This catches an error that more pairs can make harder to see.

In a Windows comparison of projection substitution (`d377420`), the raw recorder called the first file `control-0` even when the candidate ran first. The block summary used the actual executable. Joining the raw files by name would compare the second position with the first, giving a wall change of −0.18% [−1.29, +0.95] and **identical mean work**. Joining the very same eight records by raw trace digest and executable gives the following result.

| Original Navier–Stokes, Zen 3, 24 logical CPUs | Parent | Projection substitution | Paired change |
| --- | ---: | ---: | ---: |
| Wall seconds | 40.375 | 40.146 | −0.57% [−1.08, −0.05] |
| Process CPU seconds | 533.754 | 528.215 | −1.04% [−2.57, +0.51] |
| Charged work | 29,042,004,614 | 28,980,887,261 | −0.21%, identical in each block |
| Peak managed bytes | 16,985,668,090 | 17,053,052,643 | +0.40%, identical in each block |

Each binary accepted all 747,561 declarations. Work and peak each followed the executable through both reversals. The candidate finished earlier in each of these four pairs. The CPU interval allows an increase, and work covers many operations, so the table alone cannot attribute the saving to fewer selector evaluations.

**Where did the unused capacity occur?** The candidate averaged 13.16 busy CPUs [13.02, 13.29]. From the first poll through the last poll before the thread count reached 24, it averaged 0.997 [0.995, 0.999] for 14.48 seconds [14.46, 14.51]. This observed interval alone accounted for 76.53% [75.46, 77.59] of the unused processor time. Between the first and last polls with at least 24 threads the process used 21.46 CPUs [21.32, 21.59]. Improving balance only during that interval misses most of the opportunity. Identify when work can safely become available during input. Thread counts alone cannot tell us when a proof became ready.

The [four order-balanced pairs](evidence/ns-projection.csv) use the original 7,856,803,652-byte input and single-pass checks. For each run divide CPU seconds by elapsed seconds within an interval. To get its fraction of unused capacity, divide `24 × interval seconds − interval CPU` by `24 × wall seconds − process CPU`. The first rise to at least 24 threads fell between polls at most 270 ms apart. The early calculation ends at the earlier poll and omits time before the first sample. Intervals use whole blocks, with log ratios for paired changes. The recorded source inventories match the compiled Rust sources, build script and Cargo files of `d377420` and its parent.

### Separate a pipeline effect from run order

The first Intel comparison used the two experimental source inventories from the Windows study. Every process checked its input afresh. We compared elapsed ratios within blocks and divided the eight-worker ratio by the one-worker ratio in each block. A benefit from activating the pipeline predicts a ratio below one.

| Intel Linux workload | Pairs | Parent mean | Refill mean | Paired change, 95% interval |
| --- | ---: | ---: | ---: | ---: |
| Arena Navier–Stokes–Euler, one worker | 4 | 64.87 s | 64.94 s | +0.10% [−0.50, +0.71] |
| Same export, eight workers | 4 | 19.94 s | 18.36 s | −7.98% [−22.77, +9.64] |
| Ordinary suite, all 278 exports | 2 | 170.67 s | 171.65 s | +0.57% [−2.15, +3.37] |

The ratio of ratios gave **−8.08% [−23.04, +9.79]**. At eight workers, running the prototype first gave changes of −12.79% and −19.08%. Running it second gave +2.13% and −0.53%. Several pairs lost adjacency when another experiment got the CPU between arms. The longest gap was about 518 s, estimated from receipt times less the second run’s duration. An interruption left one unmatched one-worker control at 77.08 s. We restarted that pair and retained all completed pairs. These observations warrant checking run history before attributing the difference to overlap. [All 24 measurements, order and counters](evidence/refill-intel.csv)

The whole-suite comparisons include two separate pairs under hardware counters. Retired instructions changed by +0.0036% [−0.0072, +0.0143]. All eight full runs matched 162 accepts and 116 rejects, and charged the same work per input. The parent’s peak charges were stable. **Nine inputs had different peak charges across repeats of the prototype**, with the largest range of 444,512 bytes on Std. Check near-limit inputs before adopting this scheduling policy. [Peak charges in bytes](evidence/refill-peak-ranges.csv)

**Can the design separate the effects we want to estimate?** We ran the same eight-worker export 16 times without releasing the machine between checks. With A for parent and B for refill, the randomized quartet order was AABB, BAAB, BBAA, ABBA. At each of positions 2, 3 and 4, the four quartets cover each transition AA, AB, BA and BB once. Compare the two runs in each quartet that followed the same build. For example, take positions 2 and 3 of AABB, then 3 and 4 of BAAB. [All runs and selected pairs](evidence/refill-history.csv) · [Crossover designs and carryover](https://online.stat.psu.edu/stat509/Lesson12)

Those four paired log ratios give **−3.46% [−7.25, +0.49]** elapsed and **+2.65% [+1.95, +3.36]** child CPU (95% intervals). The prototype used more CPU in every pair. The elapsed interval still includes zero. There is a trap in the design. The selected pairs balance order overall, but after A they always compare A first and after B they always compare B first. We caught this by writing out the transitions. The pairs cannot distinguish a predecessor-specific response from a position effect. To separate them, put the same predecessor immediately before *each* arm in both orders, for example AAAB and ABAA for predecessor A. Balance the corresponding B sequences too. Longer-lived effects need a longer history or a measured return to baseline.

### Did the effect change between hosts?

We completed the same one-worker and eight-worker comparison on Windows Zen 3. The two executables match those in the original Navier–Stokes study. The input here is the smaller Arena Navier–Stokes–Euler export shared with Intel. All 16 runs accepted all 126,468 declarations. Each width had four adjacent pairs in alternating order. Intervals below use the four paired log ratios and a two-sided 95% Student interval. [All Windows observations](evidence/refill-windows.csv) · [Matching Intel observations](evidence/refill-intel.csv)

| Windows, same export and ordinary CLI | Parent mean | Refill mean | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed, one proof worker | 44.645 s | 45.100 s | +1.02% [+0.71, +1.32] |
| Elapsed, eight proof workers | 9.452 s | 8.823 s | −6.66% [−7.21, −6.11] |
| Process CPU, eight proof workers | 59.965 s | 61.184 s | +2.03% [+1.68, +2.38] |
| Managed peak, eight proof workers | 6.073 GB | 6.214 GB | +2.33% [+2.32, +2.33] |

With early publication disabled at one worker, the prototype still cost an extra 1.02% in elapsed time. At eight workers the checker finished earlier while consuming more CPU. The prototype's peak varied by 655,296 bytes across repeats. The elapsed result warrants investigating overlap. The CPU and memory results matter when several files compete on one host.

**Compare the effects directly.** In each block divide the refill-to-parent elapsed ratio at eight workers by the same ratio at one. This tests whether the relative cost changes with width. Windows gave −7.60% [−8.25, −6.94] and Intel gave −8.08% [−23.04, +9.79]. Only one interval excludes zero. Dividing the Windows estimate by the Intel estimate on the ratio scale gives **+0.52% [−21.12, +28.10]**. These data allow substantial differences in either direction. More precise measurements on Intel would narrow the comparison most.

To reproduce the last interval, take a 97.5% interval on the four log ratios of ratios from each host (three degrees of freedom, critical value 4.177 rounded up). Subtract opposite endpoints, exponentiate and subtract one. The Bonferroni bound gives at least 95% joint coverage under the two interval models. Run order, unequal interruptions, sampling overhead and different builds remain possible sources of bias. Changing width also changes contention. Vary publication in a single executable before attributing the effect to a particular queue operation. [Gelman and Stern on comparing estimates](https://sites.stat.columbia.edu/gelman/surveys.course/GelmanStern2006.pdf) · [NIST on simultaneous intervals](https://www.itl.nist.gov/div898/handbook/prc/section4/prc473.htm)

## Evaluate the investigation

Save a short record **before** learning the result. Include the decision, the two most plausible explanations, the observation on which they disagree, a plausible range for its effect and the endpoint, and what each outcome would change. Add the result and the first link in the prediction that failed. A predicted range for a future run and a confidence interval for a mean describe different uncertainties. When enough comparable forecasts accumulate, assess both prediction error and interval width. Broad ranges that encompass every outcome give little direction. [Gneiting and Raftery on evaluating forecasts](https://sites.stat.washington.edu/raftery/Research/PDF/Gneiting2007jasa.pdf)

Occasionally compare the current and proposed screening methods on the *same* next candidates. Record both rankings before the full result. Spend part of the confirmation budget on disagreements and on a prospectively sampled, semantically valid candidate that both would have passed over. Otherwise only promoted candidates get a measured endpoint and the cost of false negatives stays unknown. Include neutral findings, abandoned candidates and machine time. Ask which method avoided a wrong engineering decision, what it cost to find out, and whether an independent batch repeats the result. Where a proxy repeatedly predicts the wrong mechanism, change the question or the experiment that admits candidates. [Selective labels](https://www.cs.cornell.edu/home/kleinber/kdd17-selective.pdf) · [Empirical evaluation in programming languages](https://www.sigplan.org/Resources/EmpiricalEvaluation/)

In 38 archived Intel comparisons, the first full-suite pair and the reversed pair disagreed on the **direction of elapsed change in 21 cases**. They disagreed on the direction of the instruction change in two. The median absolute difference between the two elapsed percentage changes was 4.42 percentage points (middle half 2.38–8.00). Eligibility required four distinct runs, two fixed executable hashes, identical recorded settings across the runs, eight file jobs, 278 correct outcomes in every run and at least 95% instruction-counter coverage. In all 38 comparisons the parent preceded the candidate in block one and followed it in block two. Seventeen comparisons shared blocks with other candidates. The candidate finished faster in 12 first blocks and 27 second blocks. The first instruction change predicted the direction of the second elapsed change in 24 cases. Always predicting the more frequent second outcome would agree in 27. These are counts for this selected cohort. Ordering, period and shared baselines limit what they say about the underlying speedups. In the next batch, assign the starting order independently before the runs, use the runner’s `--candidate-first` for that assignment, and check the forecasts against fresh confirmations. [Measurements for all 38 comparisons](evidence/arena-repeatability.csv)

## Design references

1. **Choose a decision and a rival.** Write down what you would implement under each explanation. Prefer a cheap observation that could eliminate a whole family of changes. If every plausible result would lead to the same action, investigate the assumption on which that action really depends. Judge a probe by the cost of a wrong decision it could prevent and the time it occupies on the measurement host. [Abseil on estimating an optimization](https://abseil.io/fast/90) · [Hay et al. on the value of selecting a computation](https://arxiv.org/abs/1207.5879)
2. **Intervene on the proposed cause.** Predict a change in an intermediate quantity and in the endpoint. An eligible case should exercise the mechanism. A similar ineligible case shares the surrounding traffic and exposes unintended effects. A known perturbation, such as a measured delay at the final awaited boundary, checks that the observer can detect an effect of the proposed size. An insensitive control gives little information. A sampled profile or virtual speedup can guide the intervention. Confirm with an ordinary implementation and its costs. [Coz causal profiling](https://arxiv.org/abs/1608.03676) · [Lipsitch et al. on negative controls](https://pmc.ncbi.nlm.nih.gov/articles/PMC3053408/) · [Deng and Shi on metric sensitivity](https://exp-platform.com/Documents/2016KDDMetricDevelopmentLessonsDengShi.pdf)
3. **Test the competing pathway.** If publication and allocator policy both affect object lifetimes, run parent, publication alone, allocator alone and both in short randomized blocks on a representative export. Compare the allocator effect with publication enabled and disabled. The difference of those two effects on the log-time scale estimates their interaction. For scheduling changes also force an early and a late handoff on the same binary. Compare the first verdict, charged work and peak capacity. If the peak depends on scheduling, test whether the same input can cross a resource limit and change its public outcome. [NIST factorial designs](https://www.itl.nist.gov/div898/handbook/pri/section3/pri333.htm) · [NIST randomized blocks](https://www.itl.nist.gov/div898/handbook/pri/section3/pri332.htm) · [Loom for testing Rust concurrency](https://docs.rs/loom/latest/loom/)
4. **Locate a failed prediction.** If eligible work was rare, revise the workload model. If the intended operation disappeared but CPU service stayed high, account for fallback, copying or replacement work. If service fell and the finish stayed fixed, rebuild the critical path and check the uncertainty in elapsed time. When several explanations still fit, record the unresolved alternatives and what would separate them. This lets the next iteration begin with the unanswered question.

Use the same questions when reading a paper, engineering report or library implementation. Identify the baseline, the cost its authors removed, the conditions that made that cost important, and a case where the mechanism should lose. Seek evidence for the rival as well. A complexity bound constrains growth under stated assumptions. A trace reveals how often the relevant case occurred. Source code reveals what the implementation actually paid. Convert those findings into one discriminating experiment on the checker. Predicting a combined speedup requires a common baseline and an estimate of the work the changes share. [Kitchenham, Dybå and Jørgensen on evidence-based software engineering](https://cms.simula.no/sites/default/files/publications/SE.5.Kitchenham.2004.pdf)

## Run and record

From the repository root, set `PARENT` and `CANDIDATE` to the two checker executables. The first command gives the event names supported by this processor. The suite command uses the runner's default CPU allocation. Add the measured allocator environment to both arms when comparing with a tuned baseline.

```sh
perf list
python3 scripts/bench/arena.py --baseline "$PARENT" --checker "$CANDIDATE" \
  --exports target/arena-corpus/exports --results target/arena-corpus/results.json \
  --pairs 4 --events instructions:u,cycles:u --allow-accounting-changes \
  --output target/arena-pair.json
```

For a mechanistic experiment add `--case NAME` for each selected local case. For an ordinary endpoint run omit `--events`. For Linux stacks on one original export, an example is `IN="$EXPORT" perf record -F 99 -g --call-graph dwarf -o target/one-proof.data -- "$CANDIDATE"`. Inspect the recording with `perf report -i target/one-proof.data` and check unwinding coverage. A separate scheduler capture or Windows ETW session can reveal idle phases invisible to a CPU sample. The runner documents supported events, cache counters and the separate hash-verification phase. [Runner instructions](README.md)

In each performance commit give the mechanism and its correctness argument, the exact parent and candidate, host, run order, pair count and interval method. Include one local result that exercises the path and a full-suite result. Give absolute times, instructions, memory traffic or capacity with units, relative changes and uncertainty. State which counters were available. Include failures or inconclusive results and the status of each independent workload. Keep signed fixtures and a reproducible command for the next engineer.

For example, the integer-power comparison in `b3fc123` reduced instructions on generated power comparisons by 1.45% (95% CI −1.45% to −1.44%, four pairs). The full suite instruction change was −0.062% (−0.069% to −0.055%, two pairs), while the elapsed change was −1.22% (−52.25% to +104.34%). Original Navier–Stokes elapsed changed by +0.12% (−0.94% to +1.19%, four pairs). The power-specific mechanism and the suite-wide instruction effect were both measurable. An end-to-end time improvement remains unresolved. Use the next run to investigate the largest remaining interval on the critical path.
