# When one proof outlasts its worker team

**The checker can become serial twice.** A worker can keep running after its peers finish. A failed fast check can then send the proof to an independent serial attempt. Adding more work to the ordinary queue cannot help once that queue empties.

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

**No.** The [96 GiB Windows run](evidence/zen3.json) of `2c73254` reached the one-hour limit. The runner stopped the checker and cancelled three further attempts. The reduced proof's acceptance establishes a local improvement only.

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
