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
