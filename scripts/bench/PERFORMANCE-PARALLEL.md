# When one proof outlasts its worker team

**The checker can become serial twice.** A worker can keep running after its peers finish. A failed fast check can then send the proof to an independent serial attempt. Adding more work to the ordinary queue cannot help once that queue empties.

For the current declaration scheduler, see [which checks can run in parallel](#can-one-scheduler-handle-both-arguments-and-binders)
and [where the workers waited](#where-the-time-went).

## Reproduce the expensive judgment

The 96 GiB [Zen 3 timeout](https://github.com/SaveTheRbtz/kefir/blob/719654574c4d3f37a14dde54f7a9d24089b07961/scripts/bench/evidence/zen3.json#L876) on `376c695` gave a lower bound of 44,462 seconds and no verdict. That process averaged about 1.12 logical CPUs out of 24. It did not identify its current declaration. An [earlier storage investigation](PERFORMANCE-LIFETIMES.md) independently located a problem at declaration 533,001, `GlobalTheory.ArcQ.isArcFr_eq_of_overBase`. Use that as a test of the mechanism. Success on the reduced input cannot establish where the timed-out process stopped or that GRH will finish.

On Zen 3, check the original declaration and its dependency closure from scratch with `--single-pass --axiom-policy=allow-all-declared-axioms`. The closure contains 89,847 declarations in 19,847,855 records, occupies 1,069,088,596 bytes and has SHA-256 `c7594750486651feeafeead6ea7706c6871b50465923bf39188fcc22df608fc9`. The proof to watch is last. The negative control changes the final judgment, with digest `25f5ddb39bd2ec2d7f5836236a14356dee5d6ad4cd85a421fae0eceeb7248633`.

* The original 16 GiB diagnostic (`diag533`) saw 24 [active threads](evidence/parts-activity.csv) at 6.13 s, then one from 8.17 s through the stop at 146.7 s. “Active” means over 200 ms of CPU since the previous poll about two seconds earlier, among threads still alive. Counts can include multiple generations and omit short-lived threads.
* One of 81,966 pending declarations needed repair. Both the worker and the serial retry reached the 2²⁸ step allowance, at 268,435,728 and 268,438,645 steps. This is the positive-only kernel's local limit. A miss makes another route responsible for the judgment.
* Raising only that allowance to 2³⁵ (`long533`) hit the worker's storage bound at 469,695,405 and 830,101,463 steps. The serial repair could now finish at 1,459,107,083 steps. This one check took 33.75 s. A larger local allowance can still leave a single worker doing the expensive part.

## How much parallelism helps?

The [diagnostic observations](evidence/parts-closure.csv) used Rust 1.95, Windows GNU, Zen 3, O2, ten codegen units and introspection. These ran at below-normal priority during separate build work. The following 96 GiB groups are exploratory, unpaired means ± 95% Student intervals. Use separate optimized PGO runs for release comparisons.

| Diagnostic | Runs | Wall (s) | CPU (s) | Parallel repair (s) | Total / largest worker steps |
| --- | ---: | ---: | ---: | ---: | ---: |
| Longer worker attempt (`cap96`) | 3 | 17.67 ± 0.27 | 77.35 ± 1.19 | — | — |
| Group by source position (`partwide96`) | 3 | 15.67 ± 0.26 | 93.41 ± 0.50 | 6.77 ± 0.34 | 3.14 |
| Split at shared subterms (`dagwide96`, grain 3,365) | 5 | 13.93 ± 0.17 | 107.76 ± 1.55 | 5.06 ± 0.12 | 6.68 |

For the last group, divide the 80,749 new source positions by 24 workers and round up. The walk visited 33,709 rows and selected 197 split points. The [worker step counts](evidence/parts-lanes.csv) quantify imbalance in this phase. Steps have unequal costs, and the ratio includes repeated work. Cutting much more frequently, at 141 rows, cost 23.49 and 26.18 s, over 320 CPU-seconds each. More workers can be busy reconstructing the same context. The input-derived grain avoids that extreme here. These trials cannot establish that this choice is optimal elsewhere.

## What the checker now requires

The [batch](../../src/check/environment/frozen.rs) joins before a costly missed judgment can use the whole configured team. A worker still yields on the ordinary local limit. A [retained serial attempt or a partition](../../src/check/environment/kernel.rs) can renew a window only with enough work headroom and more entries holding **checked** inferences. Charge the scan. Keep the mandatory work limit.

The [partition plan](../../src/check/environment/kernel/parallel.rs) counts a new source row once and propagates a split through every occurrence. A source slot decides ownership only. The team borrows frozen declaration columns and original syntax. Workers have private bindings, levels, values, caches and budgets. A shared negative lookup bit in an early experiment made charges schedule-dependent. Its replacement starts cold on each worker.

* Each worker checks the declared type and rebuilds the enclosing contexts. It verifies the domain of a lambda and the type and value of a let before entering the body.
* Walk applications in argument order. An actual argument can instantiate the next dependent domain while its typing obligation runs on another worker. Every assigned argument and every result comparison must succeed before the team can certify the declaration. No speculative result escapes a worker.
* Account for worker work and simultaneous capacity. Failed positive checks still need the ordinary verification path. Tests corrupt the binder, let, left and right subproofs and final result independently with 2, 3, 5 and 11 workers.

## Where did the Zen 3 threads stop?

Use the same optimized `950ee69` Windows image with synthetic PGO, fat LTO and a 96 GiB managed limit. Switch between one proof thread and the automatic limit of 24 on the strict 89,847-declaration subset above. The [four pairs](evidence/zen-parts-closure.csv) used auto first, one first, one first, auto first. All eight checked the full subset. Means and paired log changes have 95% Student intervals. The working set uses the OS peak and the median of 50 ms samples. Instructions include system work in checker slices.

| Metric | One thread | Automatic | Paired change |
| --- | ---: | ---: | ---: |
| Wall (s) | 39.59 ± 0.31 | 10.61 ± 0.23 | −73.20% [−73.82%, −72.56%] |
| Instructions (billions) | 198.58 ± 0.06 | 273.61 ± 0.14 | +37.78% [+37.68%, +37.88%] |
| Peak (GiB) | 1.2524 ± 0.0003 | 4.71 ± 0.12 | +276.1% [+266.5%, +285.9%] |
| Median (GiB) | 0.449 ± 0.002 | 1.061 ± 0.010 | +136.2% [+134.4%, +138.1%] |

One automatic check of the wrong final judgment rejected after 89,846 declarations in 47.29 s. Failed attempts can still require a serial check. Keep that control out of the positive timing series.

A separate [ETW recording](evidence/zen-parts-threads.csv) saw 89.98 scheduled seconds in 10.730 s, averaging 8.39 of 24 logical CPUs. All events matched with zero reported losses. Of 167.54 unused logical CPU-seconds, only 5.39 coincided with visible ready demand. Three intervals account for nearly all remaining shortfall.

| Time (s) | Spare CPU-s after ready work | Evidence from thread lifetimes |
| --- | ---: | --- |
| 0–2.081 | 47.83 | One sustained thread before the first team starts |
| 4.113–6.969 | 54.11 | Threads 5–28 started together. The last finished 1.90 s after its nearest peer. |
| 7.455–10.730 | 59.50 | Threads 29–52 started around 6.967 s. Half had finished by 7.529 s. The last ran for 3.70 scheduled seconds. |

These are observations of one recording. The clusters match the sequence of the declaration pass and the cooperative retry. ETW records scheduling, so establishing which obligations ran on the last worker still takes a named trace. Focus first on the serial prefix, repeated computation in the failed first attempt, and uneven work after the split. Waking workers faster can address only a small fraction of this trace. The subset cannot establish that the full GRH check finishes.

## Where does the full GRH run spend its serial time?

The first 96 GiB run of `950ee69` on the 5900X started at 22:22:49 UTC on December 13. One 60 s interval averaged 21.51 logical CPUs. By 22:31:49 the latest minute averaged 1.00. Windows reported 61,570,595,788 bytes read by the process, equal to the input length. An external [live recorder](README.md#inspect-a-running-windows-checker) took [five eight-second windows](evidence/zen-parts-live.csv) from that same optimized process.

| UTC start | CPU samples | Enclosing structural comparison | Enclosing stack push | Both as % of samples |
| --- | ---: | ---: | ---: | ---: |
| 22:37:23 | 8,004 | 2,204 | 2,000 | 52.52% |
| 22:38:47 | 8,001 | 2,389 | 2,137 | 56.57% |
| 22:43:11 | 8,004 | 2,015 | 1,703 | 46.45% |
| 23:32:25 | 8,000 | 2,492 | 2,240 | 59.15% |
| 23:57:48 | 8,012 | 1,902 | 1,672 | 44.61% |

Only one checker thread ran in each window. The numbers of logical CPUs it used were 5, 5, 3, 15 and 4 respectively. Counting those lanes as concurrent workers would overstate parallelism. In the viewer, select **Enclosing function** to group inlined callees under their containing function. Switch back to **CPU time** to see the corresponding inlined source locations. The duplicate scan and the insertion in [the comparison stack](../../src/check/environment/normalization/full/positive.rs) stand out.

The percentages include samples outside the checker image in the denominator. These ranges describe correlated observations of one process. They give neither a run-to-run interval nor the identity of the declaration. A CPU sample in the comparison path also cannot tell whether the comparison was necessary or whether another attempt already did the same work. A subsequent experiment must check those alternatives. Treat this run as profiled when comparing elapsed times.

## Which comparison is running?

For a second set of [live recordings](evidence/timeline-grh-stacks.csv), enable [call stacks](README.md#which-caller-reached-the-hot-instruction) on the same process. Use the enclosing function to identify the caller and the inline location at its return site to distinguish calls from within that function. Include only samples whose timestamp, thread and instruction pointer match a recorded stack. Keep **all** profile samples in the percentage denominator, including those outside the checker.

| Start UTC on Dec 14 | Samples | Matched | Body in serial repair | Initial structural comparison inside that path | Share of all samples |
| --- | ---: | ---: | ---: | ---: | ---: |
| 00:26:46 | 6,014 | 5,576 | 5,576 | 3,594 | 59.76% |
| 00:27:36 | 7,102 | 6,618 | 6,618 | 4,326 | 60.91% |
| 00:32:01 | 6,306 | 5,877 | 5,877 | 4,007 | 63.54% |

The call sites in `950ee69` narrow the diagnosis considerably.

1. [Pending::repair](../../src/check/environment/frozen.rs) runs after the worker join. This path has reached ordinary verification. An expensive miss can try a split check first, but the stack cannot distinguish an unsuccessful retry from one that never ran.
2. [Ordinary::check](../../src/check/environment/validation.rs) called `infer_at` at line 355. That is the inference of the **value**. Checking the declared type and comparing the inferred type against it have different call sites.
3. [The comparison driver](../../src/check/environment/normalization/full/comparison.rs) called `compare_structure` at line 475. That is the initial identity test before normalization. An optimization confined to comparing final normal forms would miss it.

Each recording saw just one thread scheduled. These correlated snapshots of one check cannot identify which declaration missed, measure how often the same pair recurs or show how long the full check takes. A useful next diagnostic is to label the missed job, distinguish a bypassed split from an exhausted worker and test the exact job in isolation with the same frontiers. An available proof worker cannot take over an ordinary comparison carrying live binders just by taking another queue entry.

## Does the serial interval persist?

The [96 GiB run of `63502e2`](https://github.com/SaveTheRbtz/kefir/blob/b07c2288553cb8d549500c5be1df6f68c428c8c1/scripts/bench/evidence/zen3.json) timed out at 3,600 s. The runner stopped that checker and cancelled its three remaining repetitions. For the same process, [three external observations](evidence/zen3-grh-service.csv) record Windows process age, accumulated CPU time, thread count and working set. Divide consecutive changes in CPU time by changes in age. The two intervals, from minutes 25.9 to 35.9 and 35.9 to 55.5, averaged **0.999 and 0.996 logical CPUs** out of 24. Each sample saw two live threads. Neither thread counts nor cumulative CPU time identify which thread was computing or what it was checking.

These observations come from one optimized PGO and fat LTO process. There is no run-to-run interval or completed check. The peak at the last observation is a lower bound on peak usage. Keep these observations separate from the completed-run metrics in the README.

## When do additional proof workers duplicate most of a check?

**Follow the last workers through the retry.** A separate diagnostic build of `63502e2` on Windows recorded 78 expensive misses in a full GRH check. The first reverse-order retry was declaration 990,216, `UpperTheory.HeckeLevelFrameExistence.CF.rl_ktypes`. The original timed-out process had no declaration markers. These observations identify a failure mode without assigning that process to this declaration.

| Live ETW slice | Wall (s) | Scheduled (CPU-s) | Samples | Selected stack |
| --- | ---: | ---: | ---: | --- |
| Two remaining partitions | 6.003 | 12.004 | 12,004 | 10,359 under `defeq_with` |
| Entry to fallback | 8.007 | 8.006 | 8,007 | 6,874 under `infer_at` |
| Later fallback | 8.015 | 8.014 | 8,015 | 7,584 under `infer_at` |

The [three windows](evidence/dag-windows.csv) come from a single diagnostic, stopped after about 562 s. Use [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/88b5806306a8bbf774ea8531ba87439b13bd335f) with stacks. A thread already running at the start may never switch out during a slice. The trace includes service between its first and last supported samples. Count recursive frames once per sample. These are overlapping call paths. None is a separate benchmark trial.

The source range held 2,869 positions. The partitioner visited 214 at a grain of 120. Of 24 workers, 22 finished after 1,131 steps each. Two exhausted their private storage after 6.98 and 7.00 billion steps. The retained retry reached 7.78 billion steps. It had 2,334,258 checked inferences at two successive reviews, so the second stopped it. The fallback's first 421,858 nontrivial identity walks made 805,306,416 visits. Only 53,948,643 visits were in successful walks. No pair failed admission for lack of space. A larger pair table would address a different problem.

### Test the two explanations separately

Keep all the dependencies and proofs of that declaration in a strict 507,306,382-byte export. It has 9,447,652 records and 63,075 declarations. The reduced input reproduced the same partition width, visits and grain. Both owners exhausted storage and the serial attempt stopped after 3.49 billion steps.

1. **Could one check progress past a long comparison?** The [kernel](../../src/check/environment/kernel.rs) still reviews after 2²⁸ steps. Only a growing count of checked inferences earns another window. Previously the window was fixed. Now it can grow to the number of steps already allowed if both it and the scan fit the work ledger. Otherwise the original window must fit. Inherited entries and unchecked results earn nothing. The ordinary first pass still yields. This rule never certifies a premise.
2. **Are the two remaining checks independent?** A diagnostic with the local retry limit relaxed measured 35.57 and 36.03 billion steps inside the two argument checks. Walking the syntax showed that one argument contained the other. One graph with progress reviews needed 36.42 billion steps for the whole attempt. A second CPU can redo almost all the same work.

Compare [four order-balanced pairs](evidence/dag-closures.csv) of uninstrumented Windows O3, synthetic PGO and fat LTO images with 96 GiB. `owners` divides available storage among the owners with work. `joined` uses the ordinary serial retry. Both use growing review windows. The original `prior` timed out at the 210-second limit for this input. There is no measured speedup relative to that timeout.

| Shared proof | Two owners | Serial retry | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 134.22 | 127.76 | −4.82% [−5.90%, −3.72%] |
| Instructions (B) | 1,427.22 | 759.89 | −46.76% [−46.80%, −46.71%] |
| Peak (GiB) | 31.29 | 16.70 | −46.62% [−49.11%, −44.01%] |
| Median (GiB) | 14.54 | 7.47 | −48.65% [−48.82%, −48.49%] |

### Keep genuinely independent work

The [production plan](../../src/check/environment/kernel/parallel.rs) keeps the original split points. When the only cut starts at the root there is already just one owner. When a single cut propagates through ancestors, trace reachability from inside and outside the cut with two spare bits in each mark. Charge each visit, at most once per side. Repeated visits within one side do not count as sharing across the cut. If the two sides together have less than one grain of unshared rows, put all premises on one graph. With multiple origins keep the existing team. All checks, including the result conversion, still have to succeed.

On the strict input the two sides reached 195 and 211 rows with 192 in common. That leaves 22 independent rows. The much larger proof at 829,257 also had one cut origin, but 30,776 rows on one side and 730 on the other with no overlap. Counting origins alone would serialize that proof. A second control, the 89,847-declaration export above, has several distinct origins.

On the shared proof, the production build (`dag`) accepted all four checks. Mean wall time was 126.44 ± 1.10 s, instructions 751.16 ± 0.04 billion, peak 16.690 ± 0.001 GiB and median 7.356 ± 0.007 GiB. These are separate observations. Use only the paired ablation to compare one owner with two. The serial control entered the kernel through a different path.

On the independent proof (`split`), use the four pairs against `63502e2`. Wall time moved from 10.23 to 10.18 s, −0.43% [−0.93%, +0.08%]. Instructions changed +0.010% [−0.029%, +0.048%] and peak −0.16% [−0.49%, +0.17%]. The wrong final judgment (`bad`) still rejected after 89,846 checked declarations. That single negative has no interval. All Windows controls used `--single-pass` and automatic workers. Intervals here and below are two-sided 95% Student intervals on means or paired log ratios.

### Does this affect the full Intel check?

Compare `63502e2` (A) with `2c73254` (B) on the i5-10210U. Both used native O3, synthetic PGO, fat LTO, mimalloc and automatic parallelism. Use four order-balanced direct pairs for elapsed time, CPU time and summed RSS sampled every 100 ms. Measure user instructions in separate pairs, four on [Std](evidence/dag-std.csv) and two on [all 278 Arena exports](evidence/dag-arena.csv). Each full check returned 162 accepts and 116 rejects. Every work and managed peak charge matched. The largest was 5,860,586,130 bytes.

| Workload | Metric | A | B | Paired change [95% CI] |
| --- | --- | ---: | ---: | ---: |
| Std | Wall (s) | 6.57 ± 0.20 | 6.71 ± 0.33 | +2.11% [−4.55%, +9.23%] |
| Std | User instructions (B) | 58.9495 ± 0.0023 | 58.9492 ± 0.0009 | −0.0005% [−0.0035%, +0.0025%] |
| Std | Peak RSS (GiB) | 2.92 ± 0.05 | 2.97 ± 0.08 | +1.85% [−0.12%, +3.85%] |
| Arena | Wall (s) | 149.73 ± 2.07 | 146.22 ± 2.86 | −2.35% [−5.36%, +0.76%] |
| Arena | CPU (s) | 1,076.56 ± 2.75 | 1,074.11 ± 3.72 | −0.23% [−0.51%, +0.06%] |
| Arena | User instructions (B) | 1,640.53 ± 0.07 | 1,640.53 ± 0.21 | −0.0002% [−0.0088%, +0.0085%] |
| Arena | Peak RSS (GiB) | 10.21 ± 0.28 | 10.05 ± 0.50 | −1.54% [−8.33%, +5.74%] |
| Arena | Median RSS (GiB) | 7.07 ± 0.12 | 6.96 ± 0.24 | −1.64% [−6.23%, +3.18%] |

The gain on the shared proof does not establish an Intel speedup. Even if all eight logical CPUs stayed busy at the same service rate, B would take 134.26 ± 0.46 s. The one-minute target allows 480 CPU-seconds, less than half the present work. [Use the full timeline](PERFORMANCE-DISCOVERY.md#which-parts-need-to-get-faster-together) to estimate whether a proposed change reaches enough of it.

### Does the full GRH check finish?

**No.** The [96 GiB Windows run](https://github.com/SaveTheRbtz/kefir/blob/4ee558a62d67174deb6e9388e866c41dd2f44434/scripts/bench/evidence/zen3.json) of `2c73254` reached the one-hour limit. The runner stopped the checker and cancelled three further attempts. The reduced proof's acceptance establishes a local improvement only.

The [120 external readings](evidence/dag-grh-service.csv) cover the first 3,572 s of this uninstrumented PGO and fat LTO run. Divide changes in process CPU seconds by elapsed seconds. Across the observed period the process averaged 4.02 of 24 logical CPUs. The average hides several returns to parallel work.

| Process age (s) | Mean logical CPUs in use | Working set at endpoints (GiB) |
| --- | ---: | ---: |
| 121–271 | 23.67 | 21.52 → 21.37 |
| 391–631 | 1.00 | 17.62 → 28.10 |
| 661–691 | 23.37 | 37.13 → 67.58 |
| 721–991 | 1.00 | 18.52 → 19.37 |
| 1,051–1,081 | 23.01 | 58.78 → 57.13 |
| 1,681–3,572 | 0.999 | 17.75 → 38.93 |

All 63 intervals in the last row averaged between 0.98 and 1.01 logical CPUs each. The process peak had already reached 81.35 GiB. This is one censored run with no confidence interval. The observations cannot identify the declaration, distinguish productive work from repeated reduction, or separate waiting for a peer from having no peer to wake. Capture the retry ordinal and live stacks in a separate diagnostic before choosing the next split.

## Can a busy proof team be doing the same work?

**Yes.** In one failed parallel attempt on GRH, 14 of 24 lanes had no exclusive typing obligation under the reconstructed plan. They still executed **58.44% of that attempt's kernel steps**. Later, with a single lane running, many samples showed long walks to recover bound variables. The two observations call for different changes.

### Separate parallel attempts from serial retries

Run the original GRH export on Zen 3 at 96 GiB with the checker from `2c73254`. Use a separate diagnostic image. Record the declaration ordinal at the beginning of each repair and the decision to start a serial fallback. For each plan log the range, visited rows, number of cut origins (one or several) and team size. At the end of each lane record its steps, storage charge, values, environments, inference entries and success flag. Also read process CPU time and working set about every five seconds. Keep these runs out of the README speed comparison.

[One diagnostic](evidence/repair-spans.csv) stopped after 2,700 seconds. From the first repair at 569.811 s to the last sample at 2,698.962 s there were 22 repairs. Of 13 planned teams, seven fell back. Nine other repairs went straight to the serial check. The intervals from those 16 serial markers to the next repair or last sample add up to 1,611.6 s. They can include work between repairs. No confidence interval is available for this single censored observation.

For declaration 989,170, the team ran from 882.761 to 953.486 s. External readings entirely inside the interval averaged 23.54 logical CPUs. The next 206.77 s, starting at serial fallback, averaged 1.00 CPU over the available readings. All 24 [parallel attempts](evidence/repair-lanes.csv) failed with 33,554,432 value rows each. A common row count alone cannot identify the failure reason.

### Who owned a premise?

Reconstruct [ownership](evidence/repair-owners.csv) using the original export's slot numbers. Walk the [same planner](../../src/check/environment/kernel/parallel.rs) in child order, recording its cut bits and verifying the visited count and split pattern. Starting at the root, propagate two multiplicities in descending slot order. A whole application has an owner. A prefix of a longer spine only routes arguments to that longer application. Pass both counts to split arguments as whole visits and to a split function application as prefix visits. A lambda or let passes the whole count into a split body. An unsplit body has its own owner. Shared premises still execute on every lane. Hash each exclusive site with the planner's multiplier and take the high word of the product with team size. The bit for lane `i` in `owner_mask` says that it could receive at least one exclusive premise. This is a static reconstruction. A lane can fail before reaching its first assignment.

* The 13 plans have 289 lanes. Of those, 95 had no exclusive assignment. Their 217,604,683,476 steps account for 32.31% of the 673,487,139,850 steps logged by those teams. These counts exclude the later serial retries.
* For 989,170 the root covers 144,647 consecutive slots, of which the planner visited 10,438. Of 61 whole visits to split rows, 44 are lambdas and four are lets. The remaining 13 owner sites reach ten lanes. Each of the 14 unassigned lanes ran 10,605,116,700 steps. One assigned lane did too. **Equal work counters alone would misclassify that lane.** Sum the steps where the mask bit is clear to get 148,471,633,800 out of 254,044,665,023.

With a single split origin, first apply the existing shared-prefix test. Then cap the team by the number of grains the walk reached, rounding up. With 24 available CPUs the grain for 989,170 is ⌈144,647 / 24⌉ = 6,027 rows, so ⌈10,438 / 6,027⌉ = 2 workers. Multiple independent cuts keep their team. Every exclusive obligation still belongs to exactly one lane, and a joint success still requires all parts. This changes per-lane work and memory allowances as well as replay. The paired measurements below estimate the combined effect. Reachable size is an estimate of useful parallelism, not a guarantee of equal time.

### What kept the serial lane busy?

Use [Proofiler](README.md#proof-timelines) on the [eight ETW windows](evidence/repair-windows.csv). Compare the sampled PC and its callers against `::env_at`. In two eight-second windows between the markers for 832,214 and 831,973 the lookup appeared in 6,374 / 8,011 and 6,566 / 8,005 samples. A later window after the 831,973 marker had 6,836 / 8,003. Each recorded just one running checker thread. Stacks overlap between predicates. Those proportions describe selected windows and cannot estimate the saving on a complete check.

A lookup at distance *d* follows *d* parent links in an immutable environment. Divide that distance by the width of a 64-bit support mask. A long-running attempt can remember 512 exact start and ancestor pairs in one 4 KiB page. Each hit replaces 64 dependent reads. A collision falls back to following the same parents. The root points to itself and the final lookup must still find a non-root binding. The mandatory charge stays *d* + 1. Short attempts and attempts without room for the page can walk the same path with no table. Release its charge before retaining a graph. `--cache-stats` reports these probes under `environment_ancestors` in a diagnostic build.

### Does either change shorten a check?

Run [three strict dependency closures](evidence/repair-closures.csv) on Windows with 96 GiB and all 24 logical CPUs. Each includes its original theorem bodies. Check with the single-pass options above. Use the [Zen 3 build and counters](README.md#zen-3-comparison) with fresh processes, no checker instrumentation and separate synthetic PGO training. Recheck the hashes before and after. Each arm must accept the same declaration count and return the same semantic report. Check resource charges separately. Run AB then BA, adding BA then AB for the shorter control.

These are paired changes in percent with two-sided 95% Student intervals on log ratios. Two pairs give just one degree of freedom. The intervals describe repeatability on these inputs, which guided the design. The absolute wall times below use arithmetic means ± 95% Student intervals. Windows counts include system instructions during checker time slices. Peak is the OS high-water mark and median uses 50 ms samples.

| Change and last declaration | Wall | Instructions | Peak | Median |
| --- | ---: | ---: | ---: | ---: |
| reach/533001 | −0.74 [−2.96, +1.53] | −0.006 [−0.023, +0.011] | +0.62 [−0.70, +1.96] | −1.04 [−2.73, +0.67] |
| reach/989170 | −16.90 [−23.35, −9.90] | −63.729 [−63.741, −63.717] | −53.54 [−57.43, −49.28] | +23.84 [+14.67, +33.76] |
| correct/832214 | −78.14 [−78.58, −77.70] | −48.609 [−48.652, −48.567] | +0.02 [−0.02, +0.07] | −5.97 [−7.10, −4.82] |
| paired/533001 | +0.96 [−0.33, +2.27] | −0.022 [−0.047, +0.003] | −0.12 [−0.70, +0.47] | −0.18 [−2.90, +2.61] |
| paired/989170 | −16.89 [−17.42, −16.35] | −62.779 [−62.800, −62.757] | −53.03 [−54.95, −51.04] | +22.05 [+15.72, +28.74] |

* **Team size alone** (`reach`) changes the planner on `2c73254`. The 989,170 check fell from 253.99 ± 7.77 s to 211.07 ± 10.61 s. The multiple-cut control, 533,001, used the same team. Its wall interval includes no effect.
* **Ancestor links alone** (`correct`) change the environment walk on the same parent. For 832,214 the 66,675 declarations took 179.78 ± 1.71 s before and 39.30 ± 1.16 s after. Both charged 52,264,040,666 work units. The managed peak rose by exactly 4,096 bytes. An optional page can leave less room for a later mandatory allocation near the budget.
* **Team size after adding links** (`paired`) tests the additional effect. On 989,170, with 81,640 declarations, time fell from 222.68 ± 8.28 s to 185.08 ± 5.69 s. Charged work fell from 318,065,455,996 to 105,629,332,972. OS peak fell from 66.83 ± 1.19 to 31.39 ± 0.75 GiB, while **median rose from 7.68 ± 0.25 to 9.37 ± 0.20 GiB**. The control again had identical charges across arms. Comparing different campaigns would discard the pairing.

### Can a deep lookup help when every requested index changes?

Generate a curried binary `combine : A → A → A`, a seed `a : A` and a definition taking *d* arguments of type `A`. Starting at the seed, wrap the result in `combine` applied to de Bruijn variable *d − 1 − ((i + j) mod (d/2))* and the previous result. Here *i* counts wraps from zero and *j* counts definitions from zero. Use 32,768 binders with 24,576 wraps for one definition. For the batch use 24,576 binders, 18,944 wraps and two definitions after 2,050 simple definitions of `a`. A bad seed of unrelated type `B` at the end of the deep chain still failed checking after 563,709,396 work units. In a separate diagnostic it hit the link table 3,842,577 times before rejection.

[Direct timings and separate PMU pairs](evidence/repair-depth.csv) on Intel compare the parent with the links alone. Use four direct pairs and two counter pairs per case, with the Linux build below and `--single-pass`. Report paired changes in percent with the same intervals. Peak RSS comes from `wait4`. Both accepted inputs kept their work charges. In the separate cache diagnostic the deep case reused 3,842,577 of 4,188,156 links. The batch reused 52,194,575 of 53,244,895.

| Input | Wall | CPU time | Instructions | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| deep | −39.45 [−44.86, −33.50] | −39.49 [−44.87, −33.58] | −27.6642 [−27.6648, −27.6637] | −0.43 [−0.63, −0.23] |
| batch | −37.10 [−38.11, −36.09] | −37.65 [−38.08, −37.23] | −24.2936 [−24.2938, −24.2933] | −0.12 [−6.37, +6.54] |

### Does this help the Intel minute?

The [Intel runs](evidence/repair-intel.csv) use the i5-10210U with eight logical CPUs, native O3, fat LTO, synthetic PGO, tuned mimalloc and automatic workers. Start fresh on all 278 original Arena exports. Check all input hashes and compare verdicts and receipts against the production build. Time and memory come from direct trials. Sample the sum of checker RSS every 100 ms for Arena. Use `wait4` for the peak of a single Std check. Measure user instructions separately with at least 95% counter coverage. The table gives paired changes in percent and 95% intervals.

* In `screen`, A uses the original planner and B changes only file scheduling. Keep two foreground files. Raise the 8 MiB threshold for assigning other files to the idle queue to at least the second-largest file's size divided by the six spare CPUs. C uses the original scheduler and the new team sizes alone. Use the order column to match each arm with A within each block. Only four blocks include C. Use four direct pairs for B and two for C on Arena, two counter pairs for both. Std for C uses six direct pairs and four counter pairs.
* In `link`, A uses the original planner and B adds the ancestor links. In `joint`, A has the links and B adds team sizing. Use four direct pairs and two counter pairs in each series. The A and B labels are local to each comparison.

| Change | Wall | CPU time | User instructions | Peak RSS | Median RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| screen/std/C | +1.83 [−1.55, +5.33] | −0.42 [−1.33, +0.49] | +0.0036 [+0.0001, +0.0070] | −2.94 [−9.33, +3.90] |
| screen/arena/B | −0.52 [−5.86, +5.12] | −0.28 [−4.26, +3.87] | −0.0001 [−0.0027, +0.0025] | +0.72 [−5.50, +7.35] | −0.07 [−2.89, +2.82] |
| screen/arena/C | +2.92 [−17.06, +27.70] | +0.31 [−0.39, +1.02] | +0.0001 [−0.0054, +0.0056] | −2.61 [−22.55, +22.47] | −2.77 [−24.48, +25.18] |
| link/std | −0.16 [−5.17, +5.11] | +0.08 [−2.36, +2.58] | +0.2461 [+0.2260, +0.2663] | +0.82 [−8.04, +10.53] |
| link/arena | −0.95 [−2.46, +0.58] | −0.56 [−1.06, −0.06] | +0.3043 [+0.3009, +0.3077] | +0.45 [−4.74, +5.93] | −0.53 [−5.34, +4.54] |
| joint/std | −2.08 [−9.54, +6.00] | +0.51 [−1.49, +2.55] | −0.0008 [−0.0195, +0.0179] | +0.96 [−8.90, +11.88] |
| joint/arena | +0.28 [−2.28, +2.92] | +0.13 [−0.16, +0.41] | +0.0006 [−0.0001, +0.0014] | +0.93 [−2.76, +4.76] | −0.63 [−3.84, +2.68] |

**No clear wall-time saving on Arena.** With the links (`e1b1dbe`), CPU time fell by 0.56% [0.06%, 1.06%] and branch misses fell by 2.31% [1.50%, 3.11%]. User instructions rose by 0.304% [0.301%, 0.308%]. The direct wall interval allows a small slowdown. Adding the reachable-work cap (`46480df`) left all 278 verdicts and charges intact again. The largest managed peak stayed at 5,860,586,130 bytes. Across the four final direct checks, mean elapsed time was **148.21 ± 3.49 s** and total CPU time was **1,076.77 ± 5.66 s**. A minute still allows at most 480 CPU-s. Spending less time on rare repairs cannot close that gap.

One Arena timing in arm A of `joint` overlapped about 23 seconds of trace analysis. Repeat block 4 in the same order as block 7 and use that independent pair above. The raw file retains the first pair as `overlap`. With the original four blocks the paired wall change is +0.03% [−2.66%, +2.80%]. With all five it is +0.07% [−1.76%, +1.94%]. Neither alters the conclusion.

The percentages above compare only the two arms of each experiment. In the Linux files wall and CPU are seconds, RSS is KiB, managed capacity is bytes, and counter columns are counts. Windows memory columns are bytes. Two counter pairs can establish repeatability over those runs, with limited information about other layouts or machines.

### What happened on the original GRH input?

The [one-hour attempt](https://github.com/SaveTheRbtz/kefir/blob/94a315f28af7042075a3a444b2db4a3df8b70b67/scripts/bench/evidence/zen3.json) at `46480df` **timed out**. The runner stopped the 96 GiB checker and cancelled three unused attempts. There is no completion time, instruction total or variance estimate. Compare the [120 external samples](evidence/repair-service.csv) of this uninstrumented Zen 3 process with the earlier run above. Use the differences in cumulative CPU seconds and process age at the two endpoints of each interval.

| Process age (s) | Mean logical CPUs in use | Working set at endpoints (GiB) |
| --- | ---: | ---: |
| 121–271 | 23.65 | 21.27 → 21.98 |
| 391–541 | 1.00 | 17.79 → 21.24 |
| 631–751 | 2.00 | 19.77 → 48.55 |
| 871–961 | 3.14 | 19.18 → 24.06 |
| 1,141–1,171 | 19.13 | 23.22 → 20.00 |
| 1,201–3,572 | 1.00 | 18.88 → 56.48 |

The process used 2.75 of 24 logical CPUs on average between the first and last readings. Its OS peak through the last sample was 57.49 GiB. The last **39.5 minutes observed** averaged 0.999 logical CPUs. There is no declaration identifier in the production samples. The earlier diagnostic helps choose which proofs to isolate, but cannot name the last proof in this run. Narrower teams remove redundant work on selected inputs. A follow-up trace needs to distinguish a lack of independent work from work that is ready but undispatched.

### What did the second hour show?

The fresh 96 GiB [run at `0d6f6db`](evidence/zen3.json) reached the
**two-hour timeout**. It used 1.86 logical CPUs on average.
Intervals averaging at most 1.1 CPUs covered 6,654 of
7,199 observed seconds. Only 197 seconds averaged at least
22.8 CPUs (95% of 24). This is one censored run. There is no confidence
interval, completed verdict or instruction count.

| Seconds from first sample | Mean logical CPUs | Working set at endpoints (GiB) | Additional process reads (GiB) |
| ---: | ---: | ---: | ---: |
| 0–92 | 1.181 | 0.19 → 19.52 | 56.910 |
| 92–292 | 23.377 | 19.52 → 20.50 | 0.000 |
| 292–1,173 | 2.959 | 20.50 → 19.17 | 0.000 |
| 1,173–4,838 | 0.999 | 19.17 → 67.98 | 0.000 |
| 4,838–4,841 | 0.977 | 67.98 → 0.23 | 0.014 |
| 4,841–7,199 | 0.997 | 0.23 → 11.92 | 28.370 |

The process read counter reached precisely the input length
(61,570,595,788 bytes) at 92 s and stayed there through 4,840 s.
The working set fell from 67.98 GiB to 0.23 GiB in three seconds.
By the final sample the read counter exceeded one input length by 28.38 GiB.
This matches [the serial restart path](../../src/run.rs) after an
inconclusive parallel check. A single-pass parallel check may rewind on
failure. The process samples cannot identify the failing declaration,
the reason for restarting or which file supplied each read.

[External samples](evidence/grh-service.csv) use the same production
image as the timeout. Poll working set every 50 ms. Every twentieth poll,
record the monotonic timestamp, process kernel plus user time and read
transfer bytes. Divide CPU time differences by actual elapsed time.
The file sums these intervals in groups of up to 60, splitting at the
transitions above. Threshold durations overlap. The largest one-second sample
was 71.06 GiB. The OS peak and managed charge remain unknown.

### Which code ran while the other cores were idle?

**The expensive operation changed during the run.** In two late windows,
over half the CPU samples fell in a single loop over parent links.
After the working set dropped and reads resumed, the same loop appeared
in 4 of 6,208 samples and 112 of 7,205 samples. Improving the lookup
alone leaves a second problem to solve.

The [fresh GRH check](evidence/zen3.json) at `808f51c` on the Ryzen 9 5900X
timed out at two hours. The [process measurements](evidence/grh-service-808f51c.csv)
span 7,199.1 seconds at 1.75 logical CPUs on average. Intervals averaging
at most 1.1 CPUs account for 6,702.0 seconds. Those at or above
22.8 CPUs account for 163.0 seconds. The largest one-second working set
sample was 70.24 GiB. This censored run has no final verdict, instruction
total, OS peak or confidence interval.

| Seconds from first sample | Mean logical CPUs | Working set at endpoints (GiB) | Additional process reads (GiB) |
| ---: | ---: | ---: | ---: |
| 0–90 | 1.171 | 0.19 → 19.33 | 56.899 |
| 90–327 | 20.013 | 19.33 → 17.81 | 0.000 |
| 327–1,037 | 1.552 | 17.81 → 21.79 | 0.000 |
| 1,037–1,071 | 15.940 | 21.79 → 19.96 | 0.000 |
| 1,071–4,911 | 0.991 | 19.96 → 68.09 | 0.000 |
| 4,911–4,915 | 1.000 | 68.09 → 0.27 | 0.026 |
| 4,915–7,199 | 0.998 | 0.27 → 19.91 | 28.358 |

The process read counter stayed at the exact input size from 90.0 to
4,914.1 s, then grew another 28.38 GiB. The checker can
[seek back to the start](../../src/run.rs) after a parallel attempt.
The counter and the change in stacks are consistent with that path.
They cannot identify the declaration or reason for a retry.

[Ten live ETW windows](evidence/grh-captures-808f51c.csv) cover 60.49 s of
this same optimized process. Each shows one running checker thread.
Within any one window, a ready checker thread waited at most 189 µs
in total while a CPU was free. Look for work that the checker has
yet to make runnable.

* At 463 and 744 s from launch the caller stacks include
  `verify_original_declaration`. The separate query for
  `wide_evaluation_read_key` matched 1,403 of 8,000 samples and 893 of 5,504.
* At 3,000 and 4,391 s, 2,796 of 5,213 and 3,046 of 5,206 sampled
  program counters landed on the [64-step walk](../../src/check/environment/kernel/values.rs)
  in `ancestor` at line 289 of that build. Counting visible callers
  too, `env_at` appeared in 3,348 and 3,506 samples.
* At 4,930 s, `State::check_with_axiom_policy` was visible in 4,506
  samples. At 6,011 s, `defeq_with` appeared in 5,062 samples.

Use [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/781ffdcbe4554435ff30c1ea4fd9218e72f3428d#follow-a-long-check-on-windows)
with `service grh-service-808f51c.csv --cpus 24 --html grh.html`.
When replaying the original local traces, add one `--capture` pair per
row using `plot_start_s` and the rendered timeline. The first process sample
was about 0.962 s after launch. Match the image, symbols and process
before combining traces. The process file groups at most 60 intervals
using the convention above. No samples are added in the gaps between
captures. Sampling can perturb the process.

Each stack query counts a sample at most once. Columns overlap.
`leaf_ancestor_walk` uses only the sampled instruction location.
`sample_bounded` flags slices where scheduler records left a running
interval open and CPU samples bounded its duration. One attempt with
a changing thread set was excluded. These windows were selected while
the process ran. Their counts cannot measure a whole-run saving.

### Can we save the work of reading bindings?

**Keep the [wide prefix](../../src/check/environment/kernel/read_wide.rs) at
`2e16403`.** It cut the time to check a GRH dependency closure by 3.14%
[1.89%, 4.38%] on Zen 3. Intel Arena used fewer instructions, with
no clear change in wall time or memory. The saved path remains experimental.

The first two [stack captures](evidence/grh-captures-808f51c.csv) showed
repeated calls to `wide_evaluation_read_key`. Later captures showed
long walks in `env_at`. The former reads several values in one environment.
The latter looks up one ancestor at a time.

* **B, a wide prefix.** A source can name up to 16 positions among the
  first 256 bindings. Keep the value IDs up to the highest requested
  position for the last environment. Read more parents only to extend
  that prefix. A four-word mask selects the values in order. Keep the
  [short prefix](PERFORMANCE-MEMO.md) independent so that recursive calls
  do not evict the wider one. The new prefix uses 1,036 bytes plus the
  optional tag. It is inline and initialized on first use. Only the root
  has a missing value, and its parent is itself. A missing last value
  therefore detects an incomplete walk.
* **C, a saved path.** The earlier 4 KiB page stored 512 pairs of a start
  and an ancestor 64 links away. Instead keep one path, a length and the
  ID at every 64th step. Ancestors have decreasing IDs. Use binary search
  to find where a different head could join this path. Walk at most 64
  links to confirm an exact match. A miss replaces the path. Beyond the
  page, follow actual parents. This only changes a lookup when the
  existing page is available.

Compare both changes independently to A, `808f51c`, on the [same dependency closure](evidence/grh-bindings-832214.csv)
of GRH declaration 832,214 on Zen 3. Use all six orders of the three
images, one fresh process each. Use MSVC Rust 1.95, O3, znver3,
96 GiB, synthetic PGO per image and fat LTO with no diagnostics.
Sample working sets every 50 ms. Peak uses the OS counter. ETW
counts instructions in the checker time slices, including system work.
Report arithmetic means ± 95% Student intervals and 95% intervals on
paired log ratios. No adjustment for testing several comparisons.
Each accepted 66,675 declarations with identical work (52,515,836,708)
and managed peak (6,161,402,878 bytes). These are paired comparisons
on one selected input. They give no completion estimate for GRH.

| Change | Measure | Control | Trial | Change, % [95% CI] |
| --- | --- | ---: | ---: | ---: |
| Reusable wide prefix | Wall (s) | 39.543 ± 0.366 | 38.299 ± 0.270 | -3.143 [-4.377, -1.893] |
|  | Instructions (G) | 240.781 ± 0.056 | 228.412 ± 0.054 | -5.137 [-5.155, -5.119] |
|  | Peak (GiB) | 4.174 ± 0.004 | 4.172 ± 0.001 | -0.039 [-0.129, +0.052] |
|  | Median (GiB) | 2.142 ± 0.012 | 2.132 ± 0.008 | -0.471 [-1.167, +0.230] |
| Saved path | Wall (s) | 39.543 ± 0.366 | 39.194 ± 0.433 | -0.884 [-1.729, -0.031] |
|  | Instructions (G) | 240.781 ± 0.056 | 239.918 ± 0.068 | -0.359 [-0.371, -0.347] |
|  | Peak (GiB) | 4.174 ± 0.004 | 4.172 ± 0.002 | -0.044 [-0.169, +0.081] |
|  | Median (GiB) | 2.142 ± 0.012 | 2.105 ± 0.026 | -1.754 [-3.115, -0.374] |

**Check the mechanism independently.** On the Intel i5-10210U,
compare two closures over the same variables. One wraps an argument
in an identity function. Change the depth, number of calls and leaves in
each tree. [Eight direct and eight counter pairs](evidence/grh-bindings-synthetic.csv)
per input alternate AB, BA, BA, AB, BA, AB, AB, BA. Each pair checks the
same generated input from scratch. Values are percentage changes for B.

| Binders | Calls | Leaves | Elapsed | Instructions | Peak RSS |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 96 | 131 | 100 | -24.82 [-26.73, -22.87] | -27.52 [-27.52, -27.52] | -0.16 [-0.47, +0.16] |
| 192 | 192 | 254 | -32.83 [-33.68, -31.97] | -41.58 [-41.58, -41.58] | +0.04 [-0.10, +0.18] |
| 256 | 256 | 193 | -36.03 [-36.71, -35.34] | -46.87 [-46.87, -46.87] | -0.06 [-0.15, +0.03] |

**Change just the farthest read.** Hold the call count at 192 and leaf
count at 48. Keep the other reads near the top of the environment.
In six [counter blocks](evidence/grh-bindings-boundaries.csv) per input,
vary the order of A, B and a separate arithmetic lookup. B saved
19.164% [19.164%, 19.165%] of instructions at depth 64 and 44.720%
[44.720%, 44.720%] at 256. At 63 and 257, the change rounded to zero.
The narrow intervals reflect repeatable work on a fixed input. In a
separate diagnostic, the wide prefix saw 34,368 hits and 192 misses
at both eligible depths and no requests at either outside depth.

**Return to full Arena.** Use native O3, synthetic PGO, fat LTO, mimalloc
and automatic workers across eight logical CPUs. Four paired blocks per
series. BA, AB, AB, BA for direct runs, AB, BA, BA, AB for counters.
Each pass matched 162 accepts and 116 rejects with identical work and
managed peaks. Elapsed, CPU and RSS come from direct runs. Sum live RSS
every 100 ms. Each local block sums Init and Std and takes the larger
peak. Means use 95% Student intervals. Changes use paired log ratios with
95% intervals. Each interval describes a single comparison.

| Fresh Arena | Control | Wide prefix | Paired change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 134.810 ± 7.214 | 131.245 ± 1.922 | -2.606 [-7.902, +2.995] |
| Checker CPU (s) | 957.297 ± 20.645 | 956.908 ± 2.034 | -0.034 [-2.124, +2.101] |
| Peak RSS (GiB) | 8.871 ± 0.337 | 8.806 ± 0.186 | -0.719 [-5.538, +4.345] |
| Median RSS (GiB) | 5.922 ± 0.382 | 6.045 ± 0.120 | +2.133 [-3.873, +8.514] |
| User instructions (G) | 1534.507 ± 0.011 | 1531.551 ± 0.009 | -0.193 [-0.194, -0.192] |
| L2 line fills (G) | 54.576 ± 0.525 | 54.339 ± 0.604 | -0.435 [-2.424, +1.594] |
| Branch misses (G) | 11.811 ± 0.022 | 11.801 ± 0.012 | -0.082 [-0.331, +0.167] |

For Init plus Std under counters, elapsed time changed -1.022 [-7.108, +5.463]%,
user instructions -0.041 [-0.043, -0.039]% and peak RSS +0.266 [-4.001, +4.724]%.
[Local and suite pairs](evidence/grh-bindings-receipts.csv).

**Why did the local pair save so little?** A [diagnostic run](evidence/grh-bindings-prefixes.csv)
observed 3,703 wide hits in 7,136 requests on Init and 15,124 in 59,849
on Std. The short prefix had 8.47 and 14.19 million requests respectively.
In the [four full counter pairs](evidence/grh-bindings-exports.csv), Init and
Std together accounted for 1.16% of the total instruction decrease.
Con-Leche accounted for 48.37%, Mathlib 20.74% and Cedar 18.56%.
The shares divide mean differences. They do not measure elapsed time
or the fraction of instructions spent in the affected code.

### What made GRH restart?

**A serial retry of declaration 829,555 exhausted storage.** A diagnostic
build of `808f51c` on Zen 3 stopped at the first restart. The checker
[requested 16 GiB](evidence/grh-restart-refused.csv) with 89,228,890,286
bytes live against a 96 GiB limit. It was short by **3,329,544,366 bytes**.
The retry returned `resource.storage`. Eight milliseconds later the run
requested serial replay, having read all 61,570,595,788 input bytes.
The restart alone would have hidden the original reason.

This also tests the hypothesis that doubling the exact evaluation memo
caused the decline. Its replacement request at 2²⁹ slots would have been
20 × (2³⁰ − 3 × 2¹⁹) = 21,443,379,200 bytes. The actual request rules
that out. The byte count alone cannot distinguish an index replacement
from a vector growing by 2³⁰ full spine cells. Record the caller before
attributing this failure to either store.

**Where did the cores go?** All [78 unfinished jobs](evidence/grh-restart-limits.csv)
reached their worker step allowance. The team joined at 361.088 s.
Of the [30 retries reached](evidence/grh-restart-retries.csv), 13 succeeded
with a [partition plan](evidence/grh-restart-plans.csv) and 16 succeeded
serially. The last one failed after 1,256 s. Serial checks occupied
4,025 of the 4,514 s after the join. The other 48 jobs were still waiting.

[Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/658156e5e7fe7cbd8dfb1c7e1e4b2acfbe60b2d6)
ranks [phases](evidence/grh-restart-service.csv) by unused CPU time from
one-second process observations. Count only intervals wholly inside a
phase. The forward pass averaged 13.64 of 24 CPUs, the last two long
checks each averaged 1.00. That unused capacity sets an upper bound on
what scheduling alone can recover. In the [individual attempts](evidence/grh-restart-attempts.csv),
831,973 and 831,967 retained 49.74 and 41.15 GB at return. Keeping both
graphs alive at those sizes would exceed the available 84.14 GB.

| Original declaration | Rows from type to body | Rows reached | Rows needed for one cut |
| --- | ---: | ---: | ---: |
| 829,555 | 5,288,888 | 34,007 | 220,371 |
| 829,661 | 4,099,218 | 15,652 | 170,801 |
| 831,973 | 2,039,199 | 17,577 | 84,967 |
| 832,214 | 983,883 | 11,650 | 40,996 |

To reproduce the [source walk](evidence/grh-restart-walk.csv), start at
each original body and visit each row above the type once. Follow both
application operands and the bodies of lambdas and lets, just like
[`children`](../../src/check/environment/kernel/parallel.rs). The planner
divides the entire interval by 24 and rounds up. Even **all** reachable
rows together fall short. None of the four had a plan. Reducing that
threshold can expose more parallel work but every owner would still
check the binder domains on its path.

Two [live ETW windows](evidence/grh-restart-etw.csv) during the last retry
put the sampled instruction on the parent walk at `values.rs:289` in
4,769 of 8,004 and 4,568 of 8,007 samples. Each window had one running
checker thread. The denominators include only samples retained on the
checker timeline. Stack counts can overlap. The second window estimates
the running interval from the samples.

This single observer run used the same 96 GiB profile, source input and
optimized build recipe as the timed run, with extra logging at the
worker limit, retries, progress reviews and allocation failures. It
stopped at 4,875.84 s. It has no confidence interval and does not
replace the two-hour result. Times in the retry logs start at worker
startup. The process plot starts at the first sample about 0.97 s later.

### Do faster long walks shorten a full check?

Deep lookup dominated two sampling windows of the long GRH retry. We tried
three ways to carry information from one lookup to the next. The
[saved path](#can-we-save-the-work-of-reading-bindings) keeps exact
ancestors from a single walk. The second variant records an arithmetic
progression only after verifying each edge in the run. The third uses a
cheaper proof. Each nonzero parent is older than its child. If a chain
of 64 edges ends at a nonzero node with ID exactly 64 smaller than the
start, every edge on that chain subtracts one. A zero endpoint cannot
certify a run because zero is its own parent.

| Experiment | Control | Deep instructions | Branching instructions | Arena instructions | Arena time |
| --- | --- | ---: | ---: | ---: | ---: |
| [Saved path](evidence/grh-ascent-receipts.csv) | `808f51c` | [−8.766 [−8.766, −8.766]%](evidence/grh-ascent-deep.csv) | −19.355 [−19.355, −19.354]% | −0.002 [−0.003, −0.001]% | −1.772 [−9.576, +6.705]% |
| [Measured stride](evidence/grh-affine-receipts.csv) | `808f51c` | [−77.423 [−77.424, −77.423]%](evidence/grh-affine-deep.csv) | +62.063 [+62.062, +62.063]% | +0.222 [+0.221, +0.222]% | +2.337 [−2.640, +7.569]% |
| [Consecutive IDs](evidence/grh-unit32-receipts.csv) | `2e16403` | [−77.445 [−77.446, −77.445]%](evidence/grh-unit32-deep.csv) | −88.557 [−88.557, −88.557]% | +0.059 [+0.059, +0.060]% | +0.395 [−5.678, +6.858]% |

Each Intel result is a paired percentage change with a 95% Student
interval on log ratios. For the deep case build 24,576 applications
under 32,768 binders, changing the requested position each time. The
branching case uses 18,432 applications and adds a lambda every eighth
application. Each uses four native PGO pairs under perf. Arena uses
four counter pairs and four independent wall-time pairs. All 278 fresh
reports matched, including charged work and managed capacity.

**The best synthetic shortcut added work on GRH.** Recheck declaration
832,214 with its 66,674 dependencies on Zen 3. In [four fresh
pairs](evidence/grh-consecutive-832214.csv), consecutive IDs increased
instructions from 228.419 ± 0.058 to 230.881 ± 0.033 billion
(+1.08% [1.06%, 1.10%]). Time changed from 39.80 ± 0.25 to 39.90 ±
0.58 seconds (+0.25% [−0.64%, +1.15%]). Peak working set changed
+0.01% [−0.11%, +0.14%]. These optimized MSVC builds used the 96 GiB
profile and checked the same declarations with identical charges.

A partial shortcut can also spoil an existing hit. Try 64 steps from
IDs 128, 400 and 191 in that order on a chain where each parent is one
ID lower. Their directory slots are distinct. The latest run covers 127
through 191. Starting again at 128, the stride variant takes the one
known edge down to 127. The remaining 63 steps no longer qualify for
the cached jump from 128. This counterexample shows how a shortcut can
add work. The measurements do not identify how often this happened on
GRH. None of these variants replaced the existing walker.

### Which array actually grew?

**A shorter link let one difficult declaration finish.** On Zen 3 we
extracted declaration 829,555 and all its dependencies, keeping every
original proof body. Both [diagnostic runs](evidence/grh-cells-runs.csv)
used the same 781,347,200 bytes, the 96 GiB profile, MSVC O3, PGO and
fat LTO. Only the argument representation differed in the Rust sources.
B used the representation from `808f51c`. C measured distance to the
preceding argument in the same 26 bits. A zero distance means no
predecessor. A projection, a length over 63 or an unrepresentable
distance still gets a full cell. Each short run stays in one array.

| Representation | Outcome | Input reads | Elapsed | Mean logical CPUs | Highest sample | Managed peak |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| B, absolute | Storage decline after 66,969 | 2 | 2,464 s | 1.004 | 66.25 GiB | 81.86 GiB |
| C, relative | All 66,970 accepted | 1 | 1,560 s | 1.004 | 52.69 GiB | 85.71 GiB |

One observation per variant gives no confidence interval. The outcomes
differ, so elapsed time cannot establish a speedup. The first failure
triggered [a serial retry](../../src/run.rs) even with `--single-pass`.
[Proofiler](evidence/grh-cells-phases.csv) recorded a second read of
exactly the input length and another 1,256 seconds after that read.
Working set uses approximately one-second samples. Managed peak is the
checker's capacity charge, which can include untouched storage.

**Follow the next allocation too.** [Event 49 in B](evidence/grh-cells-growth.csv)
requested 16 GiB to grow the full argument array with 70,289,950,616
bytes reserved by the graph. That is within 4,304 bytes of the graph
reservation at the original full GRH failure. The full run did not log
the caller, so this is corroboration from a renumbered input. Here the
request succeeded. The very next large request asked for 21,443,379,200
bytes to grow the evaluation table at 402,653,184 entries. Both attempts
in B stopped there.

At that table boundary C had 70,290,117,016 bytes reserved, down from
87,469,820,312 in B. Its [final graph](evidence/grh-cells-graphs.csv)
contained 1,340,286,908 compact arguments, 69,694,764 full cells and
478,110,665 evaluation entries. The graph rows record used payload and
the corresponding power-of-two logical capacities. The growth log
records requests of at least 256 MiB before admission, including the
failed requests. Event numbers follow the combined log in each run.

**The full input has less headroom.** At its first refusal, charges
outside the graph were approximately 18,938,935,366 bytes. Holding
that amount fixed at the new table boundary would still exceed the
limit by 7,593,216,478 bytes. This is a projection. Retention, numbering
and work can all change on the full input. Test reducing the number of
constructed entries before relying on a narrower link alone.

### Can a distant binding prevent evaluation reuse?

Two uses of an application can have different environments even if every
variable the application reads is identical. The evaluator at `2e16403`
compares selected bindings up to position 255. Beyond that limit it
normally uses the complete environment.

We tried keeping the lowest and highest possible positions in the two
halves of an application's range word. Two otherwise unused binder bits
distinguish a pair from an interval that may have interior reads. The
row stays 16 bytes. Above position 65,535 it keeps the old range.
If a source reads at most two positions, compare the corresponding
immutable value IDs. Otherwise compare the environment suffix from the
first possible read. Never infer a type from this equality. Reusing a
suspension also requires forcing it in its original capture. A later
caller can have that same suspension in an unused binding.

**Transfer test on Zen 3.** Compare `2e16403` with both changes together.
Use the 96 GiB profile on GRH dependencies and 16 GiB elsewhere. Each
row has four matched blocks of optimized MSVC, synthetic PGO, fat LTO
checks. Times are whole-run means ± 95% Student CI. Changes use 95%
Student intervals on paired log ratios. ETW includes system instructions
in checker time slices. The single-file peak is the OS high water mark.
Arena peaks are sampled sums at 50 ms.

| Input | Before (s) | After (s) | Elapsed change | Instruction change | Peak change |
| --- | ---: | ---: | ---: | ---: | ---: |
| [GRH 832214](evidence/grh-inline-832214.csv) | 38.421 ± 0.146 | 13.860 ± 0.144 | −63.93 [−64.40, −63.45]% | −52.00 [−52.04, −51.97]% | −52.52 [−54.62, −50.32]% |
| [NS](evidence/zen3-bindings-ns.csv) | 31.163 ± 0.568 | 31.447 ± 0.583 | +0.91 [−2.09, +4.00]% | +0.47 [+0.40, +0.53]% | −0.05 [−0.48, +0.38]% |
| [Arena](evidence/zen3-bindings-arena.csv) | 38.211 ± 0.585 | 39.253 ± 0.243 | +2.73 [+1.14, +4.34]% | +0.39 [+0.30, +0.48]% | +1.53 [−10.02, +14.57]% |

All checks matched the expected outcomes. The smaller GRH dependency
export accepted 66,675 declarations. Its work charge fell from
52,515,836,708 to 10,431,496,129. The [larger dependency
export](evidence/grh-inline-829555.csv) accepted 66,970 declarations in
189.83 s with a 9.34 GiB peak. This was one check without an
interval. The two dependency exports represent different problems.
The earlier storage diagnostic used another revision and observers.
Do not divide those times to infer a speedup.

**The idle time remained.** [Proofiler samples](evidence/grh-inline-service.csv)
cover 187.99 s of the larger run. Process CPU time averaged 1.084 of 24
logical CPUs. Intervals using at most 1.1 CPUs occupied 186.00 s. The
process had already read all input after the second sample. These
observations alone cannot identify an individual busy thread.

The Arena comparison used four orders, ABDC, BCAD, CDBA and DACB.
A is `808f51c`, B is `2e16403`, C keeps the wide comparison outside the
common path and D adds the capture and range changes to B. Every build
appears once in each position. On both Arena and NS the combined
change raised instructions. The observed Arena slowdown rules out
promoting this version on the strength of the GRH result alone.

### Did the full GRH check finish?

**Yes, with the experimental representation.** The [verified 96 GiB
run](evidence/grh-projected-check.json) accepted 1,468,418 declarations
from 61,570,595,788 bytes in 1,875.47 seconds on the Ryzen 9 5900X.
It retired 25.568 trillion instructions. The working set peaked at
57.66 GiB. Its median across 37,510 samples was 20.38 GiB. This is
one completed run with a two-hour limit. There is no confidence
interval and no completed control from which to estimate a speedup.

The runner checked the input and executable hashes before and after
the run. The executable used the same source and profile as the
dependency checks above. The resource ledger peaked at 88,286,147,220
bytes. This reservation includes unused capacity. Windows measures
resident pages separately. The receipt gives the base revision,
source delta digest, build manifest, training profile, image digest
and outcomes. The base revision alone cannot reproduce this build.

**Where could another worker help?** In the [process
timeline](evidence/grh-projected-activity.csv), reads stopped advancing
92.01 seconds after the first sample. During the 1,874.01 observed
seconds the checker used 8,365.67 CPU-seconds, averaging 4.46 out of
24 logical CPUs. Intervals at or below 1.1 CPUs covered 1,237.99
seconds. The longest continuous stretch ran from 984 to 1,448 seconds.
Intervals at or above 23 CPUs covered 194.94 seconds. That leaves both
a long tail and short bursts of high demand. Splitting work in the
tail matters more than increasing initial concurrency. A process
counter cannot distinguish a serial computation from other workers
waiting on the same result.

To replay in [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler),
run `python3 proofiler.py service /path/to/grh-projected-activity.csv --cpus 24 --html grh.html`. Each CSV row combines at most ten consecutive one-second
intervals with the same CPU band and read activity. Durations and CPU
seconds add across rows. The peak field retains the highest sampled
working set in the group.

### Can we divide work inside a single declaration?

**Yes. The extra work can be expensive.** On the dependencies of GRH
declaration 829,555, dividing binder checks reduced wall time from
188 to 34 seconds. The same check retired 3.58 times as many instructions.
It took 576 CPU seconds during the observed intervals, up from 202.
These are dependency checks, each starting from an empty checker.
They do not measure the change in a complete GRH run.

Use two previously accepted inputs on the 24-thread Zen 3 host. The
smaller input includes 66,675 declarations, the larger 66,970. Both
checks include decoding and all prerequisites. Use the same
[experimental binding representation](#can-a-distant-binding-prevent-evaluation-reuse)
in every arm. The reference is the exact binary that completed the full
check in 1,875 seconds. It can already split application arguments.
Here its planner reached parts of the proof where it could find no
such split.

#### Give each binder a fixed owner

Count the distinct syntax rows reached only through the lambda domains,
let annotations and let values. Charge each extra worker one traversal
of the common path, counting binder and application edges. Limit workers
by the available threads, the distinct sites, and one plus the number of
whole traversals fitting in that row count. This is a scheduling
estimate. Rows differ in cost, and a worker can need much more than a
structural traversal to rebuild a context.

Assign eligible binder occurrences in round-robin order. Workers borrow
the original syntax and each rebuilds its own values, local environment
and caches. All workers have to succeed. The method avoids sharing
mutable checker state, but duplicates reductions on common paths.
On 829,555 the work charge rose from 142.94 to 565.66 billion and the
peak managed charge from 11.91 to 46.28 GiB.

| Dependency check | Measurement | Reference | Fixed | Paired change (%) |
| --- | --- | ---: | ---: | ---: |
| 832,214 | Wall (s) | 13.844 ± 0.095 | 5.501 ± 0.061 | −60.27 [−60.85, −59.68] |
| 832,214 | Instructions (G) | 109.584 ± 0.062 | 178.971 ± 0.105 | +63.32 [+63.24, +63.40] |
| 832,214 | Peak (GiB) | 1.984 ± 0.066 | 2.525 ± 0.018 | +27.31 [+22.33, +32.49] |
| 832,214 | Median (GiB) | 0.809 ± 0.009 | 0.565 ± 0.056 | −30.28 [−36.23, −23.78] |
| 832,214 | Mean CPUs | 2.451 ± 0.046 | 13.169 ± 0.116 | +437.37 [+427.82, +447.09] |
| 829,555 | Wall (s) | 187.961 ± 1.414 | 33.904 ± 0.350 | −81.96 [−82.15, −81.78] |
| 829,555 | Instructions (G) | 537.591 ± 0.107 | 1923.511 ± 0.671 | +257.80 [+257.62, +257.99] |
| 829,555 | Peak (GiB) | 9.341 ± 0.004 | 22.771 ± 0.017 | +143.77 [+143.59, +143.94] |
| 829,555 | Median (GiB) | 5.850 ± 0.027 | 12.043 ± 0.303 | +105.85 [+100.35, +111.51] |
| 829,555 | Mean CPUs | 1.081 ± 0.005 | 17.585 ± 0.465 | +1526.20 [+1487.40, +1565.94] |

#### Can a worker that finishes early take the next binder?

A [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/a8920aa)
process plot showed almost the whole machine occupied early in the
larger check. CPU use fell gradually with the working set late in the
check. The cumulative read counter stayed flat. To test whether
assignment mattered, keep the plan, private contexts and final join.
Use a single increasing atomic cursor for the next occurrence. Compare
and exchange only at the frontier. A worker can skip a prefix it already
knows was claimed. The cursor confers ownership only. It never
publishes a value or a judgment.

Repeat the fixed binary in the same blocks as this pull strategy.
Use those contemporaneous fixed runs as the control.

| Dependency check | Measurement | Fixed | Pull | Paired change (%) |
| --- | --- | ---: | ---: | ---: |
| 832,214 | Wall (s) | 5.488 ± 0.025 | 5.251 ± 0.119 | −4.33 [−6.79, −1.81] |
| 832,214 | Instructions (G) | 179.446 ± 0.103 | 179.003 ± 0.459 | −0.25 [−0.45, −0.04] |
| 832,214 | Peak (GiB) | 2.519 ± 0.009 | 3.045 ± 0.006 | +20.87 [+20.41, +21.33] |
| 832,214 | Median (GiB) | 0.553 ± 0.064 | 0.539 ± 0.048 | −2.53 [−8.86, +4.25] |
| 832,214 | Mean CPUs | 13.318 ± 0.171 | 13.751 ± 0.280 | +3.25 [+0.03, +6.56] |
| 829,555 | Wall (s) | 33.830 ± 0.385 | 32.357 ± 1.282 | −4.37 [−8.22, −0.37] |
| 829,555 | Instructions (G) | 1923.549 ± 0.408 | 1935.386 ± 13.475 | +0.61 [−0.08, +1.32] |
| 829,555 | Peak (GiB) | 22.638 ± 0.180 | 29.862 ± 0.466 | +31.91 [+29.47, +34.40] |
| 829,555 | Median (GiB) | 12.163 ± 0.416 | 12.693 ± 1.110 | +4.26 [−2.76, +11.79] |
| 829,555 | Mean CPUs | 17.795 ± 0.346 | 19.252 ± 1.053 | +8.15 [+2.31, +14.31] |

In the larger check, sampled time at or above 23 logical CPUs grew
from 16.25 ± 0.79 to 20.51 ± 2.76 seconds, a paired change of
+25.9% [+4.6%, +51.6%]. At a 12-CPU target the largest cumulative
shortfall fell from 36.22 to 26.86 CPU seconds, but its paired interval
[−64.0%, +36.4%] is too wide to establish a smaller tail. For any
contiguous set of intervals, subtract the process CPU time from
12 times the elapsed time. Look for the largest positive difference.
A brief busy interval can offset part of a longer shortfall.

**Neither prototype was ready to ship.** Fixed assignment can evaluate a
binding before its owner has established the premise. Joining all
results prevents a successful dependent worker from certifying the
premise on its own. A malformed input could still cause expensive
speculation before a failed join. Pull also makes the work charge
depend on scheduling. On the same larger input it ranged from
568,937,447,292 to 572,304,170,472 across the four checks.
The extra simultaneous working sets make a full-input memory test
important even for the fixed version.

#### Recheck the measurements

The [32 receipts](evidence/grh-binder-owners.csv) use MSVC, znver3, O3,
one code generation unit, synthetic PGO, fat LTO and 96 GiB managed
capacity. Each run checked the expected declaration count. Compare
A with C in the fixed series and A with B in the pull series, pairing
by input and block. The other positions of the four-way small fixed
series tested different binding representations. Keep them out of the
owner comparison. Means have 95% Student intervals. Paired changes
use log ratios. Intervals describe run variation on these inputs.
ETW counted instructions over the checker lifetime. Peak is the OS
high-water mark, median uses 50 ms working set observations.

The process counters are approximately one second apart. They omit
the partial intervals at startup and exit. The CSV gives elapsed
coverage, mean logical CPUs and seconds at or below 1.1 CPUs. On
829,555 it also gives time spent below two and at or above 23 CPUs
and the endpoints and missing CPU seconds for the largest shortfall
against 50% and 75% targets. These process totals cannot identify
which particular thread ran or waited.

#### What happened on the entire export?

With the same 96 GiB budget, the [fixed assignment](evidence/grh-fixed-check.json)
accepted all 1,468,418 declarations in **1,562.63 s**. The
checker retired 32.646 trillion instructions. Peak working set was
59.93 GiB and median was 20.66 GiB across 31,253 observations.
Peak managed capacity was 82.22 GiB.
Each version ran once. These single observations give no interval
for the change in total time.

| GRH | Observed time (s) | CPU time (s) | Mean CPUs | ≤1.1 CPUs (s) | ≥23 CPUs (s) | Reads stopped (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Reference | 1,874.01 | 8,365.67 | 4.46 | 1,237.99 | 194.94 | 92.01 |
| Fixed | 1,561.00 | 10,477.44 | 6.71 | 763.97 | 250.01 | 92.00 |

The largest shortfall against 12 logical CPUs in the [fixed
timeline](evidence/grh-fixed-activity.csv) stretched from
300 to 1,553 s. The process used
9,452 fewer CPU seconds than 12 fully occupied
threads would have used in that window. The reference had a shortfall
of 15,252 CPU seconds between 294 and 1,866 s. The longest stretch
at or below 1.1 CPUs lasted 189 seconds with fixed owners, down from
464 seconds. The trace preserves each crossing of 12 CPUs when
grouping consecutive samples for replay. These deficits measure
available capacity. Recoverable time depends on how much of the
calculation can proceed independently.

#### Did a dependency planner actually launch its workers?

**Check for a second team before interpreting the time.** The fixed
scheduler checks every binder premise on one owner. We tried forming
a smaller context per worker. Collect the earlier bindings each premise
reads, follow their dependencies, and assign each leaf to the lightest
worker so far. Recheck the whole dependent result after joining. A limit
on the planning walk and a bound on replicated work can prevent launch.

Use the same 96 GiB build recipe and inputs as above. Each process has
an ordinary checker team. A successful split creates additional threads.
The [ETW collector](windows/instructions.cpp) counts thread starts for
each process. Compare the count with the earlier unsplit control on the
same export. Check that no events or buffers were lost. Verify the
handoff in the CPU timeline as a separate observation.

| GRH replay | Build | Thread starts | Wall (s) | Instructions (G) | Peak (GiB) | Mean CPUs |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 832,214 | Fixed | 53 | 5.667 ± 0.082 | 178.999 ± 0.026 | 2.527 ± 0.021 | 13.515 ± 0.254 |
| 832,214 | Planner | 29 | 14.380 ± 0.184 | 110.022 ± 0.029 | 1.988 ± 0.104 | 2.365 ± 0.005 |
| 829,555 | Fixed | 53 | 34.263 ± 0.233 | 1923.856 ± 0.428 | 22.657 ± 0.114 | 17.646 ± 0.105 |
| 829,555 | Planner | 29 | 192.197 ± 1.726 | 540.122 ± 0.435 | 9.338 ± 0.003 | 1.083 ± 0.003 |

All [four pairs per replay](evidence/grh-planner.csv) accepted. Means
have 95% Student intervals. In each planner run, the number of starts
and the exact peak charged capacity matched the [unsplit control](evidence/grh-planner-control.csv).
The fixed scheduler added 24 starts. The planner did not. Its CPU use
fell to about one logical CPU for most of the longer check.

The choice of planner cost wall time on both inputs. These measurements
give no speed estimate for checking the proposed smaller contexts in
parallel. To distinguish a planning limit from a lack of independent
work, record the return site and projected duplication on a separate
diagnostic build before changing either limit.

#### Can one scheduler handle both arguments and binders?

**Yes.** The [default scheduler](../../src/check/environment/kernel/parallel.rs)
assigns arguments, lambda annotations and let bindings within a single
expensive declaration. It replaces the application-only scheduler.
There is no runtime switch. The [outer workers](../../src/check/environment/frozen.rs)
join before this team starts, so it can use the available CPU budget.
The ordinary verifier is still needed for unsupported shapes and failed
attempts.

| What blocked promotion? | What the default does |
| --- | --- |
| The same input could incur different work charges with pull scheduling | Give each check a fixed owner. Keep mutable caches and evaluation graphs private. |
| Sparse expression numbers could hide parallel work | Keep existing cuts. If there are none, plan again using the count of reachable rows. |
| Replaying the same context can multiply work and memory | Limit workers by useful sites and distinct hidden rows per traversal. Count shared syntax once. |
| A consumer could use an unchecked binding or change its type | Wait on demand for the original annotation or let. Never substitute the expected domain. |
| Workers could block each other or miss a failed premise | Number occurrences in dependency order. Close each worker's progress record on exit, including missing workers at startup. |
| A failed attempt could hide work or admit a partial result | Join every worker, charge outstanding work and aggregate peak capacity. Accept only after every check succeeds. |
| Waiting for every ordinary argument lost most of the parallelism | Allow limited work ahead on the shared argument prefix. See [the timing and remaining limits](#how-far-can-a-worker-run-ahead). |

**Why waits cannot cycle.** Each worker visits the split occurrences
in the same order. A domain precedes its body. An argument follows the
checks nested inside it and precedes the next argument. Skipping an
unsplit suffix advances the count by exactly its length. Two visits to
shared syntax get distinct numbers. A worker publishes its progress
only after completing its own obligations through that point. A wait
during a check always refers to an earlier occurrence. A failed wait
ends the attempt, even inside a tentative comparison.

**How many workers?** On a second pass, divide the number of reachable
rows by the available workers and round up. Distribute binder checks
with more than one previously unseen hidden row in turn. Use a stable
function of the syntax ID for smaller binders and whole application
spines. Require at least one substantial site per worker and enough
distinct hidden rows to cover one more traversal of the common path
per extra worker. This bounds structural visits. It cannot predict the
time to reduce a term or the size of a worker's evaluation graph.

**One owner can still exhaust its share.** The
[storage investigation](#why-did-a-worker-team-give-up-on-grh)
shows how this sent a proof back to the serial verifier and why
the default now [reuses evaluations across deep contexts](#can-we-avoid-the-retry-within-the-same-budget).

**On failure**, retry in the original scope with the remaining
budget if possible. A failed global charge or an internal error stops
checking. Test malformed early and late annotations, invalid lets,
shared dependent arguments, missing publishers and tight budgets.
Compare outcomes and resource charges across repeats, including on
malformed inputs.

#### What the guarded version fixes

The unguarded fixed owners made the expensive parts run concurrently.
The first replacement kept fixed assignment and waited on demand.
A worker that only needs a reference can continue without waiting.
Each reference names a premise occurrence and captures the original
expression and the consumer's bindings. When forced, the worker checks
progress and evaluates the source in its own graph.

**Conversion order matters.** In [the conversion fixture](../../tests/conversion_order.ndjson)
use the propositions at rows 41, 43 and 1 as A, B and C. Check the
identity function with a binder annotated A against B → C. The checker
can establish A against B and B against C separately while getting stuck
on A against C. Substituting the expected domain for the annotation let
this case pass. Keep A for the body. The split must still discharge the
direct comparison. Two positive controls check the individual conversions.

A narrower experiment permits evaluating an annotation without waiting if
a checked product already contains that exact source. Require the original
level instance, no free variables and identical captured values at every
position the source may read. The owner still checks formation and
conversion. The owner and consumer never compare IDs across graphs.

#### Where the time went

Keep the [dependency checks](evidence/guarded-grh.csv) separate from the
README suite. These two exports contain the original dependencies of
GRH declarations 832,214 and 829,555. All variants here use the same
experimental packed binding lookup, 96 GiB, MSVC, znver3, O3, synthetic
PGO and fat LTO. Use the ordinary lookup in the production comparisons.
An ETW start count of 53 against 29 on the old splitter confirms a new
team started. The CPU column measures busy time on the process timeline
divided by observed seconds. A start does not mean a worker stays busy.

| Input | Fixed assignment | Wall (s) | Peak RAM (GiB) | Logical CPUs |
| --- | --- | ---: | ---: | ---: |
| 832,214 | Unguarded | 5.549 ± 0.065 | 2.526 ± 0.007 | 13.32 ± 0.16 |
| 832,214 | Guarded, exact match | 11.712 ± 0.046 | 3.499 ± 0.001 | 4.81 ± 0.10 |
| 829,555 | Unguarded | 34.104 ± 0.192 | 22.621 ± 0.155 | 17.58 ± 0.03 |
| 829,555 | Guarded, exact match | 132.092 ± 0.680 | 34.837 ± 0.019 | 4.22 ± 0.03 |

In series 76, the build with exact matching ran 0.87% faster on the
smaller input than the first guarded build (paired 95% CI
0.30–1.43%). That does little to explain the difference from unguarded
assignment. On the larger input elapsed time grew by 287.3% [283.4, 291.3]
while instructions grew by 12.31% [12.27, 12.34]. Separate extra work
from the loss of concurrency before changing placement.

**What was blocking the workers?** In a separate diagnostic build,
record elapsed time and time in each kind of wait in thread-local
counters. Flush once per worker at exit. Include the progress check
and lock acquisition in the wait, and exclude evaluation after the
check. The [48 worker records](evidence/guarded-waits.csv) reproduce
the same work and managed peak as the uninstrumented exact-match build.

| GRH replay | Worker seconds | Domain waits | Ordinary argument waits | Split argument waits | Exact matches |
| --- | ---: | ---: | ---: | ---: | ---: |
| 832,214 | 208.1 | 3.80% | **80.60%** | 0.52% | 0 of 49,795 |
| 829,555 | 3,049.7 | 1.04% | **81.39%** | 0.02% | 23 of 155,549 |

Each row is one diagnostic check. Divide summed nanoseconds by the sum
of worker lifetimes in nanoseconds. These shares measure lost concurrency.
Several blocked workers can be waiting for the same owner. Summing their
waits would overstate recoverable wall time. The final worker on 829,555
spent 98.78 of its 128.37 seconds waiting for ordinary arguments.

The shortcut never fired on the smaller input. Its small timing difference
cannot be a saving from skipped waits on this input. Leave it out. Instead
test checking the necessary argument prefix locally and distributing the
remaining binder checks separately. On the larger replay, repeated domains
accounted for 62.59 billion steps. This figure includes the first copy
and does not say how many can be avoided.

#### Eliminate a wait or eliminate the work?

A fast consumer can reach the first argument of a dependent application
while its owner is still checking earlier binders. The consumer needs
a checked value to form the type of a later argument. We tested three
ways to get that value on the smaller GRH replay.

| Who checks an ordinary argument? | Wall (s) | Instructions (G) | Peak RAM (GiB) | Logical CPUs |
| --- | ---: | ---: | ---: | ---: |
| One owner, other workers wait (86 D) | 11.897 ± 0.131 | 182.840 ± 0.049 | 3.499 ± 0.004 | 4.76 ± 0.11 |
| Every worker that traverses the prefix (83 B) | 16.928 ± 0.169 | 849.174 ± 0.242 | 19.968 ± 0.001 | 20.65 ± 0.16 |
| Same, one owner per binder (83 D) | 16.322 ± 0.088 | 851.189 ± 0.159 | 19.946 ± 0.002 | 20.67 ± 0.07 |
| Every worker that forces it, one owner per binder (86 B) | 16.252 ± 0.048 | 850.053 ± 0.093 | 19.987 ± 0.002 | 20.67 ± 0.09 |

Only compare paired changes within a series. In 86, checking locally
on demand increased mean CPU use by 334.8% [323.7, 346.1], instructions
by 364.9% [364.8, 365.1] and time by 36.6% [35.1, 38.1]. A busy CPU
can be repeating another worker's proof. Both series ended after all
18 small checks, before any larger replay, given the growth in memory.

Dividing binder work alone had a much smaller effect. Series 80 B
extends the exact-match build to give each let and small annotation a
single owner. Against guarded demand (80 D) the smaller replay saved
5.16% [4.65, 5.68] in time and 3.17% [3.10, 3.23] in peak memory.
The larger replay still took 129.925 ± 0.452 s. Compared with unguarded
assignment in that block, instructions rose by 0.51% [0.49, 0.54],
yet logical CPU use fell from 17.82 ± 0.49 to 3.63 ± 0.04. The worker
timeline spent 29.74 ± 3.97 s at or below 1.1 logical CPUs.

**Would a dedicated worker clear the queue?** In series 87 one worker
checks the ordinary arguments preceding the last split. Keep this worker
free of binder work. The remaining workers keep their fixed assignments.
Against the first guard on 832,214 this saved 17.1% [16.2, 18.0] in
wall time, 1.62% [1.60, 1.64] in instructions and 4.69% [4.61, 4.76] in
peak RAM. On 829,555 it took **220.68 ± 2.61 s** against 34.17 ± 0.35 s
for the unguarded prototype. All four runs started the extra 24 threads.
They averaged 1.55 ± 0.02 logical CPUs and spent 185.50 ± 2.76 s at or
below 1.1 CPUs. This rules out a missing launch. A process timeline
alone cannot distinguish a slow worker from a failed team and a serial
retry. Keep the work spread across workers.

#### How far can a worker run ahead?

Keep a single owner for each binder in a team planned from reachable
rows. Readers wait for the original annotation to pass formation and
conversion. For a let, both the type and value must pass. For a split
argument, readers wait for the entire team.

A dependent application can need an ordinary argument to form the type
of a later split argument. Only on this common prefix of a resized team
can a reader proceed provisionally in its own graph. Record the first
such dependency and check progress at the first work accounting point
at or beyond one initial kernel allowance (2²⁸ steps). A block or bulk
operation can cross that threshold. Later dependencies advance the
required occurrence without postponing the deadline. At review, every
worker must have passed that occurrence. The final join covers shorter
windows too. A failed check can waste work inside the window. No result
from that team is reusable.

**What changed in series 92?** On the smaller replay, bounded
lookahead reduced time by 25.30% [24.65, 25.94], instructions by
1.98% [1.95, 2.02] and peak RAM by 3.83% [3.73, 3.94] against
the first guard. The same blocks also included the unguarded fixed
prototype. Compare that prototype with the replacement on both inputs.

| GRH replay | Fixed assignment | Wall (s) | Peak RAM (GiB) | Logical CPUs |
| --- | --- | ---: | ---: | ---: |
| 832,214 | Unguarded | 5.530 ± 0.056 | 2.521 ± 0.010 | 13.34 ± 0.22 |
| 832,214 | Bounded | 8.821 ± 0.037 | 3.364 ± 0.002 | 6.27 ± 0.20 |
| 829,555 | Unguarded | 34.552 ± 0.917 | 22.859 ± 0.248 | 17.61 ± 0.17 |
| 829,555 | Bounded | 126.163 ± 1.927 | 30.552 ± 0.013 | 3.70 ± 0.05 |

**The main remaining limit is concurrency.** On 829,555 the bounded
build executed 0.14% [0.10, 0.18] more instructions than the unguarded
prototype. It spent only 2.75 ± 1.53 s at or above 12 busy logical CPUs,
down from 24.75 ± 0.81 s. The process traces establish the gap. To
locate the cause in this version, time the new progress checks separately
from waits on binders and split arguments. The earlier wait breakdown
cannot distinguish them. The larger comparison includes no paired
first-guard build.

All 166 dependency checks accepted. Each input and executable pair
repeated its exact managed peak and work charge. Certification still
requires the final join, including when no checkpoint was due.

#### Why did a worker team give up on GRH?

Use the original binding lookup again. On Zen 3,
[series 93](evidence/guarded-windows.csv) compares the bounded scheduler
(B, `47fea14`) with the old application splitter (A, `a452e32`). Four paired
runs per workload used 16 GiB, PGO, O3 and fat LTO. Each Arena run
checked all 278 exports. The paired 95% intervals include zero for
time and peak memory on both workloads.

| Workload | Time change | Instruction change | Peak RAM change |
| --- | ---: | ---: | ---: |
| Arena | −0.39% [−2.82, +2.09] | −0.26% [−0.32, −0.21] | −3.73% [−7.80, +0.51] |
| Navier–Stokes | +0.66% [−1.98, +3.37] | −0.33% [−0.36, −0.31] | +0.04% [−0.58, +0.66] |

Run the branch once on each GRH dependency export at 96 GiB (G).
The smaller one accepted in 21.95 s. The larger one hit its 420 s
timeout. Its final 225 sampled seconds were at or below 1.1 CPUs.
This timeout applies to the dependency replay only. The runner skipped
the full input.

**A storage limit forced a serial retry.** In a
[diagnostic rerun](evidence/guarded-retry.csv) on the larger input,
worker 7 hit its storage limit after occurrence 6,160. Its peak managed
capacity was 3.58 GiB. The other 23 workers returned `FailedPremise`.
The join returned false and the ordinary verifier began retrying
declaration 66,970. The last worker exited after 190.06 s. The runner stopped
the diagnostic after 300 s.

The workers divide the remaining storage allowance equally at launch.
Their separate high-water marks summed to 62.13 GiB. That sum excludes
the parent and need not have been live at once. It cannot tell us how
much capacity the failing allocation required. The process working
set sampled on the timed-out check peaked at 43.76 GiB.

Each worker recorded wait counts and nanoseconds locally and printed
one summary on exit. Out of 4,346.76 worker seconds, 46.47% went to
waiting for a binding and 40.11% to reviewing the common prefix.
These are single-run observations. Avoid extrapolating either share
to a successful team with different memory use.

**Does this speed up Arena on Intel?** Series 92 compared
`47fea14` against `a452e32` with the ordinary lookup. The four paired
Arena blocks took 138.63 ± 14.40 s against 135.78 ± 5.76 s. The paired
interval for wall time was broad (+1.96% [−9.89, +15.38]). User
instructions fell 0.345% [0.345, 0.346] and peak RSS changed by
−2.43% [−7.84, +3.29]. All 278 verdicts, work charges and managed
peaks matched. In a separate control trace, none of 47,149 cycle
samples included the splitter. Use the full suite to detect regressions.
It gives little information about the speed of the split itself.

#### Can we avoid the retry within the same budget?

Keep the same workers and their equal capacity shares. Test whether
constructing fewer intermediate values lets the team finish.

**Reuse an evaluation when the surrounding bindings differ.** In
`b9e24ab`, on a miss for an application whose loose range exceeds 256,
the evaluator can [find the relevant positions](../../src/check/environment/kernel/read_wide.rs)
on demand. It walks application operands using a scratch stack and caches
bounds for each row in the current graph. Every potential read must be
covered. With at most two positions, compare the captured values. With
possible interior reads, require the entire environment suffix to agree.
The source and universe instance must match in both cases. If the
required bindings are unavailable, keep the initial miss. The usual
type checks still apply. No cached value crosses workers.

[Series 94](evidence/guarded-windows.csv) repeats the protocol above
with `47fea14` as A and `b9e24ab` as B. G uses the latter with 96 GiB.
The GRH dependency checks ran once per build. A timeout has no completed
time or peak measurement.

| GRH replay | Previous result | New result | New peak RAM | New managed peak |
| --- | ---: | ---: | ---: | ---: |
| 832,214 | 21.95 s | 9.11 s | 3.54 GiB | 4.91 GiB |
| 829,555 | Timeout at 420 s | 127.68 s | 31.28 GiB | 47.95 GiB |

On the larger replay the longest continuous stretch at or below
1.1 CPUs shrank from 225 s to 4 s. The new run still averaged only
3.70 busy CPUs out of 24.

**Did the workers finish?** In a [separate diagnostic replay](evidence/guarded-success.csv)
of 829,555, all 24 workers finished their checks. The join succeeded on
declaration 66,970 without a serial retry. The largest worker peak was
2.82 GiB. The sum of worker peaks was 47.67 GiB. Of 2,956.52 worker
seconds, 45.95% went to binding waits and 38.61% to reviews. The wait
fractions were close to those in the [failed replay](evidence/guarded-retry.csv).
The change let the workers fit within their storage shares. They still
spent most of their time waiting for prerequisites.

**Did full GRH finish?** The [production check](evidence/zen3.json) accepted
all 1,468,418 declarations in 2,120.85 s with 31.786 T instructions.
Peak working set was 60.48 GiB, sampled median 21.44 GiB and managed
peak 80.81 GiB under the 96 GiB budget. Each replay and the full check
ran once, so there is no confidence interval for these measurements.

The [process timeline](evidence/guarded-activity.csv) covers 2,119.08 s.
It averaged 4.69 of 24 logical CPUs. Use was at or below 1.1 CPUs for
908.10 s, including a continuous stretch from 336 to 527 s. At least
90% of CPUs were busy for 191.92 s. The timeline groups up to ten
consecutive samples with the same read activity and utilization band.
It cannot identify which declaration occupied a low-utilization interval.
For that, record declaration boundaries alongside the process samples.

**What did this cost on the other workloads?** Use the four paired
blocks on each platform and keep the controls for each series separate.

| Workload | Wall change | Instruction change | Peak RAM change |
| --- | ---: | ---: | ---: |
| Zen 3 Arena | +0.39% [−2.24, +3.08] | −0.115% [−0.150, −0.080] | +0.03% [−3.23, +3.39] |
| Zen 3 Navier–Stokes | +0.79% [−0.88, +2.49] | −0.062% [−0.155, +0.032] | +0.24% [−0.48, +0.97] |
| Intel Arena | +0.32% [−3.99, +4.83] | −0.132% [−0.132, −0.131] | −1.08% [−4.64, +2.61] |

The wall intervals allow a small gain or loss. On Intel, a retained
snapshot costs 32 extra bytes. The [managed peak](evidence/guarded-accounts.csv)
grew by 32 bytes on 31 exports and 256 on ten. It rose by 286,736 bytes
on beta-ladder and 10,301,224 on Con-Leche. Only those last two exports
and Mathlib changed the work charge. Check the OS peak separately.

#### Can scheduling alone get Intel Arena below a minute?

Measure the complete change directly. In [series 97](evidence/guarded-intel.csv),
pair the old application splitter at `a452e32` with the new scheduler
and lookup at `b9e24ab`. Each of the eight runs started from scratch
and matched all 162 accepts and 116 rejections.

| Intel Arena | Previous | New | Paired change, 95% CI |
| --- | ---: | ---: | ---: |
| Wall (s) | 129.54 ± 2.02 | 129.18 ± 0.76 | −0.28% [−2.31, +1.80] |
| User instructions (G) | 1,531.987 ± 0.008 | 1,524.698 ± 0.008 | −0.476% [−0.476, −0.475] |
| L2 fills (G) | 54.36 ± 0.28 | 53.72 ± 0.33 | −1.18% [−1.99, −0.36] |
| Peak RSS (GiB) | 8.84 ± 0.20 | 8.86 ± 0.30 | +0.29% [−2.68, +3.34] |

Use [two separate Proofiler recordings](evidence/guarded-profile.json).
In the new run, 45,331 of 47,803 cycle samples had a caller trace.
No recorded symbol contained `::kernel::parallel::`. Sampling can miss
a short invocation. The trace puts 72.33% of the samples in evaluation,
inference and comparison combined.

Of the 284.79 CPU seconds outside checker execution, 209.64 had ready
work. Only 75.15 had too few runnable threads. The largest such gap
spanned 6.44–13.36 s, with CSLib and Mathlib the two busiest checkers.
It accounted for 37.99 CPU seconds. Even recovering all 75.15 at the
same total CPU cost would account for 9.39 s on eight logical CPUs.
Treat this calculation as a description of that recording. Trace
collection and other processes affect its elapsed time.

Look next at the amount of evaluation done while workers are busy.
Preserve the fresh 278-export comparison and measure the change in
instructions and elapsed time outside the profiler.

#### Reproduce the comparison

* In [Intel trials](evidence/guarded-intel.csv), A is the previous
  splitter at `a452e32`, except in series 94 where A is `47fea14`.
  Series 94 and 97 use `b9e24ab` for B. The other Intel comparisons
  use the original binding lookup throughout. B in
  series 72 adds guarded premises. Series 73 groups both suspension
  tags in the existing slow path. Series 76 adds exact matching, 87
  tests a dedicated worker and 92 measures the bounded scheduler.
  Run Init and Std separately, sum time and counters within each block
  and use the larger peak. Full Arena runs check all 278 exports from
  scratch. Use four blocks (BA, AB, AB, BA), native O3, synthetic PGO,
  fat LTO and automatic worker counts. In series 83, B checks the prefix
  on every worker, C also distributes small annotations and lets. Use
  ABC, CBA, BCA, ACB. Check outcomes, work, capacity and PMU coverage.
* In [the Zen 3 experiments](evidence/guarded-grh.csv), A is the unguarded fixed prototype. B in series
  72, 76, 80, 83, 86, 87 and 92 tests guarded demand, exact matching,
  one owner per binder with exact matching, repeated prefix checks,
  checks on demand, a dedicated worker and bounded lookahead respectively.
  D uses the old application split in 72 and adds one owner per
  binder to repeated prefix checks in 83. Elsewhere D is the first
  guard. The smaller replay uses all six permutations. The larger
  replay uses BA, AB, AB, BA. Match on series, input and block. Retain
  the exact image and input hashes.
* Show means with 95% Student intervals and paired percentage changes
  with 95% intervals on the log ratio, using the [variation helper](variation.py).
  The unit of replication is a whole run. Individual samples and
  workers within a single run never count as independent repeats.

### Can a compact lookup finish GRH without slowing Arena?

A third prototype uses the existing mask when the
binding positions fit. It can test for a closed expression by reading
one word. It unpacks the endpoints on the less common path. An application
that reads only position zero keeps the original range of one, so zero
still means a closed expression. The prototype keeps
the 16-byte expression and four-byte references.

The prototype accepted all 1,468,418 GRH declarations in 1,887.33 s
on Zen 3, with 25.479 T instructions, 57.50 GiB peak and 20.38 GiB
median working set. The [run](evidence/grh-positions-check.json) charged the same work
and peak managed capacity as the first complete prototype. Each version
ran once. The [process trace](evidence/grh-positions-activity.csv) still
shows 1,253 seconds at or below 1.1 CPUs. The longest such interval
was 470 seconds. The binder split above is a separate experiment.

**Separate the effect of capturing the original scope.** First compare
the compact lookup to `a452e32`, which already has the scope correction.
Then repeat with the same two MSVC binaries. These are fresh checks with
the same budgets and sampling as the table above. Time columns give
means ± 95% Student CI. Changes are paired log ratios with 95% intervals.

| Zen 3 | Pairs | Original scope (s) | Compact (s) | Time change | Instructions | Peak working set |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Arena | 4 | 38.50 ± 0.16 | 39.04 ± 0.48 | +1.38 [+0.45, +2.33]% | +0.12 [+0.10, +0.15]% | +0.26 [−9.17, +10.67]% |
| Arena | 8 | 38.77 ± 0.30 | 38.68 ± 0.30 | −0.23 [−1.36, +0.92]% | +0.13 [+0.08, +0.18]% | −1.92 [−5.28, +1.56]% |
| NS | 4 | 31.27 ± 0.40 | 31.74 ± 0.45 | +1.51 [−0.87, +3.96]% | +0.17 [+0.16, +0.18]% | +0.02 [−2.07, +2.15]% |
| NS | 8 | 31.27 ± 0.10 | 31.63 ± 0.23 | +1.16 [+0.36, +1.96]% | +0.17 [+0.13, +0.22]% | −0.02 [−0.53, +0.49]% |

The [Windows runs](evidence/binding-positions-zen3.csv) use B for the
scope correction and D for compact lookups. In the first four blocks
A is `2e16403` and C scans the syntax for distant positions on demand.
The later eight blocks alternate BD and DB in balanced groups. The
initial Arena slowdown did not repeat. Both tests recorded more instructions.
On NS, the repeat showed a 1.16% [0.36%, 1.96%] slowdown.
Keep the scope correction and leave the compact lookup experimental.
The slower NS runs show a cost for the whole change. This comparison
cannot isolate which part of the lookup caused it.

**Intel i5-10210U.** Use each optimized binary in both ordinary and
counter trials, native O3, synthetic PGO, fat LTO and mimalloc. All
runs matched 162 accepts and 116 rejections. The table uses ordinary
times and RSS, and instructions and L2 fills from separate counter runs.
RSS sums active processes every 100 ms. Each row compares the specified
change with its own control.

| Change | Pairs per mode | Before (s) | After (s) | Time change | Instructions | L2 fills | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Capture | 3 | 130.41 ± 6.00 | 135.30 ± 13.15 | +3.71 [−1.58, +9.29]% | +0.0291 [+0.0279, +0.0303]% | +0.78 [−0.71, +2.29]% | −1.22 [−3.05, +0.64]% |
| Add distant reads | 3 | 133.13 ± 4.71 | 134.75 ± 9.10 | +1.20 [−2.83, +5.39]% | −0.0217 [−0.0227, −0.0206]% | −0.90 [−1.77, −0.03]% | +0.40 [−0.06, +0.87]% |
| Both | 4 | 133.02 ± 2.89 | 130.08 ± 4.01 | −2.22 [−4.85, +0.49]% | +0.0079 [+0.0077, +0.0080]% | +0.51 [−0.56, +1.59]% | −0.74 [−4.43, +3.10]% |

The [Intel runs](evidence/binding-positions-intel.csv) pair A with B
within the same series, input and block. Capture compares `2e16403` to
`a452e32`. Range compares `a452e32` to the new lookup. The third
arm C tests the earlier representation and the syntax scan respectively.
Combined compares `2e16403` directly to the new build. Each three-way
comparison also includes six blocks of Init and Std. The counter
fields on Linux cover user mode. Other host CPU time includes the
measurement harness and unrelated processes. Keep every pair.

#### Can we compute the same information only on demand?

A second design kept the original syntax rows. After a deep memo miss,
walk application children before the parent. Cache the completed bounds
once per graph. At an opaque binder include its whole range. As above,
a hit requires the original source, universe and the values of every
potentially relevant binding. These first trials used Intel. See
[the later comparison with the new scheduler](#can-we-avoid-the-retry-within-the-same-budget)
for the Zen 3 results.

| Workload | Pairs | Original (s) | On demand (s) | Wall change | Instructions | L2 fills | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Init + Std | 6 | 9.507 ± 0.529 | 9.242 ± 0.220 | −2.687 [−7.951, +2.878]% | +0.073 [+0.071, +0.076]% | −2.045 [−3.092, −0.987]% | +0.831 [−0.054, +1.723]% |
| Arena | 4 | 133.906 ± 4.997 | 134.056 ± 5.519 | +0.108 [−5.959, +6.566]% | −0.043 [−0.044, −0.043]% | −0.620 [−1.606, +0.376]% | +0.323 [−4.832, +5.757]% |

[Matched runs](evidence/binding-demand.csv) used the Intel recipe above
with counters throughout. A is `a452e32`. B computes bounds on demand.
Sum the two local durations and use the larger peak. Restarted the
fourth Std pair and the first Arena control after interruptions.
All 278 outcomes matched in every complete run.

**Measure which inputs reach the new table.** In [separate diagnostic
runs](evidence/binding-demand-cache.csv), Init and Std made no queries.
Each still charged 256 more bytes for the eight snapshot descriptors.
On Con-Leche, computing bounds made 243,252 hits and 118,103 misses.
The resulting evaluation lookups had 31,773 hits and 34,210 misses.
The [managed peak](evidence/binding-demand-cost.csv) rose by
10,301,224 bytes on that export. This includes changes in other live
data. The work charge changed on just three exports.

### Can two expensive declarations proceed together?

In the [diagnostic](evidence/repair-spans.csv), repairs of 962,302 and 962,301 were consecutive and serial. The first interval lasted 26.88 s and the second 29.21 s. Both declarations occur in the **same** original strict dependency closure ending at 962,302, along with 962,288. These checks can proceed concurrently once their immutable inputs are available. They need their own original environments and their own proof obligations even when one declaration depends on the other.

Test a separate scheduler on the same `2c73254` parent as the diagnostic. After the ordinary workers join, collect outstanding declarations that reached the first work window. Give two declarations separate attempts at the longer allowance before partitioning a single proof. Keep the original scope of each. Join the attempts, charge their work and sum their peak capacities. Only a success can discharge that particular obligation. Keep failed attempts in the ordinary repair queue. After a successful batch, permit more concurrent attempts up to the thread limit if the largest observed charge per attempt would still fit for each. A later graph can be larger. Stop batching if a pair fails.

Run [four fresh pairs](evidence/repair-jobs.csv) per closure in AB, BA, BA, AB order, under the same Zen 3 build, counter and 96 GiB rules as above. Both arms accepted all 63,075 declarations in the target and all 89,847 in the control. The table reports arithmetic means ± 95% Student intervals and paired changes with 95% intervals on log ratios.

| Check | Metric | Original retry | Concurrent retry | Paired change |
| --- | --- | ---: | ---: | ---: |
| 962,302 | Wall (s) | 45.82 ± 0.43 | 28.54 ± 0.16 | −37.72% [−38.42%, −37.02%] |
| | Instructions (billions) | 329.31 ± 0.06 | 325.72 ± 0.02 | −1.09% [−1.11%, −1.06%] |
| | Peak (GiB) | 2.44 ± 0.04 | 4.058 ± 0.004 | +66.15% [+63.20%, +69.16%] |
| | Median (GiB) | 1.15 ± 0.01 | 1.56 ± 0.03 | +35.93% [+33.67%, +38.24%] |
| 533,001 | Wall (s) | 10.18 ± 0.07 | 10.14 ± 0.14 | −0.39% [−2.27%, +1.52%] |
| | Instructions (billions) | 272.06 ± 0.04 | 272.07 ± 0.13 | +0.005% [−0.057%, +0.066%] |
| | Peak (GiB) | 4.83 ± 0.02 | 4.83 ± 0.01 | −0.12% [−0.53%, +0.31%] |
| | Median (GiB) | 1.07 ± 0.02 | 1.06 ± 0.01 | −0.24% [−3.34%, +2.96%] |

The target's managed peak increased from 4,463,205,542 to 5,959,708,470 bytes. The control had identical charges. Keep the scheduler experimental. It saved substantial elapsed time on the selected proof at a cost in memory, with little change in instructions. Neither closure tests what happens when two difficult graphs together exceed the process allowance. Test that case before enabling concurrent retries. The production run above used the ordinary retry order.

### Did the rigid type comparison help the serial part of GRH?

Both [working builds](evidence/rigid-zen.csv) accepted all 1,468,418 declarations of the same 61,570,595,788-byte export on Zen 3. The candidate ran first. Both used 24 logical CPUs, native PGO and fat LTO, a 96 GiB managed budget and a two-hour limit. One observation per build gives no repeatability interval.

| Full GRH | Parent `17db52a` | Candidate `05b7a34` |
| --- | ---: | ---: |
| Wall time (s) | 1,869.39 | 1,872.94 |
| Instructions (T) | 27.8270 | 27.8575 |
| OS peak / sampled median (GiB) | 60.66 / 21.13 | 60.62 / 21.15 |
| Process sample coverage (s) | 1,867.99 | 1,871.00 |
| Average active logical CPUs | 4.84 | 4.83 |
| At least 90% of CPU capacity (s) | 183.01 | 184.95 |
| At most 1.1 CPUs (s) | 819.09 | 816.95 |
| At most 1.1 CPUs with no additional reads (s) | 731.10 | 725.96 |

In each recording the first busy team used over 23 CPUs for about 166 seconds. Later, around 335 seconds after the first sample, the checker used about one CPU for 184 consecutive seconds while its read count stayed fixed. This repeats the loss of parallelism across the two builds. The process counters cannot identify the declaration or distinguish a waiting worker from a worker that exited.

Open the [candidate](evidence/rigid-grh-after.csv) alongside the [parent](evidence/rigid-grh-before.csv) in [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler). Select a target of 50% to locate the largest cumulative shortfall. It begins near 291 s on the candidate and 289 s on the parent and extends to the last sample.

```sh
python3 ../kefir-proofiler/proofiler.py service scripts/bench/evidence/rigid-grh-after.csv \
  --compare scripts/bench/evidence/rigid-grh-before.csv --cpus 24 --html grh-comparison.html
```

Each row combines at most ten consecutive one-second intervals with the same read activity and CPU bands. A change at 1.1 CPUs or at 25%, 50%, 75% or 90% of capacity starts a new row. Replaying the rows against the original samples preserved the reported durations and the 50% shortfall within 0.2 ms. The OS peak and median in the table come from the separate 50 ms measurement.

## Where did the Fermat check stop?

Both [native builds](evidence/rigid-zen.csv) declined at theorem 1,042,835
with `resource.storage` on the same 37,764,476,885-byte Fermat export. Each
checked 1,042,834 declarations and reached record 664,430,506 at byte
37,723,993,628. The managed high water marks were 17,051,430,211 bytes
on `17db52a` and 17,051,430,163 on `05b7a34`. A failed reservation can
exceed the remaining budget even when the previous peak is below 16 GiB.
These counts alone cannot identify the request that failed.

**When did the workers stop?** A one-second external observer recorded
process CPU time, cumulative read bytes and working set on the 24-thread
Zen 3 host. The [parent recording](evidence/rigid-flt-before.csv) starts
at the first sample. Split it at crossings of 1.5 and 2.5 CPU seconds per
second to distinguish the stretches near one and two busy CPUs. These are
observed averages. They do not identify individual threads or cores.

| Seconds from first sample | Mean busy CPUs | Increase in read counter (bytes) |
| ---: | ---: | ---: |
| 0–43.74 | 1.00 | 37,581,815,808 |
| 43.74–207.78 | 19.75 | 40,447,957 |
| 207.78–262.61 | 2.00 | 0 |
| 262.61–2,241.31 | 1.00 | 37,724,028,928 |

The last increase exceeds the reported input position by just 35,300 bytes.
The working set fell from over 10 GiB to below 1 GiB during this stretch.
That pattern fits the [serial retry after a worker failure](../../src/run.rs).
An allocation trace at the retry boundary can distinguish worker exhaustion
from failure while rechecking a missed declaration.

The [candidate recording](evidence/rigid-flt-after.csv) covers only its last
1,000.87 observed seconds. Align by bytes read **backwards from the last sample**.
Both reports stopped at the same record and the last read counters differed
by 134,684 bytes. In the candidate, 71 of 81 stretches without any increase
in that counter match an exact byte distance in the parent’s final stretch.
The longest candidate pause was 9,906,487,296 bytes from the last sample.
It lasted 27.42 s against 27.41 s on the parent, both averaging 0.998 CPUs.
This identifies a place to sample the computation. The process may still
be working on buffered input.

Each build ran once, so there is no repetition interval. The measurements
of declined checks stay out of repository timing totals. The CSVs combine
up to ten consecutive intervals with the same CPU band and the same read
activity, retaining endpoints, CPU time and the highest sampled working set.
To inspect a pause, run [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/8b09ffc5eac5d8218fef826ee6d9a19da62c3cda)
and select a row.

```sh
for build in before after
do
  python3 ../kefir-proofiler/proofiler.py service "scripts/bench/evidence/rigid-flt-$build.csv" \
    --read-pauses from-end --cpus 24 --html "flt-$build.html"
done
```

## What changed when partitioning was first introduced?

Compare the short-spine parent with the cooperative checker on the Intel i5-10210U. Both builds used native O3, fat LTO, synthetic PGO, mimalloc and automatic parallelism on eight logical CPUs. [Std](evidence/parts-std.csv) covers four paired blocks each for timing and counters. [Arena](evidence/parts-arena.csv) covers four paired timing blocks and two reversed counter blocks. Each Arena run checks all 278 exports afresh. All twelve returned 162 accepts and 116 rejects, with identical work charges and managed peaks on every export. A denotes the parent and B the cooperative checker in the raw data. The maximum charged capacity was 5,826,528,749 bytes.

Changes use paired log ratios and 95% Student intervals. RSS is the sum of checker resident sizes sampled every 100 ms. Shared resident pages can count more than once and spikes can fall between samples. Individual VmHWM values are the largest reported by the kernel during polling. Memory controller counts include unrelated socket traffic.

The main reason to use the new route is the long judgment above. Arena showed a small increase in user instructions. Its timing interval still allows a regression. Keep the slow 164.20 s run in the comparison. With the same demand for CPU service and the same rate per logical CPU, perfect occupancy would still take 136.68 s [131.77, 141.60] on this build, far above 60 s. Find opportunities to remove work as well as [gaps in service](README.md#proof-timelines).

### Std

| Metric | Parent | Cooperative | Change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 7.402 | 7.287 | −1.52% [−7.81, +5.21] |
| CPU (s) | 36.62 | 36.59 | −0.09% [−3.12, +3.04] |
| Peak RSS (GiB) | 3.006 | 3.090 | +2.82% [−6.44, +13.00] |
| Median RSS (GiB) | 1.835 | 1.870 | +1.85% [−7.62, +12.28] |
| User instructions (B) | 58.677 | 58.736 | +0.100% [+0.098, +0.103] |
| L2 fills (B) | 2.058 | 2.084 | +1.26% [+0.26, +2.27] |
| Retired loads missing L3 (M) | 118.66 | 120.23 | +1.34% [+0.08, +2.61] |
| Branch misses (M) | 565.38 | 563.82 | −0.28% [−0.72, +0.17] |

### Arena

| Metric | Parent | Cooperative | Change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 147.51 | 151.46 | +2.56% [−5.61, +11.44] |
| CPU (s) | 1084.0 | 1093.5 | +0.85% [−2.07, +3.87] |
| Peak RSS (GiB) | 10.137 | 10.191 | +0.50% [−3.78, +4.96] |
| Median RSS (GiB) | 7.064 | 7.040 | −0.36% [−2.59, +1.93] |
| User instructions (B) | 1640.979 | 1642.780 | +0.110% [+0.106, +0.114] |
| L2 fills (B) | 60.758 | 60.725 | −0.05% [−1.70, +1.62] |
| Retired loads missing L3 (M) | 3471.91 | 3460.54 | −0.32% [−3.26, +2.70] |
| Branch misses (M) | 14973.58 | 14908.79 | −0.43% [−1.63, +0.78] |
| IMC reads (GiB) | 1534.8 | 1513.5 | −1.24% [−20.35, +22.46] |
| IMC writes (GiB) | 462.8 | 454.0 | −1.77% [−20.86, +21.94] |
| Mathlib VmHWM (GiB) | 6.281 | 6.288 | +0.11% [−6.40, +7.07] |
| CSLib VmHWM (GiB) | 4.765 | 4.675 | −1.93% [−8.11, +4.67] |
| Cedar VmHWM (GiB) | 3.806 | 3.766 | −1.04% [−5.31, +3.42] |
| con-leche VmHWM (GiB) | 3.659 | 3.775 | +3.25% [−5.26, +12.54] |
| Arena Euler VmHWM (GiB) | 3.831 | 3.881 | +1.20% [−8.75, +12.23] |
