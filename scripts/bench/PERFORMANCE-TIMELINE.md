# Which gaps reach the end of a proof check?

Start with a fresh [proof timeline](README.md#proof-timelines) on the machine under study. Use it to find the scope that determines the finish. A file can have a long worker tail covered by another file. A lone worker can be making rapid progress on the only remaining proof. A busy thread can also be repeating work done by all the others.

## Find the gap before choosing a queue

The first [full capture](evidence/timeline-runs.csv) used the `950ee69` checker on an Intel i5-10210U. Its 278 reports matched, with 162 accepts and 116 rejects. The timeline covers the check itself. Input digest verification, symbolization and rendering ran afterwards. At each switch subtract the count of running checkers from eight. Subtract visible ready threads too, flooring the result at zero. Integrate that last deficit until enough threads become visible to fill all eight lanes. Rank the intervals by that integral.

Between **4.364 and 11.176 seconds** the run accumulated 37.79 of the 62.02 logical CPU-seconds of shortfall. The two busiest threads belonged to CSLib and Mathlib. They ran for 6.81 s each during that interval. The [samples](evidence/timeline-shortfalls.csv) include 446 in `Run::check_here` and 128 in `check_root_scope_with_summary`, out of 1,402. Both can include inlined work. The first proof team had yet to start. Moving jobs among the proof workers could not fill this gap.

Try using the opposite end of the export queue. Keep the two foreground slots taking the largest remaining input, and allow one low-priority slot to take the smallest large input once the small queue empties. Compare three policies. Nominate a fixed background slot, give the first available slot the right to drain the tail, or give it at most one CPU's share of the unclaimed input bytes after the initial foreground pair. The last policy uses input bytes as a proxy. It cannot guarantee a bound on resident memory.

| Idle file slot | Wall (s) | Gap (CPU-s) | Ready overlaps (CPU-s) | Remaining shortfall (CPU-s) | Entire cores free (core-s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| None beyond small files | 147.81 | 86.50 | 24.48 | 62.02 | 17.37 |
| Predetermined slot | 146.81 | 67.40 | 27.57 | 39.83 | 8.85 |
| First available slot | 145.28 | 67.72 | 35.10 | 32.61 | 7.99 |
| First slot with byte quota | 146.92 | 73.59 | 26.93 | 46.66 | 11.32 |

Each row describes one capture. All four ran the same image and matched the public expectations for all 278 cases. The first available slot had the least shortfall and the shortest observed finish. Select it for a separate paired test and keep the other traces out of the time estimate.

The [worker lifetimes](evidence/timeline-workers.csv) explain a tradeoff. With a fixed slot, Init began at 11.2 s and held its process until 146.1 s. With the first available slot, Init finished at 12.95 s, but Std then lived until 145.28 s. The latter policy reduced the shortfall by 29.41 CPU-seconds. The gaps with visible ready work grew by 10.62 CPU-seconds. The trace by itself gives no confidence interval for the change in completion time.

The [full paired runs](evidence/timeline-fill.csv) compare the same binary with the ordinary policy (A) and the first available slot (B). Run the native O3 build with synthetic PGO, fat LTO and mimalloc. Use two counter pairs (AB, BA) and four direct timing pairs (two each way). The 95% intervals use Student's t on the paired log ratios. Peak and median RSS sample the aggregate of the checker processes every 100 ms. Every run matched all 278 outcomes and had identical charged work and maximum managed capacity.

| Full Arena | Ordinary | First free | Change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 147.37 | 146.06 | −0.89% [−1.76%, +0.00%] |
| CPU (s) | 1084.50 | 1091.86 | +0.68% [+0.29%, +1.07%] |
| User instructions (trillions) | 1.642785 | 1.642775 | −0.0006% [−0.0020%, +0.0007%] |
| L2 fills (billions) | 60.43 | 60.63 | +0.33% [+0.08%, +0.59%] |
| Peak RSS (GiB) | 9.985 | 10.597 | +6.07% [−4.19%, +17.44%] |
| Median RSS (GiB) | 6.996 | 7.199 | +2.79% [−7.08%, +13.71%] |

Block 4 overlapped another diagnostic. Repeat that whole pair in the same order as block 7 and retain both in the file. Substituting the original pair for its replacement gives −0.76% [−1.31%, −0.20%] for wall time. The direction is consistent, but the size is small and the primary interval includes zero. Keep the existing default. The extra service and the uncertainty in the memory cost matter when running several large files together. In particular, a gain in scheduled occupancy from 7.36 to 7.48 logical CPUs does not establish a proportional gain in throughput.

## Follow the last worker

Run con-leche, Std and Reachability one file at a time with automatic proof workers. Compare the default partitioner, which assigns each worker two ranges of declarations ordered by the input frontier, with repeated pairs of smaller ranges. Let `n` be the worker count. In the second version create `min(n, jobs / n)` rounds of `2n` ranges at the same weighted quantiles. Give worker `i` ranges `i` and `2n − 1 − i` of each round. Each worker advances in source order. This keeps each exact proof obligation, but changes which earlier values the worker can reuse.

| Export | Last two finishes apart, one trace each (s) | Wall time (s) | Wall change [95% CI] | CPU change [95% CI] | User instructions [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| con-leche | 1.50 → 1.14 | 10.55 → 10.31 | −2.25% [−3.65, −0.84] | +0.40% [−0.83, +1.65] | +2.24% [+2.24, +2.24] |
| Std | 0.29 → 0.14 | 6.61 → 6.60 | −0.10% [−6.62, +6.88] | +3.82% [+3.18, +4.46] | +1.57% [+1.57, +1.58] |
| Reachability | 1.26 → 2.86 | 2.40 → 3.09 | +28.54% [+26.08, +31.06] | −6.28% [−10.00, −2.40] | −1.92% [−1.93, −1.90] |

Use the [four pairs per mode and export](evidence/timeline-partitions.csv) for changes. A is the current scheduler and B the smaller ranges. Counter order AB, BA, BA, AB reverses for the four separate timing pairs. The builds used synthetic PGO, native O3, fat LTO and mimalloc. The intervals use Student's t on paired log ratios. The traces were collected separately. Rounded interval endpoints can coincide.

**Keep the two ranges.** On Reachability the smaller ranges even reduced sampled peak RSS by 13.93% [10.66%, 17.07%]. The important loss was in the finish. The gap ranking picked out 20.28 CPU-seconds of shortfall near the end of Reachability with the smaller ranges, up from 14.44. On Std the same edit increased service and peak RSS (+9.24% [4.88%, 13.79%]) with no clear timing improvement. These local tests are enough to stop this proposal as a general replacement. They give no estimate of its impact on an entire concurrent Arena run.

## Which worker tails are covered?

Select **Last worker** to see the CPUs between an export's final two worker finishes. Compare the elapsed interval with the [actual dispatches](evidence/timeline-tails.csv) of its final worker. When two workers run with six logical CPUs free and no ready threads, each gets three CPU-seconds of shortfall per second. A preempted worker gets none. This partitions the visible shortfall between running threads. It cannot assign responsibility for a missing dependency.

| Export and capture | Finish gap (s) | Final worker running in gap (s) | Share of shortfall (CPU-s) |
| --- | ---: | ---: | ---: |
| con-leche alone | 1.503 | 1.503 | 10.519 |
| con-leche in Arena | 3.754 | 3.064 | 0.000 |
| Reachability alone | 1.263 | 1.262 | 8.836 |
| Reachability in Arena | 1.475 | 1.475 | 3.773 |

These are observations from `lanes-coop` and `timeline-arena`, one trace per setting. An isolated check would prioritize con-leche. The suite reverses that ranking. Across the four export-queue captures the con-leche tail never overlapped a shortfall. In the first capture **all** last-worker shares together accounted for just 6.295 of 62.020 CPU-s. The earlier gap before proof teams formed was much larger.

There is also a limit on what scheduling alone can achieve. The four direct control runs retained in the queue experiment averaged 1,084.5 checker CPU-s. With eight logical CPUs and the same service cost, full occupancy would take 135.56 s [95% Student interval 134.73, 136.39]. To finish within one minute on this machine, total service must fall below 480 CPU-s. Concurrent work can change service cost through cache contention and processor frequency.

## Find the computation hidden in a short proof

The named trace gives a testable explanation for Reachability. The [four largest contributors](evidence/lanes-named-longest.csv) to the shortfall use computation to prove a proposition. Looking only at the expression frontier makes the tiny applications of the decision lemma look cheap. The data feeding those computations can be defined much earlier.

At submission, look only at monomorphic theorems whose proof applies `of_decide_eq_true` or `of_decide_eq_false` to three arguments. Keep the ordinary ranges, distribute those jobs cyclically and merge them back in source order in each lane. Preserve the original frontier on every job and use the same lane for any retry. This uses one spare word in each 104-byte job and one extra 32-bit index per selected job, with capacity charged. A user can declare a completely unrelated constant under either name. Classification can only affect scheduling. A test deliberately does that and corrupts the third argument.

With the [same three files](evidence/timeline-workers.csv), one at a time, the last two Reachability workers finished 1.263 s apart before and 0.063 s apart after the change. The combined shortfall fell from 66.23 to 56.30 CPU-s. These are two traces. Use the [separate local pairs](evidence/timeline-reflect-local.csv) to estimate the effect. All runs used automatic workers on the Intel host.

| Reachability | Before | After | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 2.381 | 1.123 | −52.85% [−53.50%, −52.19%] |
| CPU (s) | 3.888 | 3.926 | +0.98% [−1.07%, +3.08%] |
| User instructions (billions) | 11.696 | 11.298 | −3.41% [−3.42%, −3.40%] |
| L2 fills (millions) | 214.9 | 203.3 | −5.39% [−7.86%, −2.85%] |
| Peak RSS (GiB) | 0.919 | 0.951 | +3.58% [−7.69%, +16.24%] |
| Median RSS (GiB) | 0.726 | 0.658 | −9.33% [−12.95%, −5.56%] |

Use separate groups of four counter and four untraced timing pairs, with the same reversed orders and interval method as above. Sample aggregate RSS at 100 ms. The local speedup is consistent with executing similar CPU work on more cores. The peak RSS interval leaves substantial uncertainty. The maximum charged capacity fell from 954,357,084 to 948,542,108 bytes on this file.

### Does that earlier finish change the full suite?

Use the additional [full recordings](evidence/timeline-runs.csv) named `timeline-coop` (A) and `timeline-reflect` (B). The Reachability finish gap fell from 2.514 s to 0.457 s. Neither [last worker](evidence/timeline-tails.csv) received any share of shortfall in these two runs. In both cases Init was still checking when Reachability finished. This differs from the first `timeline-arena` recording, where Reachability finished last. A file's position in the critical path can change from run to run.

The candidate recording took 9.298 s longer. On the eight logical CPUs that difference amounts to 74.38 CPU-s. The Global gap lane separates three contributions.

| Single recording per build | A (CPU-s) | B (CPU-s) | B − A (CPU-s) |
| --- | ---: | ---: | ---: |
| Scheduled checker work | 1091.974 | 1095.513 | +3.539 |
| Gaps with visible ready work | 4.683 | 73.794 | +69.110 |
| Shortfall | 58.014 | 59.751 | +1.737 |

In B, 24.17 CPU-s of the amber gaps occurred between 11.28 and 39.18 s while CSLib was the only visible proof team. Another 20.67 occurred between 83.14 and 93.14 s with just the Mathlib team. The checker trace cannot identify competing work on the host. It does show why interpreting the entire difference as a cost of these proof partitions would be misleading.

Use the [separate 278-export trials](evidence/timeline-reflect-arena.csv) for performance. Each of the twelve runs matched all 162 accepts and 116 rejects. Use AB, BA for counters, then BA, AB, AB, BA for untraced timing. The intervals use the same paired method as above. IMC counts are socket-wide. One counter window overlapped offline symbolization, so use the dedicated timing runs for the finish. Short external analysis jobs can still add noise to socket counters and wall times.

| Arena | A | B | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 146.41 | 145.73 | −0.46% [−3.35%, +2.51%] |
| CPU (s) | 1082.24 | 1082.32 | +0.01% [−0.50%, +0.52%] |
| User instructions (billions) | 1642.787 | 1643.201 | +0.0252% [+0.0146%, +0.0358%] |
| L2 fills (billions) | 60.55 | 60.15 | −0.65% [−3.05%, +1.81%] |
| Retired loads missing L3 (millions) | 3408.11 | 3409.81 | +0.05% [−0.02%, +0.12%] |
| IMC reads (GiB) | 1376.6 | 1385.2 | +0.63% [−4.16%, +5.65%] |
| IMC writes (GiB) | 419.0 | 422.5 | +0.84% [−1.21%, +2.93%] |
| Peak RSS (GiB) | 10.160 | 10.050 | −1.08% [−6.39%, +4.53%] |
| Median RSS (GiB) | 7.011 | 7.076 | +0.94% [−1.33%, +3.26%] |

The [per-export ledger](evidence/timeline-reflect-ledger.csv) changed for 11 inputs. Peak managed capacity rose on seven and fell on four. The maximum across files rose from 5,826,528,749 to 5,860,586,130 bytes on Mathlib. Every repeated run in each arm reproduced the same per-file charge and peak. These numbers are independent of the RSS sampling interval.

Keep the cyclic assignment for this class of computations. Reachability by itself finished in less than half the time and used fewer instructions. Full-suite instructions rose by 0.0252% [0.0146%, 0.0358%]. The time and RSS intervals on the suite include both gains and losses. This policy addresses an observed imbalance in one class of proofs. It does not predict a gain for a different long declaration or for GRH.

## Where to look after a gap shrinks

Filter the same [CPU samples by occupancy](README.md#what-runs-when-every-cpu-is-busy). Across four [full recordings](evidence/timeline-occupancy.csv), the most common location during a shortfall was `Run::check_here`. With eight logical CPUs running, the most common location was `small_application` in all four.

| Trace | `check_here` during a shortfall | `small_application` at full occupancy |
| --- | ---: | ---: |
| Initial | 655 / 3,896 | 11,246 / 80,231 |
| First available slot | 597 / 2,933 | 10,713 / 76,029 |
| Before cyclic assignment | 582 / 3,060 | 12,610 / 88,839 |
| After cyclic assignment | 660 / 3,898 | 10,313 / 71,512 |

These are counts of observed sample locations, including inlined work. A sample represents one running thread. An almost empty machine can lose many CPU-seconds while generating very few samples. Use the integral in the Global gap lane for the scale of the shortage. Use the conditional profile to locate code. A shorter queue gap leaves substantial work inside the evaluator.

## Can the structural walk do less stack work?

The [Windows samples](PERFORMANCE-PARALLEL.md#where-does-the-full-grh-run-spend-its-serial-time) motivate a change to the [structural walk](../../src/check/environment/normalization/full/positive.rs). With depth-first traversal, the last expression pushed at a node is immediately popped. Keep it in a local variable instead. The first visit to the root needs no heap slot either.

A pending pair in the last four stack entries still suppresses an exact duplicate. Push the later siblings in the original order before testing for that duplicate. Continue to meter each visited pair and every stored frame. Keep all level pairs on the stack so the existing fallback for a whole universe obligation can truncate to the same boundary. Do not keep comparison results after the walk.

### Separate stack depth from sharing

Use the [generator](structural_controls.py) on the Intel machine. For example, `python3 -B scripts/bench/structural_controls.py 64 512 target/grid.ndjson` compares two balanced trees of the same type with different sharing. Add `--shared` to wrap those trees in six more levels of repeated subtrees. For skinny trees use `128 2048` and either `--spine left` or `--spine right`. One places a fresh copy of the atom at the innermost function application, the other at the end of the argument chain. Repeat each shape with count 16 and `--reject` to check a mismatch. For the balanced controls the mismatch is the claimed result type. For the chains it is a substituted leaf.

Run one new checker process per input with `--single-pass --proof-threads=1 --axiom-policy=allow-all-declared-axioms` and the input path in `IN`. Use native O3, fat LTO, synthetic PGO and mimalloc. For each shape time the entire `perf stat` command, including startup. These small controls locate changes in instructions. The separate, unprofiled Arena checks below measure end-to-end time. The [primary comparison](evidence/timeline-walk-combined.csv) uses the cyclic assignment in both arms. The [earlier comparison](evidence/timeline-walk.csv) tests the same change on the cooperative checker before that assignment. Both comparisons reduced instructions on all six valid shapes. Use paired log ratios with 95% Student intervals for AB, BA, BA, AB. Rounded endpoints can coincide.

| Shape | Casts | Elapsed (ms) | Change [95% CI] | User instructions (M) | Change [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| grid 32 | 512 | 53.397 → 51.849 | −3.44% [−21.18, +18.28] | 500.756 → 396.237 | −20.87% [−20.87, −20.87] |
| grid 64 | 512 | 195.296 → 168.012 | −13.97% [−14.60, −13.33] | 2219.564 → 1794.151 | −19.17% [−19.17, −19.17] |
| shared 64 | 512 | 271.538 → 235.807 | −13.16% [−14.51, −11.79] | 3111.337 → 2539.039 | −18.39% [−18.39, −18.39] |
| grid 256 | 128 | 1033.232 → 945.618 | −8.48% [−9.39, −7.56] | 10359.373 → 8641.870 | −16.58% [−16.58, −16.58] |
| left 128 | 2048 | 44.922 → 43.846 | −2.39% [−3.05, −1.74] | 302.613 → 283.665 | −6.26% [−6.26, −6.26] |
| right 128 | 2048 | 44.015 → 43.047 | −2.20% [−3.32, −1.06] | 312.121 → 295.007 | −5.48% [−5.48, −5.48] |

All six invalid controls were rejected by both builds. The six valid ones matched the public outcomes and had identical work charges and peak managed capacity. These tests cannot establish what fraction of GRH takes this path, how often comparisons repeat or whether a different strategy can avoid them entirely.

### Impact on Arena

Use the [earlier controls](evidence/timeline-walk-controls.csv) on two ordinary inputs, four pairs each with counters. Std took +1.09% [−4.96%, +7.52%] with −0.0008% [−0.0074%, +0.0058%] user instructions. Init took +0.04% [−2.95%, +3.12%] with +0.0007% [−0.0043%, +0.0057%] instructions. One Std run overlapped a short offline inspection. Managed peaks matched in all pairs.

After the scheduling change, compare the [sequential diagnostic captures](evidence/timeline-runs.csv) named `lanes-reflect` and `lanes-together`. The shortfall over the three exports went from 56.30 to 55.33 CPU-s. For con-leche the last two workers finished 1.426 s apart before and 1.406 s apart after. Use these single traces to check for a new gap. Estimate performance separately.

Use [all 278 exports](evidence/timeline-walk-arena.csv), with two reversed counter pairs followed by four untraced pairs in BA, AB, AB, BA order. A keeps the earlier stack and B carries the first child. Sample aggregate RSS every 100 ms. Each of the twelve checks reproduced the 162 accepts and 116 rejects. Use the same 95% paired intervals as above. IMC counters include the whole socket.

| Arena | A | B | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 146.51 | 147.09 | +0.40% [−2.35%, +3.22%] |
| CPU (s) | 1081.13 | 1085.29 | +0.38% [−0.37%, +1.14%] |
| User instructions (billions) | 1643.205 | 1643.172 | −0.0020% [−0.0090%, +0.0051%] |
| L2 fills (billions) | 59.98 | 61.00 | +1.70% [−8.19%, +12.66%] |
| Retired loads missing L3 (millions) | 3395.28 | 3402.43 | +0.21% [−5.82%, +6.63%] |
| IMC reads (GiB) | 1356.9 | 1365.9 | +0.66% [−28.38%, +41.45%] |
| IMC writes (GiB) | 416.3 | 418.7 | +0.56% [−14.52%, +18.30%] |
| Peak RSS (GiB) | 9.997 | 10.017 | +0.21% [−6.96%, +7.93%] |
| Median RSS (GiB) | 7.073 | 7.032 | −0.58% [−3.34%, +2.25%] |

The [resource ledger](evidence/timeline-walk-ledger.csv) changed on 44 files. A carried child occupies no stored frame. This can save a stack growth charge. No file had a higher managed peak, and the maximum remained 5,860,586,130 bytes. The suite time interval includes both gains and losses. Keep direct descent for its measured reduction in comparison work. The synthetic controls do not give an estimate of a full GRH speedup.

## Can we know a sequence lookup will miss?

The timeline showed that even a team with no work shortage spends a lot of time in application evaluation. Switch from the CPU samples to the loads that missed L3. A load in the [sequence table](../../src/check/environment/kernel/values.rs) was prominent in Std and Init. Two questions matter. Could a probe ever succeed? If we skip the probe, do we still need to read its bucket to record the new result?

Every stored sequence uses existing value IDs and then acquires a fresh result ID. The final argument of an application is particularly likely to have just been allocated. If it is still the newest value, no previous result can contain that argument. This only rules out a hit. [Earlier measurements](evidence/replay-sequences.csv) on Std found 2,692,106 such requests and no hits among them. Later requests used those results 552,706 times. [Omitting insertion as well](PERFORMANCE-REPLAY.md) lost sharing.

On insertion, a table counts previously vacant buckets to decide when to grow. Once it reaches its capacity limit, that count cannot affect growth. In a statistics build the counter still measures occupancy. Check the two changes separately and together on the same Intel machine.

| Arm | Probe when last argument is newest | Read old occupancy on insertion at capacity |
| --- | --- | --- |
| A | Yes | Yes |
| B | No | Yes |
| C | Yes | No |
| D | No | No |

All arms publish new results under the original growth and replacement rules. A hash hit still requires an exact head, prefix and argument comparison. The occupancy change applies to the bounded tables in [table.rs](../../src/check/environment/kernel/table.rs). The early miss applies only to the sequence index.

### Check which load disappeared

All four [diagnostic captures](evidence/timeline-tip-loads.csv) used the effective period of 100,007 identified in the [calibration](README.md#which-loads-coincide-with-a-busy-interval). Disassembly at the recorded offsets showed the same four-byte load of the tag in an eight-byte bucket. Across Std and Init together it accounted for 118 of 1,711 samples in A, 75 of 1,702 in B, 114 of 1,710 in C and 65 of 1,676 in D. These are locations in single traces. Only B and D can skip the initial read. A miss in B can still demand the same data later.

### Does the whole request become cheaper?

Use [four counter blocks](evidence/timeline-tip-local.csv) per input in the orders ABDC, BCAD, CDBA, DACB. Pair each variant with the control in its block. These intervals and the intervals below use Student's t on paired log ratios at 95%. Screening intervals are exploratory. All builds used synthetic PGO, native O3, fat LTO and mimalloc. The two exports each had the same result, work charge and peak managed capacity in all arms.

| Export | Arm | Time with counters | User instructions | Retired loads missing L3 | L2 fills |
| --- | --- | ---: | ---: | ---: | ---: |
| Std | B | +0.42% [−2.20%, +3.11%] | −0.122% [−0.128%, −0.115%] | −0.31% [−0.41%, −0.20%] | −1.90% [−3.02%, −0.75%] |
| Std | C | −1.03% [−1.91%, −0.14%] | −0.067% [−0.069%, −0.065%] | −0.24% [−0.58%, +0.10%] | −1.40% [−2.06%, −0.73%] |
| Std | D | −0.62% [−2.57%, +1.38%] | −0.113% [−0.117%, −0.110%] | −2.48% [−2.70%, −2.26%] | −2.68% [−4.21%, −1.12%] |
| Init | B | −0.42% [−1.82%, +1.00%] | −0.119% [−0.124%, −0.115%] | −0.28% [−0.45%, −0.10%] | −1.98% [−2.15%, −1.81%] |
| Init | C | −0.58% [−2.10%, +0.97%] | −0.059% [−0.063%, −0.055%] | −0.06% [−0.41%, +0.29%] | −0.58% [−1.50%, +0.34%] |
| Init | D | −1.15% [−2.79%, +0.51%] | −0.095% [−0.099%, −0.091%] | −2.40% [−2.69%, −2.10%] | −2.45% [−3.36%, −1.54%] |

A store may still have to obtain the cache line. In [four further pairs](evidence/timeline-tip-rfo.csv), AB, BA, BA, AB, B in that **two-arm** file denotes D above. Measure misses on demand reads and on requests for ownership (RFO) separately. Their rates need not move together.

| Export | L2 demand read misses | L2 RFO misses | All L2 fills |
| --- | ---: | ---: | ---: |
| Std | −1.83% [−2.43%, −1.23%] | +2.60% [+0.37%, +4.89%] | −2.50% [−3.20%, −1.80%] |
| Init | −2.16% [−3.47%, −0.82%] | +1.76% [+0.46%, +3.08%] | −3.54% [−4.94%, −2.11%] |

Demand read misses fell while ownership misses rose. L2 fills fell on both inputs. The narrower set of retired loads missing L3 cannot establish how the memory controller sees this tradeoff. Use independent memory counters and separate untraced timings on the full suite.

### Full check of both changes

A termination signal interrupted block 4 during its second arm. Restart the entire pair in the planned order. The unpaired control `f9c0dda574bc4ee6aa759b2bc61fb72c` checked all 278 in 163.402 s, with 1,136.56 CPU-s, 9.763 GiB peak and 6.877 GiB median RSS. Exclude it from both the means and the paired intervals. Keep every completed pair.

The [Arena pairs](evidence/timeline-tip-arena.csv) compare A with D above. Their raw rows use the labels A and B respectively. Measure counters in AB, BA order and direct time and aggregate RSS in BA, AB, AB, BA order.

| Full Arena | Before | After | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 148.06 | 144.58 | −2.36% [−4.86%, +0.21%] |
| CPU (s) | 1085.47 | 1074.13 | −1.04% [−1.59%, −0.49%] |
| User instructions (billions) | 1643.167 | 1640.533 | −0.1603% [−0.1653%, −0.1553%] |
| L2 fills (billions) | 61.15 | 59.18 | −3.23% [−6.29%, −0.07%] |
| Retired loads missing L3 (millions) | 3412.16 | 3325.44 | −2.54% [−3.68%, −1.39%] |
| IMC reads (GiB) | 1371.9 | 1354.4 | −1.27% [−4.89%, +2.49%] |
| IMC writes (GiB) | 419.9 | 418.5 | −0.33% [−2.54%, +1.93%] |
| Peak RSS (GiB) | 10.188 | 9.962 | −2.21% [−9.65%, +5.83%] |
| Median RSS (GiB) | 7.072 | 6.992 | −1.14% [−4.02%, +1.83%] |

All twelve runs reproduced every verdict and every per-export charge and managed peak. The maximum was 5,860,586,130 bytes. Aggregate checker RSS is sampled every 100 ms. The socket-wide IMC intervals span zero. The counter results support a reduction in retired user instructions and in retired loads missing L3. This does not establish an improvement in external memory bandwidth.

Keep both changes for the reduction in CPU time and traffic through the cache hierarchy. The mean elapsed time fell from 148.06 ± 0.95 s to 144.58 ± 3.41 s (95% intervals across four direct runs per image). The paired interval still allows a small slowdown. Holding service demand and the rate per CPU fixed, filling every gap on eight logical CPUs would give **134.27 ± 0.75 s**. Hitting 60 s at that rate would require reducing service from 1,074 to at most 480 CPU-seconds.

### Go back to the scheduling lanes

For the [separate diagnostic captures](evidence/timeline-runs.csv), compare `timeline-together` with `timeline-tipcap`. Recorded time fell by 4.902 s. Multiplying by eight gives 39.2 CPU-s of difference. Scheduled service fell by 22.56 CPU-s. The part of the gap overlapping visible ready work fell by 18.95 CPU-s while the unfilled shortfall **rose** by 2.29 CPU-s. A large part of the difference is outside the change in checker work. Use the independent direct pairs above for the time estimate.

With the [occupancy filter](evidence/timeline-occupancy.csv), 11,805 of the 85,361 CPU samples at full occupancy in `timeline-tipcap` were in `small_application`. The paired tags and offsets in the [load recordings](evidence/timeline-tip-loads.csv) also let us compare the bucket read just when all logical CPUs were occupied. That site had 87 of 1,274 L3 samples in A and 51 of 1,257 in D. Those two recordings cover Std and Init only. In D the load at `thunk_general+0x1c5` had 72 samples and `eval+0x340` had 55. Both read the value field at offset 16 of a 20-byte [evaluation slot](PERFORMANCE-MEMO.md#what-does-a-load-miss-tell-us). They are different callers of one table probe.

## How deep is the caller that led to evaluation?

The clock samples above repeatedly point to `small_application`. Inference and definitional equality both use it. A comparison can happen inside inference, so an inclusive profile can attribute the same evaluation to both. Which path is closer to the sampled instruction?

Use [hardware caller histories](README.md#which-path-called-the-evaluator) on the same optimized Intel binary as D. Record Std and Init in sequence with one file at a time, using a period of 25,303,129 user cycles. Repeat over all 278 with automatic file scheduling and 37,000,009 cycles. Check the event configuration and actual periods. The first recording resolved at least one Kefir caller for 4,455 of 4,677 points. The second resolved 56,507 of 59,578. The full run reproduced all public verdicts. Keep both recordings separate from the timing pairs.

Filter to **All CPUs running** and to points where `small_application` was the sampled location. From the same [observations](evidence/timeline-lbr.csv), find the first visible caller in either `kernel::infer` or `kernel::defeq`, walking outward. Repeat with only the first three visible Kefir callers. Leave a point unassigned if neither module occurs within the chosen depth.

| Input | Samples | Infer within three | Defeq within three | Infer in history | Defeq in history | Neither in history |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Init | 202 | 92 | 43 | 109 | 92 | 1 |
| Std | 288 | 111 | 67 | 132 | 154 | 2 |
| All 278 | 7,520 | 2,569 | 1,608 | 3,081 | 4,345 | 94 |

**The full-suite ranking reverses when more frames are visible.** Inference leads with a three-caller limit. With the recorded history, comparison leads. The viewer's nearest-caller menu uses the latter rule. Selecting any individual function uses an inclusive count instead. For example, 6,439 of these 7,520 points had some inference caller and 4,423 had some comparison caller. Both counts include nested work.

Hover the location to see the nearest functions. At full occupancy, `infer_inner` (2,100 points) led all individual functions. The top comparison caller was [`unfold_value`](../../src/check/environment/kernel/defeq/delta.rs) with 1,902 points, including 1,124 from Mathlib. Switch to **Unfilled gap**. Now `unfold_value` leads with 113 of the 241 samples in `small_application`. Just seven of the 113 came from Mathlib. The two leading inputs were `perf/magma-list-pair-n21` (40) and Reachability (34).

An unfolding change aimed at reducing total work needs a test on Mathlib. To check whether it lets other cores start sooner or shortens a tail, inspect the intervals for the two smaller inputs as well. A sample inside evaluation cannot tell us how often a cached reduction avoided that evaluation.

These counts describe one recording per workload. The CPU clock and cycle samples have different weights. Perf reported throttling across both recordings, and branch history is finite. Missing callers, inlined code and sampling bias can affect the ranking. There is no independent speedup estimate from a stack count.

## How much worker synchronization coincides with empty slots?

The full Intel recording with caller histories shows 522.671 thread-seconds of synchronization waits over 144.323 seconds of elapsed time. Does that explain why some CPUs were idle? First separate the process entry thread from the checker that it [starts and joins](../../src/run.rs), and the checker from the [proof workers it joins](../../src/check/environment/frozen.rs).

At each scheduler or wait transition, let `d` count the unfilled slots after allowing for ready work. For a group with `w` waiters, accumulate `min(d, w) × duration`. Repeat with all waiters together. Two groups can overlap the same empty slot. This measures overlap, with no assumption that waking a thread earlier could shorten the check.

| Synchronization in the 278-export trace | Thread time | Overlap with unfilled slots | Largest individual overlap |
| --- | ---: | ---: | --- |
| Process | 314.948 s | 25.973 CPU-s | Mathlib, 10.594 s |
| Checker | 207.701 s | 5.012 CPU-s | CSLib, 1.206 s |
| Worker | 21.480 ms | 1.099 CPU-ms | Reachability, 148 µs |

Use [the wait buttons](README.md#do-the-waits-overlap-a-shortage-of-work) to see each interval. The Mathlib process entry thread slept in `futex_do_wait` for almost the entire check. Its checker and workers kept running. In CSLib the checker slept from 34.029 to 35.236 s while six workers ran for at least part of the interval. It waited again until the last worker finished at 35.673 s. The largest exposed worker synchronization wait was in `rwsem_down_write_slowpath`. The trace does not identify a contested application lock there.

Across [nine full Arena recordings](evidence/timeline-waits.csv), worker synchronization overlapped **0.452 to 7.268 CPU-ms** of unfilled slots per run, below 0.02% of the shortfall in each. Those recordings include different scheduling policies, binaries and sampling events. The range is descriptive. On the three live GRH stack recordings the total overlap across all recorded wait classes was at most 188 µs in each window. Only threads visible to the live collector enter that count.

These observations give little reason to start by replacing blocking primitives in the workers. They leave open the cost of spinning, atomics, scheduling dependencies and work that was never dispatched. The CSV repeats the combined overlap and shortfall on each row of a recording. The example column identifies a single wait. Its overlap is the time that wait spent with any shortfall.

## Is head reduction large enough to reach a minute?

[Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/commit/891383d05cb9b03ead1e5ba92f0bd586583d7aae)
recorded four separate checks of all 278 exports on the Intel i5-10210U.
Use the 32-bit source keys at `4bdee6b` (plain), lookup on each successor
(carry), [chain compression](PERFORMANCE-MEMO.md#what-if-the-longest-reduction-is-requested-first)
at `169fd70` (compress) and an experimental 24-byte value row on top
of compression (packed). Record scheduler switches and last branch
records every 43,000,019 user cycles. Keep these profiles separate
from throughput measurements.

[Group the eight logical CPUs by physical core](evidence/memo-cores.csv).
In the compression run the four pairs spent 88.2% to 90.5% of available
time running the checker. It used 980.5 of 1,094.2 CPU-seconds.
For 56.89 to 56.90 CPU-seconds there were too few running or ready
threads. Eliminating that shortfall would save about 7.1 seconds at
eight-way throughput. Other processes also competed for CPU time.
Even eliminating the whole gap leaves about 122.6 seconds at the
observed cost per unit of work.

[Replay the sampled call stacks](evidence/memo-coverage.csv) with a
hypothetical 4× speedup inside each scope. Keep the same total unused
CPU time. Use the union of inclusive stacks so a nested call counts
once. Select `::whnf` and `::unfold_value` for head reduction, including
core normalization. For the last row use

```sh
python3 proofiler.py budget timeline.html --bound-exits --target 60 --factor 4 \
    --under ::infer_inner ::source_miss ::defeq_with
```

| Workers at 4× inside | plain | carry | compress | packed |
| --- | ---: | ---: | ---: | ---: |
| Head reduction and unfolding | 118.41 s | 112.59 s | 120.31 s | 122.38 s |
| Equality | 93.03 s | 87.21 s | 94.51 s | 96.27 s |
| Inference and evaluation misses | 64.53 s | 58.20 s | 65.10 s | 67.05 s |
| Inference, evaluation misses and equality | 57.65 s | 51.28 s | 58.29 s | 60.07 s |

These are projections from one trace per build. The compression
trace has at most 6.38 ms of unobserved CPU time at two non-worker
exits. For each trace, bound the missing work by the free lanes
during those intervals. Every additional second of fixed work
removes a second from the gap, so the projection with unchanged
gaps stays the same. Missing worker exits still invalidate this
analysis. Sampling, inlining and throttling introduce other errors.
The 60.07 s projection cannot distinguish success from failure at
the deadline.

Head reduction alone has too little scope. The next prototype needs
to remove work spanning application inference, deferred evaluation
and definitional equality. Measure the cost of handing values between
them on real proofs. The last row includes work that a change at the
boundary may never reach.

## Does starting the first proof team earlier keep workers busy?

The first team can finish **before** the machine runs short of work. In a fresh Intel capture the ordinary Mathlib workers started 35.95 s after the suite began. Starting them at 1.03 s instead left a 43.19 s interval with no Mathlib proof team. Other exports could fill only part of that interval.

Test two single pauses in the streaming decoder. Use the existing parallel threshold of 2,048 jobs per logical CPU as the first batch size. For a second trial use four times as many jobs, aiming to reach the end of the initial small-file work around four seconds. Partition that prefix using the usual cost and reflection rules. All workers borrow the same immutable input and join before the decoder resumes. Remember a complete successful prefix. A miss leaves the batch pending for normal verification at end of input, since repair can rewind the decoder. No partial pass supplies a final answer.

| Mathlib dispatch | First team (s) | Second team (s) | Shortfall before / between (CPU-s) | Entire suite shortfall (CPU-s) | Per-core use, both siblings |
| --- | ---: | ---: | ---: | ---: | ---: |
| Normal | 35.95–127.67 | — | 50.03 / — | 59.89 | 88.4–90.9% |
| 16,384 jobs | 1.03–1.92 | 45.10–144.02 | 0.12 / 67.40 | 98.37 | 84.5–86.5% |
| 65,536 jobs | 4.98–13.75 | 48.49–143.67 | 0.21 / 53.30 | 72.19 | 82.0–87.7% |

Run [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/4709f9e) on each complete 278-export trace.

```sh
python3 ../kefir-proofiler/proofiler.py waves timeline.html --export mathlib
```

The [windows](evidence/dispatch-waves.csv) group overlapping worker lifetimes for one export. Count all checker threads when computing the shortfall. Integrate the deficit below eight running **or ready** threads. Use the last column to select a window in that capture. The [physical core ranges](evidence/dispatch-cores.csv) divide observed checker time on both siblings by twice the elapsed time. At most 0.006 CPU-s per trace is uncertain at thread exits. There is only one capture per policy, with other processes active. The ranges describe different cores and cannot measure repeatability.

### Did a pause improve the end-to-end result?

Compare the ordinary path (A) with 16,384 jobs (B) in AB, BA, BA, AB order on the same eight logical CPUs. Both used native O3, synthetic PGO, fat LTO and mimalloc. Sum [Init and Std](evidence/dispatch-local.csv), using the larger peak. The [full runs](evidence/dispatch-arena.csv) time all 278 exports and sample aggregate resident memory at 100 ms intervals. Each change uses a paired Student interval on log ratios. All intervals are 95%.

| Metric | Init + Std, A → B | Local Δ % [95% CI] | Arena, A → B | Arena Δ % [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Wall (s) | 12.90 ± 1.92 → 14.37 ± 3.14 | +10.91 [−7.32, +32.73] | 145.78 ± 3.04 → 147.25 ± 8.28 | +0.97 [−5.04, +7.36] |
| CPU (s) | 54.11 ± 2.10 → 55.56 ± 3.69 | +2.64 [−2.29, +7.81] | 993.82 ± 15.67 → 1006.88 ± 36.77 | +1.30 [−0.87, +3.52] |
| Instructions (G) | 82.893 ± 0.003 → 85.770 ± 0.002 | +3.470 [+3.466, +3.475] | 1488.593 ± 0.005 → 1503.648 ± 0.005 | +1.011 [+1.011, +1.012] |
| L2 fills (G) | 2.830 ± 0.012 → 3.017 ± 0.068 | +6.59 [+4.21, +9.03] | 52.669 ± 0.689 → 54.628 ± 1.168 | +3.71 [+2.81, +4.63] |
| Branch misses (G) | 0.691 ± 0.001 → 0.719 ± 0.003 | +4.07 [+3.71, +4.42] | 11.601 ± 0.009 → 11.632 ± 0.016 | +0.27 [+0.12, +0.41] |
| Peak RSS (GiB) | 2.582 ± 0.059 → 2.402 ± 0.078 | −6.99 [−11.68, −2.05] | 8.707 ± 0.249 → 9.145 ± 0.162 | +5.04 [+1.50, +8.71] |

The paired time difference was +1.47 s [−7.63, +10.58]. All eight runs matched the same 162 accepts and 116 rejects. [Work charges](evidence/dispatch-charges.csv) rose on all seven exports with a changed ledger. [Con Leche](evidence/dispatch-exports.csv) accounted for 9.12 of the 15.06 billion extra user instructions. A successful early prefix changes the assignment of the later proofs and loses private worker state at the join. An unsuccessful one can repeat work. These counters do not separate the two effects.

The local peak saving reversed on the full suite. Mathlib was resident at [every combined peak](evidence/dispatch-peaks.csv). It overlapped with Con Leche or Cedar in A and with Euler or Cedar in B. [Mathlib’s own sampled peak](evidence/dispatch-resident.csv) rose by 6.77% [1.94%, 11.82%] while its maximum managed charge **fell** from 5,894,688,402 to 5,818,851,046 bytes. The aggregate median rose 12.05% [6.99%, 17.35%].

Keep the existing dispatch. Starting sooner was possible, but it increased instructions, L2 fills and peak RSS. The next scheduler needs enough independent work to cover a measured interval of low demand without holding up the decoder. Measure the gap between successive teams and the time to the last team along with the time to the first.

## What if an idle reader starts a third large export?

[Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler) found a
39.75 CPU-second shortfall before the first proof team on the compact
worker. Could another reader keep workers busy during that interval
without holding up Mathlib?

A uses [the ordinary runner](arena.py) with two foreground readers and
six background lanes on eight logical CPUs. In B move one additional
large export to the front of the background queue. Choose the largest
remaining one up to a worker's share of the smaller foreground input,
`size[1] × foreground_jobs / cpus`. This selects Std here. Only change
the queues when there are two foreground readers and at least one
background lane. Use the existing Linux idle scheduling policy, all
available CPUs and the same optimized `2753175` checker in both arms.

| [One trace per schedule](evidence/idle-phases.csv) | A | B |
| --- | ---: | ---: |
| First proof team starts (s) | 11.33 | 3.80 |
| Mathlib proof team starts (s) | 34.73 | 38.90 |
| Too few running or ready checker threads (CPU-s) | 66.99 | 45.13 |
| CPU time outside the checker despite ready work (CPU-s) | 28.50 | 49.62 |
| Other host activity (CPU-s) | 38.18 | 58.54 |
| Elapsed (s) | 126.23 | 127.37 |

These traces diagnose scheduling. Bounds on missing exits move each
gap by less than 0.005 CPU-seconds. The two kinds of gaps partition
time outside the checker. Other host activity overlaps those gaps.
A shorter initial gap can coexist with a later start for Mathlib.
In B the first team finished at 11.25 s. The next one started at 14.12 s,
leaving a new shortfall of 17.23 CPU-seconds.

[Four paired blocks](evidence/idle-reader.csv) without tracing used
the same native O3, synthetic PGO and fat LTO build on the i5-10210U.
Each run checked 278 fresh exports with 162 accepts, 116 rejections and
identical work and managed peak charges per export. Per-export times
include the effects of concurrent work. The RSS sampler targeted 100 ms between samples. The longest interval
was 121 ms. Std uses the highest observed process high-water mark.
Intervals use 95% Student estimates for means and paired log ratios.

| Metric | Control | Experiment | Change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 130.384 ± 7.896 | 129.739 ± 8.081 | -0.50 [-6.68, +6.09] |
| CPU (s) | 908.883 ± 7.725 | 920.551 ± 7.665 | +1.28 [+0.78, +1.79] |
| Instructions (G) | 1443.064 ± 0.007 | 1443.064 ± 0.007 | 0.0000 [-0.0007, +0.0006] |
| L2 fills (G) | 49.826 ± 0.241 | 50.070 ± 0.406 | +0.49 [-0.32, +1.31] |
| Mispredictions (G) | 11.745 ± 0.026 | 11.759 ± 0.012 | +0.12 [-0.18, +0.42] |
| Peak RSS (GiB) | 8.209 ± 0.249 | 8.308 ± 0.386 | +1.19 [-3.19, +5.77] |
| Median RSS (GiB) | 5.401 ± 0.153 | 5.479 ± 0.173 | +1.46 [-2.92, +6.03] |
| Std (s) | 10.985 ± 1.825 | 14.590 ± 3.151 | +32.51 [+11.96, +56.83] |
| Std start (s) | 115.175 ± 7.816 | 0.002 ± 0.001 | — |
| Std peak RSS (GiB) | 2.234 ± 0.128 | 2.144 ± 0.054 | -3.96 [-10.79, +3.38] |
| CSLib (s) | 35.127 ± 3.025 | 38.637 ± 3.983 | +9.94 [+2.95, +17.40] |
| Mathlib (s) | 126.021 ± 7.671 | 129.397 ± 8.070 | +2.68 [-2.74, +8.39] |
| Other CPU (s) | 80.417 ± 60.740 | 82.644 ± 61.679 | +0.61 [-69.49, +231.81] |
| Host memory traffic (GiB) | 1374.060 ± 104.536 | 1376.075 ± 96.290 | +0.16 [-7.48, +8.43] |

Keep the current queue policy. Std started about 115 seconds earlier and
took longer to run, as did CSLib. Aggregate checker CPU time increased
1.28% [0.78%, 1.79%]. The wall-time interval still allows effects in both
directions. In a scheduling trial, measure time to the **last** large
team's completion along with the size of the initial gap.
