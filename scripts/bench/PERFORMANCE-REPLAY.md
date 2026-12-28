# Replaying argument sequences

[Replaying short lists on the stack](../../src/check/environment/kernel/spines.rs) removed 0.476% [0.471%, 0.481%] of the user instructions to check Arena. Wall time was unchanged within the measurement resolution. The alternative of discarding more memo entries reduced some cache misses but raised the amount of work elsewhere.

## Which temporary data does replay need?

Kefir stores a function's arguments and projections in reverse order. When a definition unfolds, the evaluator must apply some or all of that sequence to the new head. It used to collect the cell IDs in a reusable vector, reverse them, read the cells again and replace each ID with the argument it names. The pool [charges the vector's capacity](../../src/check/environment/kernel/scratch.rs) even between uses. A replay can also recurse, so another call can need a buffer while the first one is still in use.

[Count the suffixes](evidence/replay-counts.csv) **after** splitting off any arguments the caller consumed. A suffix with no projections can go straight to the existing application routine.

| Export | Replay calls | Up to eight arguments, no projection | Longer, no projection | Contains projection |
| --- | ---: | ---: | ---: | ---: |
| Std | 1,198,348 | 1,171,508 | 22,073 | 4,767 |
| Init | 771,968 | 759,315 | 10,518 | 2,135 |
| Cedar | 1,659,802 | 1,613,910 | 41,931 | 3,961 |

This includes empty suffixes. Eight is the checker's existing small-application bound. The [short walk](../../src/check/environment/kernel/spines.rs) borrows the graph to fill an eight-word stack array backwards. It follows each link because consecutive arguments can come from different allocations. No graph mutation, forcing or reduction happens until the walk succeeds. A projection or a ninth argument sends the **entire** replay through the original path. An empty suffix returns the input unchanged. The borrow ends before [applying the arguments](../../src/check/environment/kernel/eval.rs), so each nested replay can use its own array. The argument IDs refer to the original values throughout.

This removes temporary cell IDs and a second walk. A pool hit already avoided an allocator call. The experiment makes no assumption about heap allocations per replay. It also leaves in place the [reclamation needed during long reductions](PERFORMANCE-REGIONS.md). Neither tracing checkpoint fired in the earlier Arena measurement.

## Is the comparison itself redundant?

In [one fresh profile](evidence/replay-profile.json) of the parent across all 278 exports, sample user cycles with a period of 7,612,543 and record call chains with Intel's last branch records. Starting at the leaf, classify each sample by the first visible evaluator, inference or comparison frame. Of 291,271 samples, 45.03% reached evaluation first, 25.78% inference, 19.10% comparison and 10.09% none of the three. An evaluator call can serve a comparison. Adding inclusive function totals would count the same time more than once. Inlining and limited stack depth affect these classifications.

To test whether more memoization could eliminate the requests, record each successful comparison of two distinct handles in an unbounded diagnostic set for that kernel invocation. Check both orders. From the next call's entry to its return, count the kernel's metered steps. For each condition separately, take the union of the intervals so that a repeated child of a repeated parent counts once. Count even the repeats already answered by a cache. Do not change any answer.

| Export | Entries after an earlier success | Steps covered | Total kernel steps | Share |
| --- | ---: | ---: | ---: | ---: |
| Std | 2,783,341 | 2,831,466 | 531,749,201 | 0.53% |
| Init | 1,208,822 | 1,237,781 | 263,039,683 | 0.47% |
| Cedar | 4,173,938 | 4,241,573 | 859,371,569 | 0.49% |

The [counts](evidence/replay-equality.csv) measure opportunities in this execution. They are neither CPU shares nor guaranteed savings. The set ignores the mode of the second request and does not prove that the same decision is available there. In Std, 2,783,340 of the 2,783,341 later calls themselves returned success. Even one exception matters to a checker.

A second diagnostic joined successful pairs into equivalence classes. That raised coverage to 4.12% of Std's steps. The extra pairs would require a different justification. The [Arena results for Lean 4.28](https://arena.lean-lang.org/round/2026-09/checker/official-v4.28.0/) include examples where the comparison procedure is nontransitive. [Lean subsequently replaced the union-find cache](https://github.com/leanprover/lean4/pull/14806) because it made results depend on the order of earlier queries. Kefir keeps direct comparisons. None of these diagnostic sets can answer a query in the measured binary.

## When is recording an inevitable miss worthwhile?

On two additional parent runs, sample retired user loads that miss L3 using Intel precise events every 2,053 occurrences. A load in the argument sequence table accounted for 3,681 of 53,463 Std samples and 2,281 of 29,889 Init samples. A load in the source memo inside `thunk_general` accounted for 3,522 and 2,113 respectively. These are single-run event counts. A miss can overlap other work.

A sequence result gets its ID after its arguments. If an argument is the most recently issued value in this graph, no existing result can contain it. Count subsequent hits on the result stored by each such request.

| Export | Sequence probes | Newest ID among arguments | Hits then | Later hits on those inserts | Different inserts hit later |
| --- | ---: | ---: | ---: | ---: | ---: |
| Std | 10,432,450 | 3,973,127 | 0 | 792,487 | 428,510 |
| Init | 6,427,928 | 2,350,638 | 0 | 497,653 | 298,083 |
| Cedar | 14,249,419 | 5,125,009 | 0 | 1,170,803 | 583,448 |

In [this diagnostic](evidence/replay-sequences.csv), a later hit can count many times for one insertion. Skipping the initial probe is different from skipping publication. A result could be needed again even if it had no chance of being found at birth. The diagnostic's per-graph log added 192 bytes to each export's managed peak. Its work charges matched the parent. The comparison and suffix counters above matched both charges exactly. All three diagnostics ran separately from the performance measurements.

## Could placement improve reuse?

In a [simulation alongside the real table](evidence/replay-placement.csv), the control had to predict every real hit and miss. For the alternatives, leave the within-region index bits from the original hash. Choose the region by the last or largest argument ID multiplied by one or four. Try regions of 64, 512 and 4,096 slots. Treat a group of eight consecutive slots as cold if this table has not looked there in the preceding 512 or 4,096 requests.

For instance, on Std the control recorded 7,824,056 cold probes at distance 512 and 2,865,884 hits. Using the last argument with stride one and 64 slots per region gave 3,224,859 cold probes and 2,643,558 hits. Better locality can cost sharing. This model holds the request stream fixed, ignoring changes in subsequent allocation and other data occupying the machine's caches. It does not estimate processor misses or elapsed time.

## How did the other approaches fare?

Use the same parent in each group. Each local screen tests four images in the orders ABDC, BCAD, CDBA and DACB with A as the parent. The rows below follow B, C and D in order for each group. Columns show paired percentage changes except the last column, which gives the difference in peak managed capacity. This is a single-input, eight-CPU comparison with counters enabled. It is useful for choosing candidates. It has limited power to distinguish small differences in finish time.

* **Replay.** `replay` collects up to eight values in the caller. `gather` fuses two walks in a separate routine that collects all the arguments of a projection-free spine. `both` applies the two edits together. On Std the combination saved 0.629% [0.628%, 0.631%] of instructions and increased L2 fills by 2.06% [1.00%, 3.13%].
* **Code size.** Compile `eval_node` once in `unify` or `probe_source` once in `probe`. Let the compiler decide about inlining those two functions, `eval_leaf` and `eval_memoized` in `dispatch`. None saved instructions on either input.
* **Source memo.** `shorts` is the reviewed version of `replay` with the read-only walk on the cell store. `direct` bypasses the exact source memo when preparing an argument already known to be a bounded neutral application. The graph can still share equal results. `directwide` restricts the bypass to a loose variable range of three or more. In both cases L3 misses fell but instructions increased on both inputs.
* **Environment lookups.** Std read 231,427,225 parent links in 39,249,642 indexed lookups. Only 10,575,436 links were on walks whose every parent immediately preceded its child in memory. Reserve a fourth word in each 12-byte row in `pad`. Use a link to the second ancestor in `pair` or to the fourth in `jump`, preserving the work charge for each lookup. On Std even the four-link shortcut incurred 64 MiB more managed capacity and raised L2 fills by 3.18% [2.30%, 4.07%].
* **Recording a miss.** `last` and `highest` use an empty weak-head cache word on the last or highest-numbered argument to store a sequence ID and its arity. Normalization can displace it. A candidate still has to match the head, universe instance, prefix and every argument. `skipnew` omits both lookup and insertion when any argument is newest. Skipping those writes cost about 61 MiB per input, even though the initial probes could never hit.
* **Selective bypass.** On Std, [after a miss in the nearby table](evidence/replay-ready.csv), the exact memo hit on 521,980 of 572,990 closed neutral preparations, 240,095 of 1,153,886 with loose range one or two, and 3,526,266 of 7,532,054 with a larger range. `simple` tests bypassing only the middle group. `complex` tests bypassing for exact plain masks with more than four reads, which cannot use the four-binding packed key. `either` tests their union. In the diagnostic, the final mask bin includes unavailable masks as well as counts of nine or more. The step counts are inclusive and overlap for nested preparations.

<details>
<summary>Local screens with counterbalanced orders</summary>

| Std variant | Wall [95% CI] | User instructions [95% CI] | L2 fills [95% CI] | Retired loads missing L3 [95% CI] | Δ managed MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| replay | −3.45% [−8.44, +1.81] | −0.533% [−0.535, −0.531] | −0.13% [−0.83, +0.58] | −0.27% [−1.19, +0.66] | -0.001 |
| gather | −1.12% [−6.46, +4.52] | −0.054% [−0.056, −0.052] | −1.28% [−2.03, −0.52] | −0.10% [−0.98, +0.79] | 0 |
| both | −2.07% [−9.72, +6.22] | −0.629% [−0.631, −0.628] | +2.06% [+1.00, +3.13] | −0.31% [−1.17, +0.55] | -0.001 |
| unify | +0.51% [−4.14, +5.38] | +0.421% [+0.415, +0.428] | −0.92% [−1.57, −0.26] | −0.09% [−0.64, +0.47] | 0 |
| probe | +2.83% [−2.71, +8.69] | +1.965% [+1.958, +1.972] | −1.66% [−2.70, −0.61] | +0.48% [−0.57, +1.55] | 0 |
| dispatch | −0.22% [−3.80, +3.50] | +0.641% [+0.636, +0.645] | +7.84% [+7.01, +8.68] | +0.39% [+0.08, +0.71] | 0 |
| shorts | −2.38% [−7.95, +3.52] | −0.525% [−0.531, −0.520] | +0.60% [+0.32, +0.88] | −0.07% [−0.49, +0.35] | -0.001 |
| direct | −2.23% [−4.63, +0.23] | +3.152% [+3.150, +3.155] | −0.51% [−1.95, +0.95] | −4.32% [−4.65, −3.98] | -259.060 |
| directwide | −3.53% [−10.14, +3.57] | +2.134% [+2.132, +2.136] | +0.38% [−0.92, +1.70] | −4.28% [−4.72, −3.84] | -261.241 |
| pad | +0.52% [−0.83, +1.89] | +0.428% [+0.424, +0.433] | +0.59% [−0.78, +1.97] | +0.42% [+0.15, +0.69] | +64.000 |
| pair | +0.92% [−0.43, +2.30] | −0.142% [−0.146, −0.139] | +3.31% [+1.66, +4.99] | +0.42% [−0.00, +0.84] | +64.000 |
| jump | +0.08% [−1.23, +1.40] | −0.976% [−0.981, −0.970] | +3.18% [+2.30, +4.07] | +0.71% [+0.32, +1.10] | +64.000 |
| last | −0.80% [−5.66, +4.31] | −0.402% [−0.403, −0.401] | −0.09% [−1.58, +1.42] | −3.20% [−4.38, −2.01] | +79.611 |
| highest | +0.10% [−9.48, +10.70] | −0.367% [−0.370, −0.364] | +1.19% [−0.49, +2.91] | −4.38% [−6.37, −2.35] | -0.319 |
| skipnew | +2.11% [−3.32, +7.85] | +1.348% [+1.344, +1.352] | +3.61% [+2.36, +4.86] | −2.39% [−3.90, −0.86] | +60.911 |
| simple | −4.65% [−15.07, +7.05] | −0.339% [−0.342, −0.336] | +1.62% [+0.41, +2.85] | −0.83% [−2.56, +0.93] | -139.959 |
| complex | −1.98% [−15.15, +13.24] | −0.610% [−0.616, −0.603] | +0.73% [−0.29, +1.76] | −1.67% [−4.04, +0.76] | -254.286 |
| either | −7.83% [−22.59, +9.74] | −0.780% [−0.785, −0.776] | +2.18% [+0.26, +4.14] | −4.47% [−7.78, −1.04] | -253.623 |

| Init variant | Wall [95% CI] | User instructions [95% CI] | L2 fills [95% CI] | Retired loads missing L3 [95% CI] | Δ managed MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| replay | −1.66% [−5.91, +2.79] | −0.585% [−0.590, −0.579] | +0.36% [−0.77, +1.51] | −0.04% [−0.38, +0.29] | −<0.001 |
| gather | −1.14% [−5.59, +3.52] | −0.062% [−0.067, −0.057] | −1.19% [−1.96, −0.41] | −0.21% [−0.73, +0.32] | 0 |
| both | −1.88% [−7.34, +3.89] | −0.702% [−0.708, −0.696] | +1.94% [+0.77, +3.12] | −0.33% [−0.62, −0.04] | −<0.001 |
| unify | +1.80% [−2.17, +5.93] | +0.470% [+0.466, +0.473] | −0.27% [−0.85, +0.32] | −0.14% [−0.57, +0.28] | 0 |
| probe | +0.32% [−2.15, +2.86] | +2.043% [+2.039, +2.048] | −1.53% [−2.76, −0.29] | −0.02% [−0.36, +0.32] | 0 |
| dispatch | +0.71% [−3.68, +5.29] | +0.661% [+0.659, +0.662] | +7.88% [+7.45, +8.32] | +0.42% [+0.30, +0.53] | 0 |
| shorts | +1.49% [−4.60, +7.95] | −0.579% [−0.581, −0.577] | +0.80% [−0.59, +2.20] | +0.33% [−0.86, +1.52] | −<0.001 |
| direct | +3.97% [−0.48, +8.61] | +4.630% [+4.623, +4.637] | +2.59% [+1.40, +3.79] | −3.46% [−4.36, −2.55] | +55.493 |
| directwide | +0.61% [−4.40, +5.89] | +3.621% [+3.619, +3.623] | +4.05% [+3.21, +4.89] | −3.26% [−3.66, −2.86] | +13.202 |
| pad | +2.89% [−3.36, +9.55] | +0.464% [+0.460, +0.468] | +1.31% [+0.63, +1.99] | +0.52% [−0.26, +1.30] | +40.000 |
| pair | +2.51% [−2.19, +7.44] | +0.047% [+0.044, +0.051] | +4.22% [+3.27, +5.18] | +0.12% [−0.02, +0.27] | +40.000 |
| jump | +0.95% [−2.04, +4.04] | −0.579% [−0.585, −0.573] | +4.00% [+2.91, +5.10] | +0.55% [+0.03, +1.07] | +40.000 |
| last | +2.52% [−4.13, +9.62] | −0.249% [−0.254, −0.245] | +0.22% [−1.23, +1.68] | −2.09% [−2.87, −1.29] | +0.507 |
| highest | +2.18% [−7.34, +12.67] | +0.120% [+0.118, +0.123] | +2.14% [+0.39, +3.92] | −3.13% [−6.24, +0.09] | +12.130 |
| skipnew | +0.18% [−4.91, +5.53] | +1.455% [+1.447, +1.463] | +2.87% [+1.98, +3.76] | −1.96% [−3.00, −0.91] | +61.112 |
| simple | −1.65% [−10.04, +7.53] | +0.320% [+0.313, +0.327] | +2.31% [+0.24, +4.42] | −0.76% [−5.29, +3.97] | +15.555 |
| complex | +1.56% [−11.21, +16.17] | +0.316% [+0.313, +0.320] | +2.59% [+1.89, +3.29] | +0.79% [−1.35, +2.98] | +0.009 |
| either | +0.27% [−9.70, +11.33] | +0.551% [+0.547, +0.556] | +4.14% [+3.30, +4.98] | −1.78% [−3.55, +0.03] | +26.800 |

</details>

## How was the choice checked?

Compare the parent (A) with the short replay in `8dbd61d` (B). Use all eight logical CPUs of an Intel i5-10210U with automatic worker selection, synthetic PGO, native O3, fat LTO and mimalloc. The [build records](evidence/replay-images.json) pin the variants and allocator. The Linux baseline was built from `dd418d0`. Its checker sources match the parent used to construct the variants. The intervening documentation and Windows receipts do not affect checking.

* [Screen only](evidence/replay-screen.csv) on Std and Init. Retest the selected candidate independently on [Std](evidence/replay-std.csv) and [all 278 exports](evidence/replay-arena.csv). Every full run matched the expected 162 accepts and 116 rejects, including the non-accounting fields. Each run started a new checker for each input.
* For wall, CPU and resident memory use four direct pairs per workload. Sample aggregate RSS every 100 ms. For user instructions and cache events use four separate counter pairs on Std and two on Arena. The controller measures system-wide traffic. Use a 95% minimum counter coverage. Two attempts fell below this threshold at 88% and 79%. Repeat one counter pair and one direct pair affected by overlapping activity, preserving their order. The tables use the replacements once each.
* Report means and paired percentage changes with 95% Student intervals on log ratios. Screens are exploratory. The two Arena counter pairs give only one degree of freedom. In particular the memory traffic estimates are imprecise.
* The [ledger differences](evidence/replay-ledger-B.csv) were reproducible. Peak charges fell on 22 inputs and rose by 96 bytes on one. Only Mathlib changed work, down 4,038 units. Its managed peak went from 5,826,529,773 to 5,826,528,749 bytes. A process can own more memory than its managed charge.

## Std

| Metric | Parent | Selected | Change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 6.624 | 6.577 | −0.69% [−3.06, +1.74] |
| CPU (s) | 34.34 | 34.52 | +0.51% [−0.59, +1.61] |
| Peak RSS (GiB) | 2.990 | 3.028 | +1.26% [−4.33, +7.17] |
| Median RSS (GiB) | 1.841 | 1.850 | +0.52% [−5.72, +7.18] |
| User instructions (B) | 58.988 | 58.677 | −0.528% [−0.533, −0.523] |
| L2 fills (B) | 2.001 | 2.015 | +0.70% [−0.13, +1.55] |
| Retired loads missing L3 (M) | 112.33 | 112.35 | +0.02% [−0.96, +1.00] |
| Branch misses (M) | 562.21 | 563.99 | +0.32% [+0.06, +0.58] |

## Arena

| Metric | Parent | Selected | Change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 147.06 | 147.06 | +0.00% [−0.89, +0.91] |
| CPU (s) | 1083.5 | 1082.3 | −0.12% [−0.27, +0.04] |
| Peak RSS (GiB) | 9.942 | 9.967 | +0.26% [−3.40, +4.05] |
| Median RSS (GiB) | 7.044 | 6.982 | −0.89% [−2.04, +0.28] |
| User instructions (B) | 1648.834 | 1640.981 | −0.476% [−0.481, −0.471] |
| L2 fills (B) | 60.246 | 61.203 | +1.59% [−2.62, +5.98] |
| Retired loads missing L3 (M) | 3473.66 | 3600.00 | +3.66% [−14.08, +25.05] |
| Branch misses (M) | 14935.59 | 15022.57 | +0.58% [−0.24, +1.41] |
| IMC reads (GiB) | 1527.7 | 1770.9 | +16.38% [−48.94, +165.29] |
| IMC writes (GiB) | 457.9 | 537.4 | +17.61% [−28.71, +94.03] |
| Mathlib VmHWM (GiB) | 6.264 | 6.073 | −3.02% [−8.76, +3.08] |
| CSLib VmHWM (GiB) | 4.752 | 4.753 | +0.03% [−3.50, +3.68] |
| Cedar VmHWM (GiB) | 3.739 | 3.815 | +2.02% [−6.95, +11.84] |
| Con-Leche VmHWM (GiB) | 3.623 | 3.808 | +5.18% [−2.75, +13.75] |
| Arena Euler VmHWM (GiB) | 3.705 | 3.905 | +5.28% [−4.99, +16.67] |

The selected image averaged 7.36 [7.32, 7.40] busy logical CPUs over the direct Arena runs. Dividing the measured CPU service by eight gives **135.28 [135.05, 135.51] seconds** at ideal balance with unchanged service demand. Even recovering every idle interval at that cost per CPU would leave substantial work to remove to reach a minute.
