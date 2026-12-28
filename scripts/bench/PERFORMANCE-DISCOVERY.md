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

## Could the change reach a minute?

**Test both how much work remains and when it can begin.** On the [Intel control](evidence/discovery-round2-arena.csv) four fresh direct checks averaged 145.11 ± 2.35 s and 1,077.34 ± 3.63 CPU-s (95% Student intervals). Eight fully occupied logical CPUs allow 480 CPU-s. Even then, a proposal needs to save over 597 CPU-s at the mean. At the same utilization the allowance falls to about 445 CPU-s.

Run the [Proofiler budget command](https://github.com/SaveTheRbtz/kefir-proofiler/tree/7f372df#could-faster-workers-meet-a-deadline) on each complete timeline. Start without a phase selection to model every worker dispatch. Then narrow the experiment.

```sh
python3 -B ../kefir-proofiler/proofiler.py budget target/proof-before/timeline.html \
  --target 60 --factor 4 --phases Evaluate Compare Reduce Infer Kernel
```

Here is the [sensitivity to a fourfold speedup](evidence/worker-budget.csv) on the two recordings above. Each cell gives seconds for the earlier and later capture. The three columns describe overlapping constraints. The first two keep work outside the selected worker phases fixed. The last starts every export at time zero, keeps each team's relative delay to first dispatch and scales eligible work on each worker individually.

| Worker work made 4× faster | Full occupancy | Same unused CPU time | Longest lane including launch |
| --- | ---: | ---: | ---: |
| Evaluation | 100.1 / 101.3 | 108.3 / 113.0 | 83.7 / 85.4 |
| Also comparison and reduction | 85.8 / 86.6 | 93.9 / 98.3 | 76.0 / 78.1 |
| Also inference | 63.0 / 63.8 | 71.2 / 75.5 | 64.7 / 66.5 |
| Also the remaining Kernel phase | 50.2 / 51.2 | 58.3 / 62.9 | 57.6 / 59.3 |
| All worker work | 43.5 / 44.2 | 51.7 / 55.9 | 53.3 / 55.1 |

Mathlib's team started after 36.14 and 37.85 s. With launch unchanged, perfect distribution across CPUs still requires a 2.78× and 3.02× speedup of **all** its worker work. Even eliminating evaluation, comparison and reduction everywhere on the worker threads leaves 69.0 and 69.5 s at full occupancy. Prioritize a path that also changes inference and how the graph is built, then remeasure the launch delay and remaining gaps.

These are scenarios. Only the last row uses dispatch durations alone. Other rows estimate each worker's eligible share from its exclusive sampled phase. Samples can miss inlined operations and both captures reported throttling. Keep overhead, lost sharing and memory pressure in the next experiment. The CSV retains the largest modeled time and highest required factor for each constraint. `both` marks a row selected by both criteria. `factor` selects on modeled time at 4× and `goal` on factor required for 60 s.

## Would matching a faster checker get us there?

**Both CPU demand and time to first proof matter.** On this Intel host Kefir needs to remove about 60% of CPU service at its current occupancy. A second checker already retires 43% fewer user instructions and would still miss the deadline by nearly half a minute even if all eight logical CPUs were busy. Use it to find mechanisms worth testing. Never use its answers, caches or training data in a Kefir run.

[Full runs](evidence/architecture-scale.csv) use independent processes for the same 278 inputs, two foreground file jobs, six background jobs and automatic proof teams. Means ± 95% Student intervals come from six direct runs of Kefir `63502e2` and four of [nano-lean `cd5f470`](https://github.com/sdiehl/nano-lean/tree/cd5f470d6be6cd921842e9d119eaa60cf89604ae). Each checker has two additional counter runs. RSS sums live checker processes about every 100 ms. Short peaks can escape sampling.

| Whole suite | Kefir | nano-lean |
| --- | ---: | ---: |
| Wall (s) | 150.80 ± 3.90 | 97.03 ± 3.72 |
| CPU (s) | 1,083.09 ± 4.23 | 710.22 ± 6.86 |
| CPU divided by eight (s) | 135.39 ± 0.53 | 88.78 ± 0.86 |
| User instructions (billions) | 1,640.54 ± 0.02 | 930.83 ± 0.69 |
| L2 fills (billions) | 60.92 ± 1.58 | 33.12 ± 2.62 |
| Peak RSS (GiB) | 10.12 ± 0.28 | 18.32 ± 1.31 |
| Median RSS (GiB) | 6.94 ± 0.08 | 11.88 ± 3.71 |

The [reference executable](https://github.com/sdiehl/nano-lean/blob/cd5f470d6be6cd921842e9d119eaa60cf89604ae/src/bin/nl-fast.rs) used Rust 1.100.1, native release, fat LTO, the project's mimalloc and `-C llvm-args=-align-all-functions=6`. Run `nl-fast --check-imports --no-cache -q -j 8 FILE` on this host with no local configuration. Kefir used its native synthetic PGO recipe and the [same controls as the row study](#when-should-the-search-change-scale). These are unpaired observations of different implementations and policies. All 248 prescribed results agree. Of the 30 where either result is allowed, nano-lean accepted ten more. Those ten account for less than 0.025 billion user instructions on each engine.

**Does order explain the difference?** [Run the same reference binary with and without dependency ordering](evidence/architecture-order.csv). In two reversed pairs, B adds `--no-reorder` to A. Retired instructions rose 5.50% [5.49%, 5.52%] on Std and 10.33% [9.76%, 10.89%] on CSLib. On CSLib this moves the mean from 136.78 to 150.91 billion against Kefir's 273.52 billion. Elapsed time changed +11.13% [−9.96%, +37.15%] on that file. These paired 95% log intervals isolate the flag on this engine. Transferring [its ordering algorithm](https://github.com/sdiehl/nano-lean/blob/cd5f470d6be6cd921842e9d119eaa60cf89604ae/src/reorder.rs) to Kefir would also have to preserve each declaration's legal environment and earliest failure.

**Check the denominator.** In separate diagnostic images count arguments presented to checked application inference and calls reaching conversion with differing identities. Use the same originals and reverse the engine order for the second observation. Verify all input hashes, verdicts, Kefir reports including charges, and reference declaration totals with zero cache hits. Use native O2 for the Kefir counters and the same release recipe as above for the reference. The [operation counts](evidence/architecture-operations.csv) use thread-local sums. The two checks below account for roughly two thirds of Kefir's user instructions.

| Millions of requests | Kefir | nano-lean |
| --- | ---: | ---: |
| CSLib checked argument positions | 65.18 | 64.35 ± 0.09 |
| CSLib nonidentical operands at conversion entry | 37.77 | 17.67 ± 0.05 |
| Mathlib checked argument positions | 180.37 | 178.20 ± 0.14 |
| Mathlib nonidentical operands at conversion entry | 126.38 | 54.54 ± 0.04 |

The Kefir counts agreed exactly in both runs. Intervals describe repeated counts on the same engine. These [entry points](../../src/check/environment/kernel/infer.rs) can require different amounts of CPU work. Some identical arguments bypass [comparison](../../src/check/environment/kernel/defeq.rs) in Kefir. The [other evaluator](https://github.com/sdiehl/nano-lean/blob/cd5f470d6be6cd921842e9d119eaa60cf89604ae/src/value_checker/eval.rs) can intern a neutral application without calling `apply`, and can bind several beta arguments without a `push` per argument. The comparison column counts `eq_calls − eq_same` before consulting prior results. A smaller count at any of these boundaries can mean a different route through the code.

**Change one thing in Kefir.** Does constructing fewer values and meeting fewer unequal IDs actually close the gap? On Std, the [strict strategy](#what-must-the-evaluator-leave-alone) reduced new value rows by 14.13% and differing-ID comparisons by 19.12% in both observations. It also increased application evaluations by 4.50%. The net instruction saving was only 2.93% [2.92%, 2.94%]. Count the work that moved and the cost of verifying every premise before extrapolating from an identity shortcut.

**What would have to change together?** Even the reference uses 230 more CPU-seconds than the entire one-minute allowance. Its Mathlib process took 88.27 ± 4.26 s, including 62.62 ± 1.01 s in its own timed check. The 25.65 ± 3.86 s difference includes import, startup, contention and cleanup. At the mean and with that difference fixed, the check has under 34.35 s. Test for reductions in end-to-end costs of constructing and comparing values, including misses and forced work, alongside an earlier first dispatch. Check [both bounds](#could-the-change-reach-a-minute) again before committing to a replacement.

## Which parts need to get faster together?

**Target the work shared by inference, checking and conversion.** Changing only how a comparison runs leaves too much else on the CPU. For each [full recording](#could-the-change-reach-a-minute), ask [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/71686c6c66e4bed7e68992422c6cd1f5ad85e1b7) to count the union of the sampled call paths on each worker. Include all visible callees. A recursive call still counts once. For example, run the following command and then repeat without `infer_inner`.

```sh
python3 proofiler.py budget timeline.html --target 60 --factor 4 --under infer_inner check_expr defeq_with
```

| Work given a fourfold speedup | Full occupancy (s) | Same idle time (s) | Last assigned worker (s) |
| --- | ---: | ---: | ---: |
| Conversion (`defeq_with`) | 93.0 / 94.2 | 101.1 / 105.9 | 80.1 / 81.7 |
| Checking (`check_expr`) | 63.5 / 65.3 | 71.7 / 77.0 | 64.4 / 66.8 |
| Checking and conversion | 53.0 / 54.5 | 61.2 / 66.2 | 58.4 / 60.5 |
| Both plus inference (`infer_inner`) | 49.6 / 51.0 | 57.8 / 62.7 | 56.7 / 58.6 |

The [two estimates in each cell](evidence/architecture-under.csv) are separate sensitivity tests. They use the earlier and later recordings in that order. Even making all visible conversion work free leaves 78.6 and 79.7 seconds at full occupancy. In the last row, closing about three seconds of idle time in the second recording would change the decision. The [early publication experiment](PERFORMANCE-SHARING.md#can-readers-start-before-the-stream-ends) also increased CPU costs. Recheck both constraints after changing the schedule. Missing frames can hide work, and callers may still need their callees. No measured speedup follows from this model.

### Does a large instruction footprint explain the gap?

On CSLib, Kefir retired 273.52 billion user instructions at 0.707 ± 0.006 instructions per cycle. The [reference above](#would-matching-a-faster-checker-get-us-there) retired 136.81 billion at 0.612 ± 0.010. Kefir saw 10.87 ± 0.22 billion instruction-cache tag misses against 1.71 ± 0.55 billion. Estimated frontend-bound shares were 34.7 ± 2.1% and 26.8 ± 4.4%. The gap in instructions persists even with better overall throughput per cycle.

Use [two reversed blocks](evidence/architecture-pipeline.csv) on each export with K for Kefir and N for the reference. Run four groups separately, in reverse order in block two. All counters had 100% coverage. Following this Intel host's `perf list --details tma_frontend_bound`, divide undelivered micro-ops per cycle in group 1 by `2 × (1 + one_thread_active / ref_xclk)` from group 0. The SMT overlap can vary between groups. Intervals are 95% Student intervals across the two estimates.

**Intervene on code size.** Build two Kefir images with one synthetic profile (SHA-256 `468abe8b20958ee949553c9e929799dc0b1fc2aee97e2ec18c8a156fc24571e7`). B alone passes `-Cllvm-args=--hot-callsite-threshold=525` while using the profile. This sets [LLVM's hot threshold](https://github.com/llvm/llvm-project/blob/llvmorg-22.1.2/llvm/lib/Analysis/InlineCost.cpp#L109-L114) to the locally hot value. The linked body of `infer_arguments` went from 130,564 to 66,358 bytes. Total text shrank just 2.4%.

In [two reversed pairs](evidence/architecture-inlining.csv), instruction-cache tag misses changed +0.28% [−8.83%, +10.30%] on Std and +0.04% [−4.62%, +4.93%] on CSLib. Retired instructions rose 0.66% [0.64%, 0.69%] and 0.59% [0.57%, 0.62%]. These are paired 95% log intervals. All reports preserved charges and verdicts. The intervention failed to remove the predicted misses. It leaves open the effect of changing the instruction stream throughout the evaluator.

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

## Does the new algorithm preserve sharing?

Vary the cost of a computation and the number of times it is needed **independently**. A quick test with only one use can reward an evaluator for deleting the very lookup that keeps later uses cheap.

The [beta control](beta_controls.py) builds a chain of identity functions. Each call has a distinct source ID and uses the same function. Its result appears in a dependent type, so the checker must justify the application. The invalid version changes one argument to `b` while supplying evidence for `a`. An optimization that reuses a result on the function alone risks accepting this proof.

```sh
python3 -B scripts/bench/beta_controls.py 512 512 target/beta-valid.ndjson
python3 -B scripts/bench/beta_controls.py 512 512 target/beta-invalid.ndjson --reject
IN=target/beta-valid.ndjson target/release/kefir --axiom-policy=allow-all-declared-axioms
IN=target/beta-invalid.ndjson target/release/kefir --axiom-policy=allow-all-declared-axioms
```

Expect accept and reject respectively. Repeat with 128 and 512 for both dimensions. Record `accounting.work_charged` as well as the verdict.

On `63502e2`, a trial evaluator applied short lambda bodies directly, bypassing their evaluation cache. In [two native O2 probe pairs](evidence/beta-probe.csv) it retired 2.90% fewer user instructions [2.84%, 2.96%] across grind-ring-5, loop-unfolded-once-bad and init-prelude. The paired elapsed change was −4.58% [−53.98%, +97.83%]. Both are 95% Student intervals on log ratios.

All [24 generated inputs](evidence/beta-sharing.csv) gave the right verdict on all three builds. At depth 512 with 512 calls, the invalid input cost 1,976,418 units on the control and 4,066,398 with direct application. Restricting the shortcut to constant or local heads left the nested function on the cached path and cost 1,979,486 units.

To isolate repeated work, subtract the control charge in each cell. Increasing calls from 128 to 512 added 1,179,648 more excess units at depth 512 than at depth 128. That is exactly **eight units per extra depth and use** over this rectangle. The guarded version's difference was zero. These are deterministic charges, with no timing inference. Stop the unguarded trial here. Require a replacement evaluator to preserve sharing across distinct call sites and distinguish different substitutions.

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

## Second search on the Intel host

**Compare the two edits directly when quick tests disagree.** A fixed reference executable scored differently across blocks. That difference was large enough to change which edit we would try next. We used a fresh head-to-head comparison to challenge both predictions and kept the original choice for full Arena.

Six workers started from the same [source](https://github.com/SaveTheRbtz/kefir/commit/6d19e010a13aed47ae6dfdcb2deda22c601f7653) in two waves of three. Each picked a target, estimated its scope from Proofiler, proposed a competing explanation and wrote a cheap scoring program. The first three chose related callers. Measuring their [overlap](#choose-a-second-workload) let us divide the experiments by the operations they might remove. After those attempts, new workers explored comparison, return conventions and interning. All used the same native O2 control with LTO off. The measurement lock covered one test block at a time.

**Check which binary actually ran.** In one debug test pass, Cargo reused the preceding worker’s test executable in a shared target directory. We discarded that pass. Fresh target directories with native code generation ran 72 tests for the evaluator and 76 for the index. Both passed. The timed production builds had separate fresh directories from the start. For [all 40 images](evidence/discovery-round2-identities.csv), including diagnostics, we recomputed the expected build identity from the source file digests, release inventory, specification and the control’s build settings and compared it with the checker report. All matched. Preserve the executable digest separately. The build identity alone cannot tell two optimization levels apart.

Read the [short trials](evidence/discovery-round2-screens.csv) within a worker, trial and block. The six searches covered 26 distinct edits to the control in 43 comparisons (170 timed arms). The reduction and equality workers combined multiple checks per arm, leaving their run IDs empty. Each arm's score and cost repeat across its rows. Count each score’s cost once. Comparison and return trials include the extra correctness controls in that cost. For the others, count the listed test workloads. Waiting for the machine, compiling and checking file digests are separate. Some rows cover a whole export and others a prefix ending at a complete declaration. The two prefixes span 67,107,782 bytes for reduction and 25,147,064 bytes for comparison. The intervals below are 95% Student intervals on paired log ratios. With two pairs the interval has just one degree of freedom. The `oldret` retention control ran a single pair. These are exploratory results after selection.

| Operation and quick score | Observation | Change in instructions, two pairs |
| --- | --- | ---: |
| Reduction rules, inverse CPU time | Carrying demand counts across declarations bought 42,466 extra hits on a Mathlib prefix. 32,113 were already cheap projections. Counting by level instance (`exact32`) raised managed peak 1.47%. | −0.166% [−0.177%, −0.154%] for `exact32` |
| Binding walks, inverse CPU time | A link to the fourth ancestor could skip 79,038,711 of 153,211,418 edges on Init. The larger rows cost 40 MiB at peak. | −0.392% [−0.407%, −0.376%] |
| Application plans, inverse CPU time | 1,932,420 hits in 7,897,973 attempts on Init. The hit still had to prepare the arguments. | +0.253% [+0.235%, +0.270%] |
| Equality of reduced pairs, inverse instructions | The best of four attempts retired more instructions on both the short test and a separate grind case. | +0.021% [+0.019%, +0.024%] and +0.528% [+0.449%, +0.607%] |

A second application change illustrates the value of a different input. Reusing closure values identified by three or four untyped bindings saved 0.329% [0.303%, 0.356%] of Init instructions. On Std the saving shrank to 0.079% [0.071%, 0.086%]. We sent two independent candidates to production builds, one for instruction count and one for memory.

### Does a quick test choose the right variant?

The evaluator worker tried five changes. The leading score on Init was `splitword`, which handled bound variables directly, moved the nonleaf and leaf miss paths out of line and set a 32-bit representation on the private resource error. A second variant, `decision`, also changed how comparison returns a Boolean. We measured user cycles with hardware counters in AB and BA order. The score was 10¹² divided by median cycles, with a correctness gate.

| Init trial | Control score | Candidate score | Candidate cycles vs adjacent control |
| --- | ---: | ---: | ---: |
| `splitword` | 19.442 | 19.726 | −1.44% [−2.87%, +0.01%] |
| `decision` | 19.025 | 19.394 | −1.90% [−2.04%, −1.77%] |

Absolute scores predict that `decision` costs 1.71% more cycles. Relative to the neighboring control in each block, the prediction is 0.47% fewer cycles. The extra references cost 17.09 seconds on top of 16.34 seconds to score the two candidates. Neither prediction came from running the two variants together.

Freeze both predictions. Run the candidates [head-to-head](evidence/discovery-round2-heads.csv) on three unseen exports, `perf/magma-string-pair-n9`, `perf/grind-ring-5` and `perf/short-circuit-and-bad`. Alternate counter and ordinary runs with four balanced pairs of each kind. All 48 reports matched with identical charges, including 16 rejections. Cycles changed by −0.62% [−2.83%, +1.65%] and ordinary wall time by −1.95% [−6.41%, +2.73%]. Instructions fell 0.191% [0.182%, 0.201%]. **Neither ranking was confirmed.** The comparison took 13.87 seconds after a 449-second queue. Both candidates were already built. Putting them in the same block cost less than measuring the adjacent references here.

Use that observation when several workers test related changes. If their top two edits switch places when divided by the same reference measured at different times, run both edits together in reversed orders on a reserved input. Set the comparison and its stopping rule before seeing the outcome. Record the scores that triggered it. Keep them frozen even when the new test points elsewhere. If either the mechanism or the input mix has changed, version the next test separately.

### Follow the chosen edit to production

The original `splitword` choice stayed fixed. Its O2 instruction saving on Init was 1.524% [1.521%, 1.526%] and on Std was 1.382% [1.380%, 1.384%]. Retired stores rose on both. The initial explanation, that a smaller stack frame would cut stores, failed on these builds. An isolated compiler probe instead showed a change in how Rust returned a value ID or error. The same eight bytes passed as a pair of 32-bit values. The control passed one 64-bit value. The analogous Boolean result grew from two to eight bytes. The linked production code also changed which functions were inlined. A smaller individual symbol cannot establish a smaller call stack.

Both native O3 images used fat LTO, independent synthetic PGO training, automatic workers, the same graph features and tuned mimalloc as the [first full check](#check-the-end-to-end-result). They matched 354 differential cases, 310 policy checks and six CLI controls per build. Generated chains at depths 8,192 and 32,768 agreed on both acceptance and rejection. Both declined at 65,540. These tests do not exercise every physical stack limit or compiler target.

[Two counter pairs per export](evidence/discovery-round2-probe.csv) show the instruction reduction survived optimization. Init saved 2.112% [2.084%, 2.140%] and Std saved 1.859% [1.846%, 1.872%]. On this build Std stores fell 0.507% [0.504%, 0.509%] while undelivered micro-ops rose 2.12% [1.19%, 3.07%]. The [full counter pairs](evidence/discovery-round2-transfer.csv) show savings across the five largest libraries, from 1.33% on `navier-stokes-euler` to 2.07% on Cedar. Branch misses on Arena rose 1.29% [0.98%, 1.61%]. These observations leave several possible causes of the elapsed result.

Use [12 fresh full runs](evidence/discovery-round2-arena.csv) in the same design as before. All 162 acceptances and 116 rejections, per-export work charges and managed peaks matched in every run. Counter coverage was 100%. [Host readings](evidence/discovery-round2-host.csv) and RSS samples are separate from charged capacity.

| Full Arena | Control | Evaluator edit | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 145.11 | 143.33 | −1.23% [−3.12%, +0.71%] |
| CPU (s) | 1077.34 | 1070.15 | −0.67% [−1.16%, −0.17%] |
| User instructions (billions) | 1640.542 | 1612.926 | −1.6833% [−1.6931%, −1.6735%] |
| L2 fills (billions) | 60.60 | 59.63 | −1.61% [−4.08%, +0.93%] |
| Retired loads missing L3 (millions) | 3330.33 | 3306.87 | −0.70% [−4.02%, +2.73%] |
| IMC reads (GiB) | 1358.8 | 1345.0 | −1.01% [−10.98%, +10.07%] |
| IMC writes (GiB) | 421.1 | 417.0 | −0.96% [−8.49%, +7.18%] |
| Peak RSS (GiB) | 10.041 | 10.071 | +0.34% [−7.39%, +8.70%] |
| Median RSS (GiB) | 7.050 | 7.095 | +0.64% [−1.74%, +3.07%] |

Replay each decision for the worker’s O2 cycles and the production build’s Init and Std instructions. The reference is direct full time. Keep both scores frozen.

```sh
cd scripts/bench/evidence
python3 -B ../fidelity.py --history discovery-round2-full.json \
  discovery-round2-worker.json discovery-round2-proxy.json
```

One full run cost 16.75 times as much as the worker score and 7.37 times as much as the production score. Both rankings remain **untested**. The required separation was 2.84%. Two states produced no resolved pair. A paired confidence interval answers a different question. CPU service fell, all four wall observations favored the candidate and the wall interval still includes zero.

**Repeat once on new builds.** Train both images again in reversed build order, checking the same Rust source identities. Run four direct pairs in AB, BA, BA, AB order. Repeat the hardware counters if the executable digests change. Keep these results separate and also report all eight pairs. Require both wall estimates to favor the edit and the pooled two-sided 97.5% interval to exclude zero. Splitting the 5% error allowance over two looks covers the decision to check again on this edit. It does not cover selecting the edit in the first place. Recheck correctness, memory and other supported targets before integration.

### Did the time saving repeat?

Both builds reproduced byte-for-byte after independent synthetic PGO training in fresh directories. Each passed the 670 differential, policy and CLI checks again. The executable hashes matched the first comparison so we retained its two counter pairs. We also ran `cargo check` for x86-64 Windows GNU locally and compared the WASI builds under Node. All seven WASI inputs agreed on the public report, including resource charges, after excluding build and specification identifiers. The inputs were the two recursor fixtures and the five depth tests above. The Windows check covered compilation only.

The [second set of four direct pairs](evidence/discovery-round2-repeat.csv) took 144.24 seconds for the control and 143.35 for the candidate. Wall time changed by −0.62% [−1.65%, +0.43%] and CPU time by −0.69% [−1.21%, −0.17%]. All outcomes, work charges and managed peaks matched. Keep the [host samples](evidence/discovery-round2-repeat-host.csv) with the run IDs. When joining the first set and this one, pair A and B within the same file and block. The numbering restarts in the second file.

| All eight direct pairs | Control | Evaluator edit | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 144.68 | 143.34 | −0.92% [−1.72%, −0.12%] |
| CPU (s) | 1077.55 | 1070.23 | −0.68% [−0.93%, −0.43%] |
| Peak RSS (GiB) | 10.032 | 10.117 | +0.87% [−2.13%, +3.98%] |
| Median RSS (GiB) | 7.033 | 7.074 | +0.57% [−0.58%, +1.73%] |

The edit finished first in seven pairs. The **97.5% wall interval was −1.877% to +0.041%**. Compute the mean and standard error of the eight log ratios of B to A. Use 2.841244 as the two-sided Student multiplier with seven degrees of freedom and transform both limits back to percentages. We set this stricter criterion after seeing the initial four pairs and [before the repeat](https://github.com/SaveTheRbtz/kefir/commit/5bb798763526102585d979d4dd14b038082532d8). The timing evidence narrowly missed it. Keep the change as a research lead. The production evaluator stays unchanged.

```sh
cd scripts/bench/evidence
python3 -B ../fidelity.py --history discovery-round2-extended.json \
  discovery-round2-worker.json discovery-round2-proxy.json
```

The [extended record](evidence/discovery-round2-extended.json) adds eight observations and zero new source states. Both rankings remain untested at 1.78% separation. More timing repeats on the same two variants cannot establish a six-state ranking.

For the next search, use the measured CPU service to set a minimum scale. Even spreading the candidate's work perfectly across eight logical CPUs would take 133.78 seconds [133.57, 133.98] at unchanged service cost. A minute allows only 480 CPU-seconds. Look for a way to remove entire families of repeated proof operations. Measure how often they recur under identical premises before implementing another cache.

### Can a smaller index pay for a second lookup?

The interning worker asked whether an already stored value can supply its own equality key. The control's value index holds a full key plus generation and value ID in 28 bytes. The candidate stores one 8-byte entry with a 24-bit fingerprint, an 8-bit nonzero generation and the full 32-bit value ID. The fingerprint covers every bit used in bucket growth. Treat a match as a hint. Retrieve the original value and compare all key fields, including both halves of a small natural. A mutable reduction cache never participates in equality. Clear the entire retained table before reusing generation one.

The [first prototype](evidence/discovery-round2-screens.csv) saved 0.544% [0.527%, 0.562%] of instructions on Init plus two smaller exports. After adding a dedicated stamp, collision accounting and tests, the saving shrank to 0.063% [0.049%, 0.076%]. The worker’s score was the inverse geometric mean of L2 fills. Fills changed by +0.10% [−2.38%, +2.64%] on the final O2 source. A [separate PGO check](evidence/discovery-index-probe.csv) found **more** instructions on both Init (+0.132% [0.102%, 0.161%]) and Std (+0.129% [0.104%, 0.154%]). Use the exact source sent to the full check when testing the ranking.

**Why test the index further?** Both optimized inputs saved 80 MiB of managed capacity. On Std, charged work fell by 18,937 units. In the O2 prototype, one matched control restored the old 28-byte cost only for deciding which graph data to retain. The baseline charge of 1,834,793,612 returned, and the 80 MiB saving persisted. That isolates retention as an explanation on Std. It does not establish the same cause on every input.

Four tests cover bucket identity, high-bit IDs and growth charges, generation rollover and equal fingerprints on unequal values. They passed at 16 GiB and in a separate Linux diagnostic build with a 96 GiB limit and a runtime check on level IDs. This was a local test of the data structure. GRH and the large Navier–Stokes proof were outside this Linux experiment.

**Account for queueing.** For this worker the final two counter pairs took 17.39 seconds and the two held-out Std pairs took 30.36 seconds. Waiting for the measurement lock took 763 and 1,071 seconds respectively. A quick score can be cheap in CPU time and slow to return. Keep wait time out of the score. Schedule short, complete comparisons together when long full runs could separate their arms. Do not sum waits across workers that can queue simultaneously.

Compare this edit separately against the original control. Both production binaries matched the same 670 differential, policy and CLI checks. Before ordinary timings, we asked for a smaller managed peak on large inputs, favorable instruction and RSS estimates and no slower wall estimate, with the upper end of the wall interval below +1%. One percent is also the smallest separation we would count in a ranking. It is a decision margin for this study.

The [12 full checks](evidence/discovery-index-arena.csv) matched every outcome. The [accounting changes](evidence/discovery-index-charges.csv) repeated exactly. Managed peak fell on 53 exports and stayed the same on the rest. Work rose on two and fell on four. The highest per-export charge for memory fell from 5,860,586,130 to 5,816,562,490 bytes on Mathlib, a 41.98 MiB saving. The sum of individual savings cannot predict peak memory across simultaneous processes.

| Full Arena | Control | Smaller index | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 143.74 | 143.99 | +0.18% [−0.49%, +0.85%] |
| CPU (s) | 1073.36 | 1073.57 | +0.02% [−0.72%, +0.77%] |
| User instructions (billions) | 1640.532 | 1642.397 | +0.1137% [+0.1052%, +0.1222%] |
| L2 fills (billions) | 60.49 | 59.28 | −2.00% [−5.72%, +1.86%] |
| Retired loads missing L3 (millions) | 3335.56 | 3307.87 | −0.83% [−2.98%, +1.37%] |
| IMC reads (GiB) | 1343.1 | 1330.1 | −0.98% [−10.01%, +8.97%] |
| IMC writes (GiB) | 417.8 | 409.8 | −1.91% [−8.46%, +5.10%] |
| Peak RSS (GiB) | 10.083 | 9.909 | −1.75% [−4.58%, +1.16%] |
| Median RSS (GiB) | 7.034 | 6.993 | −0.62% [−4.51%, +3.44%] |

[Per-workload counts](evidence/discovery-index-transfer.csv) show that `navier-stokes-euler` retired 0.191% fewer instructions [0.179%, 0.202%] while Mathlib retired 0.116% more [0.097%, 0.135%]. As in the other comparison, use two counter pairs at 100% coverage and four independent direct pairs. [Host observations](evidence/discovery-index-host.csv) include other processes. Neither full calculation adjusts for them.

Replay the two tests against the index experiment alone.

```sh
cd scripts/bench/evidence
python3 -B ../fidelity.py --history discovery-index-full.json \
  discovery-index-worker.json discovery-index-proxy.json
```

One full check took 16.52 times the cost of the O2 score and 7.05 times the cost of the production score. Both tests remain **untested** with two states and no resolved pair at 2.43% separation. **Keep the existing index.** The measured capacity reduction was real. The interval for aggregate peak RSS includes an increase, the elapsed estimate was slightly slower, and the counter pairs show an instruction increase. No combination with the evaluator qualified for testing.

## When should the search change scale?

**Stop optimizing the second lookup.** In [one final test of argument inference](evidence/discovery-borrow.csv), arm A used the sources of `63502e2`. Arm B passed a previously read immutable expression row to inference at the application head and after checking for binders. Recover the source ID from the row, keep the lookup charge and preserve every other premise. Both arms used the same native O3, fat LTO, synthetic PGO and mimalloc recipe on the eight-thread Intel host.

Two reversed counter pairs saved 0.480% [0.419%, 0.541%] of user instructions on Init and 0.352% [0.342%, 0.362%] on Std. Across all 278 exports the saving fell to 0.2691% [0.2688%, 0.2694%]. L2 fills rose 0.97% [0.40%, 1.55%]. One earlier attempt had inadequate counter coverage. Restart both arms before using any data from that block.

Six separate direct pairs gave 150.80 → 152.18 s, **+0.89% [−3.89%, +5.90%]**. Peak RSS changed by −0.13% [−3.59%, +3.45%]. Every run returned 162 accepts and 116 rejects with identical work and capacity charges per input. Intervals on changes use 95% Student limits on paired log ratios. The timing result leaves room for a small gain. Even its optimistic end falls far short of the [work reduction needed for a minute](#could-the-change-reach-a-minute). Leave this edit out and measure whole evaluation strategies.

## What must the evaluator leave alone?

**Check every argument, including the ones a function discards.** Whether the checker needs the argument's value is a separate question. Test both mistakes with a [small generator](discard_controls.py).

```sh
python3 -B scripts/bench/discard_controls.py 16 target/unused.ndjson
python3 -B scripts/bench/discard_controls.py 16 target/unused-ill.ndjson --variant ill
python3 -B scripts/bench/discard_controls.py 16 target/unused-wrong.ndjson --variant mismatch
```

Start from an opaque function `G : A → A`. Each iterator replaces its input function `f` with `λ x, f (f x)`. Sixteen iterations fit in a 2,752-byte export. Strict evaluation can construct 65,536 applications of `G` before a function discards the result and returns `a`. A proof of `P a` then suffices. The second input supplies a type where an element of `A` is required. The third returns `b` and still supplies the proof of `P a`. Expect accept, reject, reject.

Compare `63502e2` (A) with a test build (B) that calls `eval_node` in place of `thunk_general` at the end of [thunk](../../src/check/environment/kernel/eval.rs). Keep the direct bound-variable read. Both use native Intel O2, 24 codegen units, both graph features, mimalloc and automatic workers. [All 18 generated cases](evidence/demand-discard.csv) reproduced the same verdict, work and capacity per image on a second pass in reverse order. At depth 16 the accepted proof's managed peak rose from **1,162,090 to 24,725,918 bytes**.

Does this risk matter in practice? In [two reversed pairs on seven Arena exports](evidence/demand-checks.csv), the strict strategy cut user instructions on Init by 2.57% [2.55%, 2.58%] and on Std by 2.93% [2.92%, 2.94%]. On `perf/short-circuit-and-bad`, both checkers rejected, yet instructions rose **755.2% [754.1%, 756.3%]** and managed peak rose from 114,159,474 to 1,326,152,442 bytes. These are paired 95% log intervals. Batch wall and CPU time repeat on each row of a run. Count each run once. Keep demand-driven evaluation and test the negative input before promoting another strategy to a full run.

## Can an earlier check turn a shortcut into repeated reduction?

**Vary when arguments are first demanded.** A comparison strategy can pass both a repeated-expression test and a discarded-argument test, yet lose sharing when an earlier premise forces only one side. Use the [generator](forced_controls.py) to change that order.

```sh
for depth in 10 12 14 16; do
    python3 -B scripts/bench/forced_controls.py "$depth" "target/forced-$depth.ndjson"
    IN="target/forced-$depth.ndjson" target/release/kefir --axiom-policy=allow-all-declared-axioms
done
python3 -B scripts/bench/forced_controls.py 6 target/forced-bad.ndjson --reject
IN=target/forced-bad.ndjson target/release/kefir --axiom-policy=allow-all-declared-axioms
```

Here `G` and `H` map types to types. Build two copies of `D f x = f (f x)` with distinct syntax and binder names. Both `a` and `b` denote `(D^depth G) A`. Check a witness applied to a seed of type `a`, then compare the result type `A → H a` to `A → H b`. The negative uses a different base type in `b`. Expect four accepts and one rejection. Check that the generator really emits two bodies. Interning them together hid the failure in our first replay.

A test build tried to avoid structural equality work when its first operand had a constant head. It followed up to eight application edges before deciding whether to try syntax. The fallback still had to prove conversion. After the seed check, one argument can already have a value. Waiting for two unevaluated arguments can then miss the cheap proof that their sources agree.

On [Std and Cedar](evidence/forced-libraries.csv) together this saved 3.66% [3.65%, 3.67%] of user instructions. Elapsed time changed −6.65% [−29.23%, +23.15%]. Two reversed native O2 pairs used automatic workers, mimalloc and both graph features. A is `63502e2` and B the test build. The 95% Student intervals on paired log ratios measure repetition after selection.

**Reject the edit on scaling.** Subtract adjacent [work charges](evidence/forced-depths.csv) for depths 10, 12, 14, 16 to remove fixed startup costs. The control added 204 units each time. The test build added 14,199, then 56,143, then 223,868. Its peak managed bytes rose to 3,099,742 against 1,162,090. All verdicts and charges repeated exactly twice per image, including a second depth-six control. The two production PGO builds in the table also gave the constant increments. No timing extrapolation is needed to veto a shortcut that turns this linear construction into roughly four times the work for each two extra levels.

### How long must a successful comparison stay available?

At `baf6737` the four positive checks above added 14,016, 30,914 and
147,646 work units between depths. A rebuild of `63502e2` still added 204
each time. The later checker had stopped reusing syntax comparisons under
a binder. Its cache key omits binder depth. The same two indices can denote
equal captures in a Pi domain and different variables in its body.

**Change the sharing pattern without changing the proof.** Give the right
side two distinct outer lambdas for `D`, sharing the same body. Alternate
them at successive applications. Use the same checker invocation as above.

```sh
python3 -B scripts/bench/forced_controls.py 18 target/alternating.ndjson --copies 2
python3 -B scripts/bench/forced_controls.py 6 target/alternating-bad.ndjson --copies 2 --reject
```

| Where a matched pair survives | Depth 18, one row | Depth 18, alternating | Managed peak, alternating (bytes) |
| --- | ---: | ---: | ---: |
| Only at binder depth zero (`origin`) | 2,305,351 | 2,305,423 | 8,998,726 |
| Existing cache for closed pairs (`closed`) | 1,125,696 | 2,305,422 | 8,998,726 |
| Last success at the same cutoff (`last`) | 1,125,696 | 1,764,779 | 5,066,566 |
| All pairs below binders (`bounded`) | 1,125,696 | 1,125,770 | 1,162,090 |
| Only lambdas and Pis below binders (`binders`) | 1,125,696 | 1,125,770 | 1,162,090 |

The middle columns give exact work units. Each optimized build checked
[25 inputs](evidence/syntax-sharing.csv) twice in opposite orders, accepting
20 and rejecting all five changed bases. Separate diagnostic builds
reproduced the charges. At depth 16 with one row the function-only walk reused
15 comparisons and built 64 short applications, down from 8,264. With
two rows the added work stayed at 204 per two levels from 12 through 18.

Two traces explain why the numbers jump. With two rows at depth 16, both
function pairs landed in slot 7 of the 16-slot [cache](../../src/check/environment/kernel/table.rs)
in the closed-pair experiment. Neither pair survived to its next use.
With eight rows at depth 18 the function-only walk still succeeded on its first
try. The extra 1,025 units came from [growing the input expression array](../../src/syntax/expressions/nodes.rs)
during decoding. It charged for copying 64 rows of 16 bytes and one allocation.

**Test the cost on other proofs.** Caching every successful pair below
a binder changed which comparisons completed within the probe. On
`perf/grind-field-kernel-cancel` managed peak rose from 287,032,834 to
313,771,106 bytes. Four order-balanced pairs on the i5-10210U measured 3.66%
longer elapsed time [2.48%, 4.85%] and 10.48% more peak RSS [10.45%, 10.51%].
Restricting reuse to lambdas and Pis restored both original charges. The
elapsed change was −0.09% [−1.26%, +1.08%] and peak RSS changed by +0.16%
[−0.28%, +0.60%]. These are 95% Student intervals on paired log ratios
with native O3, fat LTO, synthetic PGO, mimalloc and automatic workers.

The function-only experiment kept the ordered source IDs and binder depth
for one [syntax walk](../../src/check/environment/kernel/defeq/syntax.rs).
Both environments and universe instances stay fixed within that walk.
Each new function proof visits the domain and body. After the root visit,
63 steps allow at most 31 pairs (372 bytes on the stack). A test using
the same indices in a domain and its body fails if the depth is removed.

**Keep the current evaluator.** On the one-row example at depth 18 the
experiment cut elapsed time from 23.58 ± 0.45 to 1.81 ± 0.04 ms and peak
RSS by 65.45% [65.26%, 65.64%]. All four complete Arena pairs were slower.
Each pass returned 162 accepts and 116 rejects. Nine inputs changed charges.

| Full Arena | Current | Function pairs | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 139.25 ± 3.11 | 143.03 ± 2.84 | +2.72% [+0.06%, +5.44%] |
| CPU (s) | 1,039.30 ± 7.22 | 1,048.53 ± 7.95 | +0.89% [+0.64%, +1.13%] |
| Instructions (G) | 1,603.509 ± 0.011 | 1,606.457 ± 0.013 | +0.184% [+0.182%, +0.185%] |
| L2 fills (G) | 58.16 ± 0.26 | 59.33 ± 0.26 | +2.01% [+1.17%, +2.86%] |
| Peak RSS (GiB) | 9.01 ± 0.17 | 9.18 ± 0.13 | +1.80% [−1.30%, +5.01%] |

In the [paired observations](evidence/syntax-pairs.csv), A is `baf6737`.
B is the function-only experiment except in `cancel-bounded`, where it
retained every matched pair below a binder. For the generated examples
use twelve pairs after warmup, process peaks and separate counter runs.
For Arena use four fresh pairs, user counters at 100% coverage and combined
RSS sampled every 100 ms. The ± values give 95% Student intervals on means.

## Can two matching heads still hide an expensive unused argument?

**Test both a closed type and the type of an application.** A prototype matched the original checker on all 278 Arena verdicts. On a separate 2,926-byte input, it charged **22.2 times** the work of the original checker. Another design passed that test, then needed **22.5 times** the original work when both types came from applications.

Use [this generator](unused_index.py) with `target` as an existing output directory. Use fresh destination names. Pass each file as `IN` to a checker with `--axiom-policy=allow-all-declared-axioms`.

```sh
python3 scripts/bench/unused_index.py 16 target/closed.ndjson
python3 scripts/bench/unused_index.py 16 target/applied.ndjson --applied
python3 scripts/bench/unused_index.py 9 target/observed.ndjson --applied --variant observed
python3 scripts/bench/unused_index.py 16 target/ill.ndjson --applied --variant ill
```

Let `G` be an opaque function from `A` to `A`. Each new source row in the doubling chain composes the previous function with itself. Call the resulting function `f`. At depth 16, expanding `f a` produces 65,536 applications of `G`. Define a regular family `I x := P`, where `P` is a proposition.

* The closed case supplies a witness of `I (f a)` to a function expecting `I (f b)`.
* The applied case supplies `h (f a)` to `k (f b)`. The result type of `h` and the domain of the remaining argument to `k` now require substitution.
* Both should pass. In `observed`, change the family body to `Q x` for an opaque predicate `Q`. The distinct bases now matter. In `ill`, keep the constant family and supply the type `A` itself where an element is required. Both mutants must fail.

### Check growth before checking speed

[Two fresh checks per cell](evidence/unused-index.csv) gave identical charges in each native O2 image. The harness checked the exit status and verdict in all 384 runs. These are work units from the checker, without timing noise.

| Case | Depth | Original | Direct comparison | Compiled operands | Guarded comparison |
| --- | ---: | ---: | ---: | ---: | ---: |
| Closed | 16 | 1,125,276 | 24,961,139 | 1,125,285 | 1,125,276 |
| Applied | 8 | 1,125,144 | 1,238,709 | 1,238,225 | 1,125,144 |
| Applied | 12 | 1,125,300 | 2,273,031 | 2,135,731 | 1,125,300 |
| Applied | 16 | 1,125,456 | 24,961,314 | 25,309,940 | 1,125,456 |

Direct comparison sent two argument lists to [typed comparison](../../src/check/environment/kernel/defeq/arguments.rs) before building the outer values. For a regular definition that bypassed [the normal choice of whether to compare its arguments](../../src/check/environment/kernel/defeq/delta.rs). The compiled version used this shortcut only when the caller supplied the right shape. At depth 16, the applied case increased managed capacity from 1,162,090 to 56,186,402 bytes with direct comparison. All three still returned the expected verdict.

**Keep the decision about demand with the head.** The guarded experiment reused an existing value on exact head, universe instance and operand identity. It attempted typed comparison of unequal operands only for a fully applied committed inductive family, following the rule already used for [type conversion](../../src/check/environment/kernel/defeq.rs). Every other mismatch went through ordinary evaluation. That restored the original work and managed peak on all 16 positive controls. Repeat the negative controls whenever changing the guard.

In the CSV, `direct` postpones both outer applications, `one` postpones only the expected type and `rigid` adds the guard to `one`. `program` compiles the binder sequence and `slots` also passes the operands directly. `recursive` extends direct comparison to suspended subterms. The two deepest positive cells for each recursive case are empty because depth 12 already exceeded ten million work units. This cutoff applied only to that experiment.

## Are two paths still sharing the right work?

[Generate a shared proof DAG](divergent.py) whose paths differ in the variables that the body ignores. Given `a b : A`, `J : A → A → A`, `P : A → Prop` and an outer variable `x : A`, start both sides at `x`. At each level construct

```text
left'  = J ((λ r : A, left) a) ((λ r : A, left) b)
right' = J right right
```

The two calls use the same lambda. Both children on the right name the same row. Each new lambda shifts the index of `x` in the left body. In the default control, the second argument to `use : (z : A) → P z → P z` must have type `P left` and the result must check against `P right`. This tests whether a checker can keep the same value through checking, substitution and comparison. Use `--mode index` to compare only the result index or `--mode type` to put the left term inside a declaration's type.

```sh
python3 -B scripts/bench/divergent.py 20 target/shared.ndjson
python3 -B scripts/bench/divergent.py 16 target/discarded-type.ndjson --variant ill
python3 -B scripts/bench/divergent.py 4 target/nearest.ndjson --variant nearest
```

The first should pass. In the second, one argument at every level supplies the type `A` where an element of `A` is required. Reject it even though the body ignores that argument. The third changes the left leaf to read the innermost binder. The baseline declines with `support.semantic`. Record that separately from a rejection. Accepting the changed leaf would be a correctness failure.

**Sweep depths on both sides of a jump in memory.** Compare `5ca5ad4` with an experiment that always uses the complete environment ID for open terms in [the evaluation memo](../../src/check/environment/kernel/eval.rs). The [observed work and capacity](evidence/architecture-divergent.csv) in the default control look very different at depth 16 and almost identical at 21.

| Depth | Control work | Full environment work | Control peak, bytes | Full environment peak, bytes |
| ---: | ---: | ---: | ---: | ---: |
| 14 | 1,129,412 | 1,129,743 | 1,162,090 | 1,162,090 |
| 16 | 1,132,243 | 1,374,394 | 1,162,090 | 2,096,806 |
| 20 | 1,133,755 | 1,376,006 | 1,162,090 | 2,096,806 |
| 21 | 1,375,897 | 1,376,409 | 2,096,806 | 2,096,806 |
| 22 | 1,376,278 | 1,376,834 | 2,096,806 | 2,096,806 |

This is evidence of a change in where the jump occurs. The data do not establish exponential growth. Each of four native O2 images ran all 48 fixtures twice, reversing order on the second pass. All agreed on 33 accepts, 12 rejects and three declines. Each reproduced its own charges exactly. The other two images carry a neutral value beside its type (`paired`) or pass [argument slots directly](PERFORMANCE-APPLICATIONS.md#did-passing-the-argument-directly-eliminate-the-lookup) (`registers`).

## Does a successful check preserve the producer's type?

A proof can cost much more to check when several consumers use the
same subproof. Give `join` the type `(x : A) → P x → P x → P x`.
Start with `pa : P a` and build `p' = join a p p` at each level.
The [generator](repeated_proof.py) passes the **same expression ID**
twice. At depth 22 the export still has just 86 records and 3,449 bytes.

```sh
python3 -B scripts/bench/repeated_proof.py 22 target/shared-proof.ndjson
python3 -B scripts/bench/repeated_proof.py 22 target/bad-premise.ndjson --variant premise
python3 -B scripts/bench/repeated_proof.py 22 target/bad-result.ndjson --variant result
```

With `--axiom-policy=allow-all-declared-axioms`, accept the first.
Reject the second, which passes a proof of `P b` as the final argument,
and the third, which claims the whole result proves `P b`.

An experimental evaluator compared dependent argument types inside
the caller's frame. When the comparison succeeded, one version returned
without saving the type. The next consumer could have a different
expected type and had to check the producer again. Two variants saved
the producer's own checked codomain, either evaluated or suspended.
Caching the consumer's goal under the producer's ID would be unsound
without a justification for reusing that judgment in the new context.

At depth 22 the valid proof cost **13,720,963** charged units when the
type was discarded and **1,125,817** with a suspension. The wrong result
cost 26,307,229 and 1,133,594 respectively. The [depth sweep](evidence/repeated-proof.csv)
includes the original evaluator and a version that always constructs
the value before comparing (`publish`). All five agreed on the 33
outcomes. These are deterministic budget charges, distinct from
retired instructions.

On Std, saving the suspension reduced argument frames from 16,550,026
to 2,168,621. Direct comparisons that succeeded fell from 14,939,464 to
591,738. A high success count included repeated work. These counts
come from separate diagnostic builds that matched the timed builds'
work and managed memory charges.

| Init + Std | Wall (s) | Wall change | Instructions | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| Control | 10.82 ± 0.40 | — | — | — |
| Discard | 16.44 ± 0.32 | +52.01% [46.80, 57.41] | +84.832% [84.828, 84.837] | −5.44% [−6.92, −3.94] |
| Evaluate | 11.16 ± 0.55 | +3.17% [−2.57, 9.24] | +7.588% [7.585, 7.590] | +1.59% [−2.87, 6.25] |
| Suspend | 11.22 ± 0.30 | +3.71% [2.37, 5.06] | +7.773% [7.771, 7.776] | +0.36% [−3.88, 4.78] |

[Four balanced blocks](evidence/repeated-proof-local.csv) on the Intel
i5-10210U, native O2 without PGO or LTO, using user-mode counters.
Sum time and instructions over Init and Std and take the larger peak
RSS. Means and paired log changes have 95% Student intervals. All
arms include the experimental [compact lookup](PERFORMANCE-PARALLEL.md).
Reusing the result addressed the repeated work. Both versions still
executed more instructions than the control. Keep the existing evaluator.

**Can we remember only that the proof checked?** A sixth evaluator
put a flag under the complete inference key after a successful direct
comparison. The first request for the intrinsic type reconstructed it
without rechecking the arguments and replaced the flag. All 33 outcomes
still matched. The valid depth-22 proof cost 1,125,837 units.

Separate counters recorded 200,159 reconstructions for 441,968 flags
on Init and 254,065 for 591,460 on Std. Both builds reproduced the
timed resource charges. In [four fresh blocks](evidence/repeated-proof-receipts.csv)
with the same setup, switching from a suspended type to the flag changed
wall time by −1.486 [−5.950, +3.190]%, instructions by
+0.148 [+0.145, +0.151]% and peak RSS by
−0.019 [−1.295, +1.274]%. Against the original evaluator in those
blocks wall time changed by +3.265 [+0.289, +6.329]%. Deferring the type
alone did not close the gap.
