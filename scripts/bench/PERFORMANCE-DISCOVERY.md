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

### Read the result

- The full score is inverse median seconds per state. Within each matched state, center the natural logs of direct times. Pool squared residuals with one degree of freedom spent on each state mean. Use the [one-sided 95% upper bound on standard deviation](https://www.itl.nist.gov/div898/handbook/prc/section2/prc231.htm) from the lower 5% chi-square quantile. This assumes independent, approximately normal log errors with common variance. Check for drift, order effects and a changing noise floor.
- Without a repeated state the result stays `untested`. Otherwise keep pairs whose absolute full-score difference exceeds the greater of 1% and twice that noise bound, times the pair mean. A proxy tie casts no vote. Kendall’s restricted τ is (agreements − reversals) / votes. The cost ratio is the median across states of full median seconds divided by the cost of one local score.
- Keep the full-score mask fixed. Permute proxy scores across states and recompute τ. Report both one-sided tails, excluding permutations with no votes. Through eight states use every ordering. Above eight use 9,999 seeded draws plus the observation, following the [randomized permutation test convention](https://docs.scipy.org/doc/scipy/reference/generated/scipy.stats.permutation_test.html).
- A significant inversion (`reverse`, negative tail ≤ 0.05) calls for a different kind of test immediately. Otherwise require six distinct states participating in votes. Below τ = 0.5 the test is `invalid`. At or above 0.5 it is `validated` only when the positive tail is ≤ 0.05. In all other cases it remains `untested`.
- Kefir adds a correctness check. A proxy pass followed by a wrong full answer makes the test `unsafe`, even if a retry succeeds. Quarantine that source and add the missing counterexample before further use.

These thresholds guide exploration. Repeated looks, reusing measurements across decisions and selecting which states to confirm all affect inference. Report an independent paired estimate for the selected edit. Never substitute the ranking statistic for a speedup or count individual exports, sampling points or processor events as independent full runs.
