# Does the quick test steer us toward a faster proof check?

A change cut [Reachability time](evidence/timeline-reflect-local.csv) by 52.85% [52.19%, 53.50%]. On [all 278 exports](evidence/timeline-reflect-arena.csv) the change was −0.46% [−3.35%, +2.51%]. Both results use four direct pairs and 95% Student intervals on paired log ratios. The quick test found real work to remove. We still need a way to decide which of several edits deserves the next 2½-minute run.

## Divide the search

Use the two loops in [DuoDiscover, §2 and appendix A.1](https://arxiv.org/pdf/2610.17184). The [performance guide](PERFORMANCE.md) describes how to test the proposed cause. Here is how to share the machine while doing it.

1. **Set one objective.** Maximize the reciprocal of elapsed time from starting all fresh checks to the last verified report. Reject wrong results, skipped inputs or precomputed proof work. Keep the same corpus, worker policy, CPU set, memory budget, allocator and build recipe. Verify the actual inputs. Use counters, memory observations and traced runs separately from ordinary timings.
2. **Start independently.** Give workers the same clean snapshot, [Proofiler recordings](README.md#proof-timelines) and correctness contract. Each chooses the code it can change, a rival explanation, an observation that would distinguish them and a cheap executable test. Ask how much wall time the work could affect. Eliminating a serial fraction *w* caps speedup at 1/(1−*w*) with the rest fixed. In parallel work, check what else could finish last. A percentage of L3 misses cannot directly supply *w*.
3. **Run short experiments locally.** Each worker tries an edit, checks correctness, scores it against a nearby control, and keeps or reverts it in isolation. Keep losing measurements too. Return the source digest, patch, workload, test version, pass flag, scalar score (larger is better), cost, dispersion and proposed next test. Include the cost of all repetitions in one score. Record compilation, profiling, one-time setup and time in the queue separately.
4. **Share findings and control contention.** The coordinator stops duplicate searches, asks a different worker to challenge assumptions and assigns new work when a mechanism fails. Overlap analysis and editing with tests. Use one measurement slot per host. Let builds share capacity outside that slot. Reproduce the best candidate on the production build. Recheck a workload absent from its cheap test. Allocate expensive checks according to plausible impact, uncertainty and the cost of learning which explanation is right.
5. **Recheck the ranking after each full observation.** Use the tool below. Keep separate records for each target, version and measurement context. If the quick test fails, change it or use the full check directly. The ranking test can reject a misleading shortcut even when a particular edit deserves to stay.
6. **Combine selectively.** Give a worker confirmed changes to reconcile. Recheck the combination against each parent on the same workloads. Avoid double-counting work removed by both changes. Confirm the final choice in fresh, order-balanced pairs outside the tests used for selection. Publish ordinary timings with intervals, matched instructions, memory traffic, capacity and outcomes. Record a decline or timeout as such.

## Choose a second workload

Before trying an edit, ask which part of the full check the proposed shortcut exercises. Then look for a workload with a different mix. On a [recording with caller histories](README.md#which-path-called-the-evaluator), query the sampled location and every visible caller using [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/eb7c6d3b584bc7d21d4a40f00fca394cd3701c2f#choose-a-smaller-proof-for-a-quick-test).

```sh
python3 -B ../kefir-proofiler/proofiler.py coverage target/proof-before/timeline.html \
  small_application thunk_general unfold_value
```

Three workers chose overlapping regions of this evaluator independently. The [two Linux captures](evidence/discovery-coverage.csv) show how much double counting would cost. `any` counts a sample once. `overlap` counts it once if at least two queries match, even if a function recurs.

| Full Arena, user cycles per sample | Total samples | Any region | Overlap | Unfolding on Mathlib | Unfolding on Reachability |
| --- | ---: | ---: | ---: | ---: | ---: |
| 37,000,009 | 59,578 | 24,740 (41.5%) | 13,045 | 5,455 / 30,929 (17.6%) | 225 / 269 (83.6%) |
| 51,000,017 | 43,971 | 18,124 (41.2%) | 9,668 | 3,895 / 22,746 (17.1%) | 201 / 238 (84.5%) |

For example, use Reachability to stress repeated unfolding. Check the result independently on ordinary libraries such as Init or Std. Keep a rejected export that would catch a missed premise. Each row above is one recording on a different optimized image, with bounded call histories and hardware throttling. Use the counts to choose experiments. They give neither a confidence interval nor the exclusive time an edit could remove.

Both recordings also show the largest shortage of runnable work in the opening seconds with CSLib and Mathlib busiest. The intervals account for 37.96 and 40.34 CPU-seconds of shortfall. Across each entire run, worker synchronization overlapped only 1.10 and 0.81 CPU-milliseconds of shortfall. For a new queue design, first show how it could relieve [that early shortage](PERFORMANCE-TIMELINE.md#find-the-gap-before-choosing-a-queue) or remove CPU work.

## Check a ranking

From the repository root, replay the existing verified CSV receipts.

```sh
cd scripts/bench
python3 -B fidelity.py --case reachability evidence/timeline-reflect-arena.csv evidence/timeline-reflect-local.csv
python3 -B fidelity.py --case std --metric user_instructions evidence/timeline-tip-arena.csv evidence/timeline-tip-local.csv
python3 -B fidelity.py --case std evidence/nogc-arena.csv evidence/nogc-local.csv
```

| Earlier experiment | Images with both measurements | Full time / quick test cost | Required separation | Resolved pairs |
| --- | ---: | ---: | ---: | ---: |
| Reachability, direct time | 2 | 23.93× | 5.26% | 0 |
| [Sequence cache](evidence/timeline-tip-arena.csv), [Std instructions](evidence/timeline-tip-local.csv) | 2 | 5.62× | 4.14% | 0 |
| [Reclamation](evidence/nogc-arena.csv), [Std direct time](evidence/nogc-local.csv) | 4 | 5.63× | 1.47% | 0 |

All three rankings remain **untested**. These cost ratios describe the observed checks only. In the cache experiment the local arm D became B on the full suite. Match the exact executable SHA-256 for retrospective comparisons. Use only paired files from the same verified study. The CSV reader checks counts and identities but cannot independently verify the proof reports. It scores a local image by inverse median time or retired instructions and charges all four local measurements to the score.

### Use a new test

```sh
python3 -B fidelity.py full.json proxy.json
```

Create two JSON objects. Additional proxy files may follow. Keep the input to each version immutable apart from appending new observations.

| File | Fields |
| --- | --- |
| Both | `context` identifies one machine, workload, independent build recipe, worker policy and objective. |
| Full | `runs` is a list with one record per independent direct run. Include `state`, unique `run_id`, `seconds` and Boolean `correct`. |
| Proxy | Set `target` and versioned `yardstick`. In `scores` include one predeclared aggregate per state with `state`, `score`, `seconds` and Boolean `correct`. |

Use a lowercase SHA-256 of the canonical source snapshot for `state`. Preserve paths as well as bytes. Record the executable digest alongside it. Rebuilding unchanged code, renaming a patch or having another worker test it cannot create another state. Group repeats of the same state and pool only measurements of the same objective. A bug in the test requires a new version and fresh scores. Preserve the failed attempt. Keep interrupted infrastructure runs separate from checker failures.

### When to stop using a quick test

Freeze each score before seeing the first full result for its source. Append full observations in the order they finish. In a BA block, B arrives first. Sorting file names can change the decision. Replay after each new observation, passing all the applicable tests together.

```sh
python3 -B fidelity.py --history evidence/discovery-full.json evidence/discovery-proxy.json
```

Read `action` first. With `untested`, keep exploring and seek distinct edits whose full results the machine can separate. With `validated`, use the ranking to choose which edit to check next. On `stop`, retire that version. The first trigger stays in `stop` even if later observations of the same sources make `latest` look favorable. Switch tests or measure directly. Always inspect `latest.missed_failures` for incorrect answers.

The command assumes the recorded order and the advance commitment of scores. Do not use a test designed after seeing the results to reconstruct decisions. In the [first trial](evidence/discovery-arena.csv) we can reconstruct all eight decisions. The required separation went from 4.47% at observation three to 6.23% at four, then fell to 2.16% at eight. None of those observations resolved a pair.

### Read the result

- The full score is inverse median seconds per state. Within each matched state, center the natural logs of direct times. Pool squared residuals with one degree of freedom spent on each state mean. Use the [one-sided 95% upper bound on standard deviation](https://www.itl.nist.gov/div898/handbook/prc/section2/prc231.htm) from the lower 5% chi-square quantile. This assumes independent, approximately normal log errors with common variance. Check for drift, order effects and a changing noise floor.
- Without a repeated state the result stays `untested`. Otherwise keep pairs whose absolute full-score difference exceeds the greater of 1% and twice that noise bound, times the pair mean. A proxy tie casts no vote. Kendall’s restricted τ is (agreements − reversals) / votes. The cost ratio is the median across states of full median seconds divided by the cost of one local score.
- Keep the full-score mask fixed. Permute proxy scores across states and recompute τ. Report both one-sided tails, excluding permutations with no votes. Through eight states use every ordering. Above eight use 9,999 seeded draws plus the observation, following the [randomized permutation test convention](https://docs.scipy.org/doc/scipy/reference/generated/scipy.stats.permutation_test.html).
- A significant inversion (`reverse`, negative tail ≤ 0.05) calls for a different kind of test immediately. Otherwise require six distinct states participating in votes. Below τ = 0.5 the test is `invalid`. At or above 0.5 it is `validated` only when the positive tail is ≤ 0.05. In all other cases it remains `untested`.
- Kefir adds a correctness check. A proxy pass followed by a wrong full answer makes the test `unsafe`, even if a retry succeeds. Quarantine that source and add the missing counterexample before further use.

These thresholds guide exploration. Repeated looks, reusing measurements across decisions and selecting which states to confirm all affect inference. Report an independent paired estimate for the selected edit. Never substitute the ranking statistic for a speedup or count individual exports, sampling points or processor events as independent full runs.

## Trial on the Intel checker

Three workers started independently at [e140637](https://github.com/SaveTheRbtz/kefir/tree/e140637966e51ede51ec9822cbbc7345a6244b21). Each chose a target from the [full scheduler traces](PERFORMANCE-TIMELINE.md) and wrote its own evaluator. They shared the machine through an exclusive measurement lock and exchanged failure cases. A second review looked for missed fallible reads, physical stack growth and compiler changes that might undo an apparent saving. All intervals below are two-sided 95% Student intervals on paired log ratios. They describe repetition noise within a comparison. Selecting winners creates further uncertainty.

[Local observations](evidence/discovery-screens.csv) include the losing edits. Compare arms within target, screen, task and block. Each isolated memo observation identifies the table source by SHA-256. Fresh checks identify executable images. The three native O2 builds used different compilation settings, so compare each worker only to its own control. No library-derived data goes into the deployed checker.

### Memo table

Would checking the stored hash before the full key avoid expensive comparisons? A small Rust harness ran 3,211,776 probes with nested publication, growth and checked results. The extra guard (`prefilter`) cut the dense test by **5.45% [2.00%, 8.77%]** over six pairs. Yet on four fresh pairs without counters, grind-ring-5 changed by +1.27% [−2.82%, +5.53%] and Init Prelude by +4.43% [−2.31%, +11.63%].

The first trace reader assumed one continuously growing graph. Real checking restored earlier graphs. Restart at an observed empty table and resume a suspended stream only when its occupancy identifies a unique candidate. Verify all hits, misses and returned values in replay. This covered 1,056,521 events on grind and 128,675 on Prelude. Matching occupancy alone cannot prove graph identity. Time the actual checks separately.

Combining the guard with an eight-slot occupancy mask during migration (`prefilter_block8`) reduced grind replay time by 9.96% [6.97%, 12.85%] in four pairs. Two fresh counter pairs on grind gave +3.30% [−35.55%, +65.59%] elapsed and −0.25% [−0.36%, −0.14%] instructions. The isolated table result is too weak a guide to the finish. Keep the simpler existing probe. See the [earlier study of compiler load order](PERFORMANCE-MEMO.md).

### Argument inference

Score the sum of CPU seconds for a 25,147,064-byte Mathlib prefix ending on a complete theorem, grind-ring-5 and loop-unfolded-once. Also check eight semantic controls, including incorrect dependent domains and bodies. Keep Init separate.

- B cached 32 successful domain checks. CE combined the C change with substitution of a bound codomain. Both changed charged work. Neither established a CPU saving.
- C passed an already loaded immutable argument row to checked inference. Two pairs gave −5.00% [−7.58%, −2.35%] CPU. **Six new pairs gave −0.22% [−4.93%, +4.72%]** while the instruction change stayed at −0.672% [−0.674%, −0.670%]. This was a reason to question the initial timing and the duplicated control flow.
- F shared the check frame. G reused the row inside the frame and decoded only binders with dedicated checking rules. H also outlined the binder path. G gave −0.85% [−1.72%, +0.04%] CPU on four pairs. On Init, H changed elapsed time by −7.67% [−25.11%, +13.83%] when both H runs were adjacent. Putting H at the ends of the next two pairs gave −0.62% [−30.00%, +41.09%].

Leave these alternatives separate. In particular, a new check must prove that skipping a fallible decode on a warm hit cannot change a rejection. All 354 differential cases matched on F, G and H, but the estimates do not justify combining their changes with another winner.

### Reduction and comparison

The first hypothesis was that reduction often reaches a pair whose equality has already been established. After core reduction changed the operands, only 62 of 1,423,215 total checks on Init and 310 of 2,528,969 on Std had such a hit. **Both original IDs survived unchanged** in 1,365,425 and 2,457,713 calls respectively. These are diagnostic counts, with all checks in the denominator. They suggest trying to avoid the second dispatch on unchanged inputs.

Score the inverse geometric mean of retired instructions on Init and Std, requiring exact work and capacity. `heads` reused one constant view. `repeat` passed already forced operands into core reduction and avoided repeating an inconclusive quick check on an unchanged pair, preserving the string observations. `dispatch-both` combined them and folded suspension handling into application dispatch. Ten additional controls matched for each. A separate magma-list-pair-n21 pair saved 1.25% instructions, with only one pair and no interval.

The coordinator rebuilt the combined edit and control independently with the production recipe. The Rust source differed from the worker’s copy by one formatting wrap. The following [two pairs per input](evidence/discovery-probe.csv) use the actual production images. Keep these scores separate from the exploratory builds.

| Local measurement | Init | Std |
| --- | ---: | ---: |
| Retired instructions | −1.007% [−1.022%, −0.992%] | −0.919% [−0.940%, −0.898%] |
| CPU time with counters | −1.39% [−7.13%, +4.70%] | −0.90% [−1.51%, −0.28%] |
| L2 fills | +2.41% [−5.29%, +10.73%] | +1.79% [−2.43%, +6.20%] |

This was the first candidate sent to full validation. The counter signal repeated on two inputs and the checker did the same charged work. The sign of the L2 estimate gave a concrete alternative explanation for what could happen when the working set grew.

### Check the end-to-end result

Compare control A with the combined reduction edit B on the Intel i5-10210U, with eight available logical CPUs and no pinning. Each image used its own synthetic training run, native O3, fat LTO, one codegen unit, `short-graph-hash`, `large-graph-cache` and mimalloc. Neither image includes training instrumentation. Use four fresh direct pairs in BA, AB, AB, BA order. Keep the two PMU pairs AB, BA separate. In each of the [12 full runs](evidence/discovery-arena.csv), all 162 accepts and 116 rejects matched. Every export had the same work charge and managed peak in both arms.

| Full Arena | A | B | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 144.30 | 144.01 | −0.20% [−1.57%, +1.20%] |
| CPU (s) | 1074.90 | 1074.54 | −0.03% [−0.42%, +0.36%] |
| User instructions (billions) | 1640.549 | 1626.144 | −0.8780% [−0.8796%, −0.8765%] |
| L2 fills (billions) | 60.09 | 61.68 | +2.65% [−2.18%, +7.72%] |
| Retired loads missing L3 (millions) | 3352.09 | 3462.22 | +3.28% [−10.89%, +19.70%] |
| IMC reads (GiB) | 1428.5 | 1655.8 | +15.75% [−21.21%, +70.03%] |
| IMC writes (GiB) | 434.6 | 496.2 | +14.03% [−21.84%, +66.38%] |
| Peak RSS (GiB) | 10.034 | 10.196 | +1.61% [−2.26%, +5.63%] |
| Median RSS (GiB) | 7.015 | 7.114 | +1.41% [−2.37%, +5.34%] |

RSS is the sum across live checker processes sampled every 100 ms. Each row reports the mean of the corresponding run summaries. IMC traffic includes other work on the machine. The [host observations](evidence/discovery-host.csv) use [CPU ticks](https://www.kernel.org/doc/html/latest/filesystems/proc.html) and [CPU pressure](https://docs.kernel.org/accounting/psi.html) sampled every two seconds. Only samples inside the estimated run boundaries are included. Pressure measures time during which at least one runnable task was stalled, including checker work. It does not isolate other programs. No elapsed times were adjusted and no slow observations were dropped.

Use the [three-export traces](evidence/discovery-traces.csv) to test the accounting. In the CPU-clock recordings, scheduled CPU time divided by eight went from 7.376 to 8.066 seconds. Gaps shrank by 0.416 seconds of wall time, yet the candidate finished 0.274 seconds later. In the cycle recordings the finish moved 0.230 seconds earlier. Both recording types reported throttling. These are single traces of Std, Init and Reachability, examples of how gaps can shrink while service cost rises. The full direct pairs determine the decision.

Recompute the ranking from the measured [full](evidence/discovery-full.json) and [local](evidence/discovery-proxy.json) observations.

```sh
python3 -B scripts/bench/fidelity.py scripts/bench/evidence/discovery-full.json scripts/bench/evidence/discovery-proxy.json
```

Each state key hashes the sorted JSON map of paths to file digests for the Rust sources, Cargo files, build script and toolchain file. The score is 10¹² divided by the geometric mean of instructions across the four Init and Std checks per image. Its measured cost includes those executions. Compilation, synthetic training and the separate fixture suite are excluded. We recomputed the ranking after each direct report. One full run took 6.92 times as long as measuring the quick score. The final noise bound required a separation of 2.16%. The two states contributed zero resolved pairs. We still cannot tell whether the quick test ranks full timings correctly.

**Keep the current checker.** The instruction saving persisted, but neither total service nor elapsed time had a clear improvement. Memory traffic is too noisy to identify the cause. At the control’s service cost and perfect occupancy, eight logical CPUs would still need 134.36 seconds [134.14, 134.58]. Seek an operation shared by multiple proof paths that can eliminate substantial work before spending another full comparison on dispatch.
