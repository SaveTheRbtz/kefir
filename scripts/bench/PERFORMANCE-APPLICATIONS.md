# Which parts of a proof check have to disappear together?

**On this Intel laptop, even making value construction and access free leaves 76 seconds of work at full occupancy.** Making all the other observed typing and conversion work free leaves 79 seconds. Look for an algorithm that removes both the logical steps and the data movement those steps require.

**One change large enough to test** would replace the evaluator for recursive Pi argument checks and all nontrivial conversions. They cover [94.83 ± 0.46% of worker CPU time](#count-the-entire-subtree-that-might-disappear). Making all that work five times faster [projects 56.9–59.4 seconds with the recorded gaps](#how-large-a-change-could-fit-with-the-current-scheduler). This is a required scale of improvement. The [nine prototypes](#which-experiments-cut-both-kinds-of-work) each affected a much smaller part of a check.

The [production target](PERFORMANCE-TARGET.md) is 60 seconds for 278 fresh checks. The [restored evaluator](#can-we-compare-a-type-before-reducing-it) took **135.07 ± 5.08 seconds** at `17db52a`. Each check reads the original input and starts with an empty proof environment.

## Count each instant once

A check calls inference, inference asks for a comparison, and comparison builds or looks up values. Inclusive timings charge the same work several times. Use [Proofiler’s account command](https://github.com/SaveTheRbtz/kefir-proofiler/tree/866d6e6267174b64b440f5233852469b49927ecf#which-operation-should-get-the-time) on [both full recordings with inlined callers](PERFORMANCE-TARGET.md#which-work-is-big-enough-to-matter).

```sh
python3 -B ../kefir-proofiler/proofiler.py account timeline.html \
  ::check_applied_argument ::infer_miss ::push_fresh ::env_push ::env_at \
  ::extend_sequence ::probe_source ::small_application ::apply_many \
  ::defeq_inner ::thunk > workers.csv
```

Give each sample to its nearest visible match, starting at the leaf. Each of the 88 worker threads divides its own running time among its samples. Use one fraction per whole recording. [The two measurements](evidence/architecture-slot-service.csv) give the following means and 95% Student intervals in percentage points. The intervals describe variation between the two captures. They do not include systematic errors from missing frames.

| Nearest matching operation | Worker CPU |
| --- | ---: |
| Construct, apply or look up values and bindings | 49.26 ± 4.37% |
| Compare for definitional equality (`defeq_inner`) | 26.60 ± 1.79% |
| Check an argument or infer a missing type (`check_applied_argument`, `infer_miss`) | 20.43 ± 3.35% |
| No visible match | 3.71 ± 0.77% |

All eight other names in the command belong to the first row. The biggest two there are probing a source expression's evaluation memo (13.17 ± 0.55%) and evaluating a short application (10.34 ± 0.94%). Each category includes work in unlisted callees. For example, a table probe beneath `defeq_inner` with no closer match stays under comparison. Short call histories can also hide the caller. These are estimates of where to look. Only running a changed checker can measure what it actually saves.

## What if one side improves much more?

Combine comparison and typing as **judgments**. For each export, divide each group's measured CPU time by its proposed speedup. Keep unmatched work and all other threads. Use [Proofiler budget](https://github.com/SaveTheRbtz/kefir-proofiler/tree/866d6e6267174b64b440f5233852469b49927ecf#how-much-faster-must-a-second-change-be) with the same fractions for every worker of the export. For instance, to test twice as fast on values and four times on judgments, give `--split` the fixed fraction `unmatched + values / 2`, the eligible fraction `judgments` and set `--factor 4`.

| Values | Judgments | All eight CPUs busy | Keep measured unused capacity | Longest Mathlib worker including start delay |
| --- | --- | ---: | ---: | ---: |
| Free | Unchanged | 75.6–76.7 s | 90.5–92.1 s | 71.4–74.1 s |
| Unchanged | Free | 78.5–79.3 s | 92.3–95.8 s | 74.1–78.2 s |
| 2× | 4× | 62.8–63.0 s | 76.6–79.4 s | 64.8–68.3 s |
| 4× | 2× | 62.0–62.4 s | 76.2–78.5 s | 64.1–67.3 s |
| 3× | 5× | 49.7–49.8 s | 63.5–66.2 s | 57.3–60.9 s |
| 4× | 4× | 47.5–47.6 s | 61.4–64.0 s | 56.0–59.5 s |

These are [scenario ranges across recordings](evidence/architecture-slot-budget.csv). The three columns test separate constraints. The last retains the delay from process launch to first dispatch, then assumes uninterrupted worker service. `Free` uses a factor of a billion. The relative speeds act on the assigned time, including any callees. Replacing the arithmetic by a faster algorithm could change other groups too.

**A viable design would cut both groups by about three quarters and give back at least four seconds of idle time in the slower recording.** At 4×, the last Mathlib worker still needs 18.8–18.9 CPU-seconds after launch. Allow time for scheduling and finalization. Keep the [earlier goals](PERFORMANCE-TARGET.md#what-would-fit-in-a-minute) of a first dispatch within 38 seconds of suite start and at most 64 idle CPU-seconds. If utilization stays as recorded, the two groups need a common factor of 4.20–4.62.

## Does comparing before construction do enough?

The first experiment could hold the actual type as its original expression, environment and universe instance until demanded. The checked bit and synthesized type remained independent of the expected type. For a new neutral application the comparison read the two heads and argument lists, checked the universes and compared unequal arguments in order. The [existing typed comparison](../../src/check/environment/kernel/defeq/arguments.rs) still handled proof arguments and dependent types. A failed match returned to ordinary evaluation.

Run a native O2 observer with counters local to each thread, once against the checker at `9f44f37` and once against this prototype. [Across all 278 fresh checks](evidence/architecture-slot-counts.csv), both reproduced 162 accepts and 116 rejects and all report fields except build and specification digests and the two resource charges. Input digests matched before and after. The control also matched both charges on every export. The prototype succeeded at 99,594,297 of 103,951,909 attempted comparisons of unbuilt applications (95.81%). Of those successes, 71,847,905 had identical argument IDs. A successful shortcut can replace a check that would have returned immediately on identical value IDs.

| Calls on all checker threads | Original | Prototype | Change |
| --- | ---: | ---: | ---: |
| Allocate a value | 504,401,935 | 477,020,432 | −5.43% |
| Apply a sequence | 418,190,802 | 369,179,610 | −11.72% |
| Enter comparison with different IDs | 243,702,327 | 216,844,396 | −11.02% |
| Look up a source evaluation | 692,865,191 | 731,238,667 | +5.54% |
| Read a variable binding | 1,099,938,790 | 1,221,483,536 | +11.05% |
| Request an argument value or suspension | 1,384,976,073 | 1,530,308,457 | +10.49% |

These are event counts from one paired diagnostic. Per value saved, the new path made 5.3 extra requests for argument values and 4.4 extra binding reads. These are aggregate ratios. A request for a suspension can return an existing value. The new path still prepared operands and could prepare them again on later demand. Init and Std both looked better than Mathlib. Peak managed bytes fell 4.39% and 10.33% on the two small inputs, yet rose 0.97% on Mathlib and 1.50% on Cedar. The worker graph can also change which data survive a declaration.

### Give the shortcut every saving it appears to earn

[Restrict the counters to workers](evidence/architecture-slot-workers.csv) to match the timelines. For each of the eleven threaded exports, take the eight worker summaries before the checking thread exits. The original value creation counts match [the separate lifetime study](evidence/architecture-value-lifetimes.csv) exactly on each export, 464,809,534 in total.

For each operation, multiply its assigned time by the ratio of new to old calls, capped at one. Ignore every increase and all new code. A missing denominator gets no savings. The `fewer-calls` scenario still takes **130.0–130.3 seconds at full occupancy**. This assumes the calls removed cost the average for their operation. An unusually expensive subset could save more, and a cold path could save less. Discounting the calls a second time under their parents would hide the problem.

The [unused index control](PERFORMANCE-DISCOVERY.md#can-two-matching-heads-still-hide-an-expensive-unused-argument) also exposed a scaling failure on valid inputs. Eagerly comparing operands of two matching definitions can do far more work than unfolding a definition that ignores its argument.

## Which experiments cut both kinds of work?

Nine prototypes tested different ways to avoid building a value, substituting arguments or reconstructing a key. Each started from `9f44f37`. These [measurements](evidence/architecture-slot-variants.csv) used native O2, 24 code generation units, the production graph options and mimalloc, with LTO and PGO off. Run each pair in both orders on fresh processes, checking outcomes and recording both resource charges. Brackets give 95% paired Student intervals on log ratios. Two pairs give little precision for elapsed time. All counter coverage exceeded 95%. Managed capacity changes repeated exactly.

| Experiment | User instructions on Init | User instructions on Std | Managed peak on Std |
| --- | ---: | ---: | ---: |
| `graph/row` verifies the key against the existing value or closure | +0.24% [+0.23, +0.25] | +0.29% [+0.28, +0.31] | −4.46% |
| `graph/packed` stores common evaluation keys in 16 bytes and spills wide fields | +0.79% [+0.78, +0.80] | +0.34% [+0.33, +0.35] | −2.51% |
| `zip/slotwalk` borrows operands through beta and Pi substitution | +1.53% [+1.52, +1.54] | +1.63% [+1.59, +1.66] | −0.47% |
| `shape/plan` compiles up to eight explicit binders into operand selectors | +1.04% [+1.02, +1.05] | +0.24% [+0.23, +0.25] | −3.30% |
| `shape/operands` also compares typed operand arrays directly | +1.44% [+1.43, +1.45] | +0.77% [+0.77, +0.78] | −6.78% |
| `push/frame` suspends both types until demanded | +0.55% [+0.54, +0.56] | +0.32% [+0.30, +0.35] | −10.33% |
| `push/chain` recursively compares suspended arguments | +10.87% [+10.85, +10.88] | +10.97% [+10.96, +10.98] | +3.31% |
| `push/use` builds the inferred type and suspends the expected one | −0.94% [−0.95, −0.93] | −1.06% [−1.07, −1.05] | −5.69% |
| `push/rigid` restricts the shortcut on unequal IDs to fully applied inductive families | −0.99% [−1.00, −0.98] | −0.85% [−0.86, −0.85] | −5.70% |

The first layout saves 144 MiB on each input. Eight workers each hold up to 2¹⁹ slots for values and as many for closures. Cutting 20 and 16 bytes per slot predicts the entire saving. Verifying the key requires a dependent read of the object. The local wall intervals include both gains and losses.

The borrowed operands illustrate why we need to count work beyond the operation being changed. Inside comparison on Init, binding construction fell from 8,485,706 to 6,695,888 (−21.1%). Application sequence calls fell only from 5,686,375 to 5,675,328 (−0.19%). The [single paired counts](evidence/architecture-slot-borrow.csv) come from a build that can switch between materialized bindings (A) and borrowed operands (B). The checker still runs almost every application.

Only the guarded version reduced instruction counts on both inputs and avoided the [discarded argument problem](PERFORMANCE-DISCOVERY.md#can-two-matching-heads-still-hide-an-expensive-unused-argument). Test it on the full suite before considering any change to the production build.

### Did the saving transfer to the full suite?

**It got smaller.** In [four complete runs](evidence/architecture-slot-arena.csv) the instruction saving fell to 0.467% overall, including 0.416% [0.414, 0.418] on Mathlib. All four reproduced the 162 accepts and 116 rejects. The guarded prototype changed work charges on 74 exports and peak managed capacity on 28. Each build repeated its own charges exactly. The control agreed with the production charges throughout.

| All 278 exports | Control | Guarded | Paired change, 95% interval |
| --- | ---: | ---: | ---: |
| Wall seconds | 176.79 | 174.37 | −1.37% [−2.63, −0.09] |
| Child CPU-seconds | 1,264.08 | 1,259.43 | −0.37% [−6.44, +6.09] |
| Billion user instructions | 2,128.145 | 2,118.215 | −0.467% [−0.467, −0.466] |
| Billion L2 lines filled | 59.62 | 60.81 | +2.00% [+0.85, +3.16] |
| Billion branch misses | 14.07 | 14.23 | +1.19% [+1.18, +1.21] |
| Peak aggregate RSS, GiB | 9.84 | 10.03 | +1.90% [−14.36, +21.24] |
| Median aggregate RSS, GiB | 6.51 | 6.60 | +1.44% [−6.99, +10.64] |
| Largest per-export managed peak, GiB | 5.458 | 5.460 | +0.036% |

These means include counter collection on the **O2 screening builds** in AB then BA order, with automatic parallelism. Each event had 100% coverage. The CSV includes each run and the nine exports above ten billion user instructions. The RSS sampler summed processes running the checker image every 100 ms, with a maximum gap of 124 ms. The sampler used 2.71 CPU-seconds per suite on average and can miss transient peaks. Child CPU time includes the counter wrapper.

Two pairs capture little of the variation between builds or over longer periods. The wall interval is encouraging for this particular build. A reduction of this size would leave almost the entire [597 CPU-second deficit](PERFORMANCE-TARGET.md) even if it transferred to production. The added cache traffic and branch misses, changes in resource charges and small size of the opportunity argue for leaving this code out of the checker. Test an algorithm that discharges an entire typing obligation together with its conversions.

## Could a proof pattern replace a whole derivation?

**Even making all the work attributed to constant pairs free leaves 65 seconds at full occupancy.** Include applications with local variables, lambdas and other producers. Also address the conversions that start elsewhere. Making both of those broader regions five times faster would leave 47.9–48.1 seconds of CPU demand divided by eight. We would still need to improve the schedule.

Consider `f a (g b)`. In one fresh export we might have already checked a derivation about how `f` consumes the result of `g`. Can we prove that derivation under typed parameters, then use it on new inputs? [Certifying, incremental type checking](https://mqtthiqs.github.io/academia/cpp2012.pdf#page=5) illustrates attaching substitutions to open derivations. Here a match would still require exact scope, universes, checking of the substituted arguments and independently established premises.

### Give every match the benefit of the doubt

In [two full runs](evidence/architecture-edges.csv), mark each argument being checked by [infer_arguments](../../src/check/environment/kernel/infer.rs) outside conversion. For a syntactic constant taking a constant or a constant application, use four integers as the key.

* The name of the function taking the argument and the position of that argument, including any already applied prefix.
* The name of the function producing the argument and the number of operands supplied to it, possibly zero.

Start over for each worker in each export. Credit even incomplete earlier attempts and ignore differences in all operands, bindings and universe levels. A new application inference interrupts its parent's attribution. A nontrivial [conversion](../../src/check/environment/kernel/defeq.rs) keeps the initiating argument for its entire dynamic extent. This assigns nested work once, including calls that might still be necessary. A shared operand means an exact expression ID occurs among both the last 32 earlier arguments and the outermost 32 operands of the producer. This extra filter misses links through substitutions.

Of 350,609,716 checked argument steps, 178,414,957 had a previous occurrence of their pair on that worker. Of these, 68,374,786 also shared an operand. There were 12,854,933 distinct keys summed over workers. All counts agreed between runs, as did the outcomes and resource charges of every export with production.

| Work credited to the design | Worker CPU, 95% interval | Assumed speed | Fully busy | Same gaps | Longest Mathlib lane with dispatch delay |
| --- | ---: | ---: | ---: | ---: | ---: |
| Repeated pair sharing an operand | 21.76 ± 0.30% | Free | 110.3–110.5 s | 124.3–126.8 s | 89.8–93.1 s |
| Any repeated pair | 47.10 ± 0.02% | Free | 78.7–78.9 s | 92.7–95.2 s | 73.6–76.9 s |
| Any constant pair, even on first sight | 58.11 ± 0.30% | Free | 65.0–65.3 s | 79.0–81.5 s | 65.1–68.4 s |
| Repeated pairs and all conversions | 73.37 ± 0.53% | 5× | 64.2–64.5 s | 78.2–80.8 s | 65.1–68.5 s |
| Any argument to a constant | 84.78 ± 0.46% | 5× | 52.9–53.1 s | 66.9–69.4 s | 59.4–62.7 s |
| Any argument to a constant and all conversions | 89.856 ± 0.006% | 5× | 47.9–48.1 s | 61.9–64.4 s | 56.5–59.8 s |

The [ranges](evidence/architecture-edges-budget.csv) cross two observations with both full Proofiler timelines, using each export's own fractions. Other threads keep their original cost. The ± values are Student intervals in percentage points across the two sampling periods. They measure repeatability only. With thread CPU timers at 1,700,033 and 2,270,041 ns, the observers recorded 729,636 and 544,140 ticks. Charge 3,171 and 22 late ticks at delivery. Exclude 50,981 and 37,763 ticks spent classifying calls. The diagnostic still changes the code and its memory accesses. In two reversed local pairs, CPU time rose 11.53% [−8.80, +36.39] on Init and 11.83% [−19.92, +56.17] on Std.

### How cheap must an operation become?

Use the last row to price a new evaluator. Outside conversion, checking arguments to a constant accounts for **34.79 ± 0.16%** of worker time. All nontrivial conversion accounts for **55.07 ± 0.16%**. Add them once. In the two timelines everything else needs [204.0–205.4 CPU-seconds](evidence/architecture-edges-cost.csv). Leaving room for 64 idle CPU-seconds gives the proposed algorithm **210.6–212.0 CPU-seconds**.

Normalize those two parts by the original 344,148,948 argument steps under constant heads and [240,396,859 nontrivial comparisons](evidence/architecture-slot-workers.csv). Let `a` and `c` be the new total CPU time in each part divided by its original count, in nanoseconds. Let `p` be any extra setup, guards or recovery in CPU-seconds that the two parts exclude. At the tighter end the test is

```text
0.344149 × a + 0.240397 × c + p ≤ 210.6
```

| Scenario | ns per original argument | ns per original comparison |
| --- | ---: | ---: |
| Current service in the recordings | 1,006–1,007 | 2,282–2,283 |
| Same speedup on both, zero setup | 237–238 | 537–541 |
| Comparisons 3× faster, zero setup | 80–85 | 761 |
| Comparisons 4× faster, zero setup | 213–217 | 570–571 |
| One candidate budget | 200 | 500 |

The last line allows roughly 21.6 CPU-seconds for setup and recovery. These are aggregate costs including all callees assigned to that part. A replacement can eliminate calls entirely. Keep the denominator fixed so that extra calls also count. The measurements come from different builds, and these costs cannot predict individual call latency.

**A design that speeds its own path up 5× has to reach at least 95.4–95.6% of the two parts before paying for setup.** Measure time still using the old evaluator, including the time spent returning to it. With 64 idle CPU-seconds, an implementation covering only the common shapes would have to be substantially faster to meet the deadline.

## Could a later witness pay for an earlier argument?

Suppose `combine : (x : D) → F x → P` and `elem : (x : D) → F x`. In `combine x (elem x)`, checking the second argument can give us independent evidence that `x` is a well-typed index. Would making all such checks free be enough? [Twelf's reconstruction rules](https://www.cs.cmu.edu/~twelf/guide-1-4/twelf_4.html) motivate looking at the position of a variable in a later premise or in the result.

**A successful comparison alone cannot supply that evidence.** Try `combine ((fun _ : D => x) D) (elem x)`. Reduction discards the ill-typed argument. The two indices would match, but accepting the term would be unsound. The [regression test](../../tests/dependent_arguments.rs) uses the redex on either side and on both, and distinguishes the valid discarded operand `y : D` from `D` itself. A future shortcut needs a checked, independently obtained type, the original index under its exact typed substitution, a matching domain and an acyclic justification. It must check the original term if any condition is uncertain.

### Count the entire subtree that might disappear

Instrument the [ordinary Pi argument checks](../../src/check/environment/kernel/infer.rs) in a separate observer. Record whether the current argument occurs directly in a later supplied binder's domain, directly in the resulting type, or possibly anywhere in the remaining Pi body. For the direct tests, follow the syntactic Pi prefix and look for exactly the bound variable, either alone or as an operand of a constant. Adjust the index as we cross each binder. Include unknown read sets in the broadest dependency test. None of these tests grants permission to skip work.

Give each category the full time inside any qualifying argument check, including every nested call. Count a tick once even under several qualifying arguments. Separately flag all time in nontrivial conversion. The union with conversion models a second algorithm that could speed up **every** conversion, including those that start elsewhere. These credits assume free discovery and include subproofs that could still need checking.

| Argument condition | Dynamic checks | Worker CPU under the check | Outside conversion | With all conversion |
| --- | ---: | ---: | ---: | ---: |
| Direct index in a later supplied domain | 140,901,591 | 24.01 ± 0.52% | 15.54 ± 0.42% | 70.76 ± 0.40% |
| Direct index in the resulting type | 62,798,609 | 10.15 ± 0.28% | 6.58 ± 0.19% | 61.80 ± 1.01% |
| Either direct occurrence | 150,277,200 | 26.35 ± 0.27% | 16.90 ± 0.23% | 72.12 ± 0.59% |
| Any possible dependence | 196,196,509 | 38.72 ± 0.47% | 22.91 ± 0.17% | 78.13 ± 0.64% |
| Every Pi argument check through this entry point | 349,515,121 | 90.52 ± 0.57% | 39.61 ± 0.35% | 94.83 ± 0.46% |

The [two fresh diagnostic runs](evidence/architecture-inversion.csv) agree on counts, on all 278 outcomes and on every charge. Worker check counts match the [independent counters](evidence/architecture-slot-workers.csv) on each of the eleven threaded exports. Use the same timers as in the [pair experiment](#give-every-match-the-benefit-of-the-doubt). Of 701,931 and 524,537 ticks, 2,912 and 15 were late. Exclude 26,649 and 20,053 ticks inside the probe. Intervals are 95% Student intervals in percentage points across the two periods. CPU cost of observing Init and Std in two reversed pairs was +5.84% [+4.06, +7.65] and +5.97% [+0.14, +12.15].

### How large a change could fit with the current scheduler?

[Replay these fractions on both timelines](evidence/architecture-inversion-budget.csv). As before, leave all non-worker time and all other exports unchanged. Treat the three columns as separate tests of feasibility. They give ranges across recordings and sampling periods.

| Assumption | Fully busy | Same gaps | Longest Mathlib lane with dispatch delay |
| --- | ---: | ---: | ---: |
| Every check with a direct occurrence is free | 104.6–104.8 s | 118.6–121.1 s | 85.7–89.0 s |
| Every check with any possible dependence is free | 89.2–89.5 s | 103.2–105.7 s | 77.2–80.6 s |
| Direct occurrences and all conversions 5× faster | 65.5–65.7 s | 79.5–82.0 s | 64.8–68.1 s |
| All possible dependencies and all conversions 5× faster | 59.5–59.8 s | 73.5–76.1 s | 61.9–65.2 s |
| All Pi argument checks through this entry point and all conversions 5× faster | 42.9–43.1 s | **56.9–59.4 s** | 53.8–57.1 s |

**Use the last row as the scope of an experiment.** It includes the recursive inference, value construction and reduction done in the argument subtrees. Optimizing the handful of instructions in the entry point could never earn that credit. Even a general solution to recovering indices would leave too much work on the original path.

At 5× with the original gaps, the remaining allowance for setup and slower cases is only **4.5–25.0 CPU-seconds**. With [64 idle CPU-seconds](PERFORMANCE-TARGET.md#what-would-fit-in-a-minute), that rises to 70.9–72.9. If `L` CPU-seconds inside the region keep running at their original speed and `p` seconds are new work, the extra cost is `0.8 × L + p`. At the tighter end, even zero setup permits only 5.7 CPU-seconds of unchanged work with the old gaps, or 88.6 with the improved schedule. This estimate assumes preserved costs elsewhere. Only a full run can verify a speedup.

## Can several applications share one lookup?

Consider giving an application a slot that holds its suspension, reduction result and intrinsic type. A checked bit would still be independent of all three. One possible way to address such slots is to group applications that have the same bindings. If many rows share a group, finding the group could replace many individual lookups.

**The groups were too small for that argument.** On the two small inputs, grouping by captured variables would reduce the number of lookups by a factor of 3.51–3.59 if one lookup per group replaced one per visit across all application visits. This idealization makes returning to a group free. It says nothing about the price of each lookup or the cost of other operations.

[Count original application requests](evidence/architecture-regions.csv) at entry to inference, suspension and evaluation. Start a fresh table per kernel attempt on each proof worker. Keep the incoming universe instance. For each open row with a plain read mask, group by that mask and the exact ordered sequence of value and type IDs it selects. Count one slot for each distinct source row in the group. This optimistic layout even lets disconnected parts of the source graph share a group. When a mask is unavailable, fall back to the complete environment in both layouts. Give closed rows the empty environment.

| Open rows with masks | Init | Std |
| --- | ---: | ---: |
| Visits | 21,195,160 | 34,571,282 |
| Distinct slots | 10,051,356 | 16,192,361 |
| Groups of matching captures | 6,786,198 | 11,137,734 |
| Slots per group | 1.48 | 1.45 |
| Slots in a group of one | 55.1% | 55.8% |
| Slots used by multiple operations | 17.2% | 18.0% |
| Slots per complete environment | 2.53 | 2.42 |
| Increase in distinct slots using complete environments | 26.0% | 26.5% |

Indexing a group directly by source row number also wastes space. Even allocating blocks of just four consecutive slots on demand uses 3.56× as many open slots on both inputs. The count charges four slots per distinct `source_id / 4` in a group. Using the full environment helps group size at the expense of duplicated values whenever an irrelevant binding changes.

These are exact counts on a diagnostic execution repeated twice, with no dropped events and unchanged outcomes and charges. Logging and sorting raised CPU time by 85% [38, 147] on Init and 73% [33, 126] on Std in two reversed pairs. Keep these numbers out of timing comparisons.

**For the next evaluator, pass a reference to the suspended computation along the edge that already requests it.** Try direct links from an argument to its checked type and reduction, with independent checks on both arguments even on a match. Reuse the same links when a conversion forces it. Only create a searchable entry to rediscover it from another context. Test how often that rediscovery is needed, including divergent binder histories that agree on every variable read. Count all work on the old path against the [fallback allowance](#how-large-a-change-could-fit-with-the-current-scheduler) before optimizing the lookup itself.

## Did passing the argument directly eliminate the lookup?

**A new path can hide work from an old counter.** In one experiment an argument carried references to both its original syntax and its caller's bindings. The checker could compare the result of one application with the domain of the next before building either. It kept a positive receipt separately from the synthesized type. If a subsequent query needed the intrinsic type, the checker had to derive it. The expected type could never serve as the answer.

The `registers` experiment on `5ca5ad4` did this for up to 16 arguments at the original universe instance. It could also evaluate short applications directly from the argument slots. In [one fresh diagnostic run](evidence/architecture-link-counts.csv) all 278 exports agreed with the control on the result and report apart from build identifiers and resource charges. Of 354,273,659 arguments entering the new path, 25,745,151 completed a structural match. Later queries requested 8,681,799 reconstructions. These are counts of events, so the ratio need not be a probability for an individual receipt.

| Millions of calls, all threads | [Original](evidence/architecture-slot-counts.csv) | Old function in new build | With its replacement | Net |
| --- | ---: | ---: | ---: | ---: |
| Check an argument | 355.18 | 12.66 | 366.94 | +3.31% |
| Infer a missing type | 144.54 | 61.60 | 155.70 | +7.72% |
| Probe a source evaluation | 692.87 | 578.57 | 695.94 | +0.44% |
| Start a short application | 361.18 | 322.52 | 364.76 | +0.99% |
| Push a binding | 730.91 | 612.42 | 612.42 | −16.21% |
| Allocate a value | 504.40 | 510.08 | 510.08 | +1.12% |
| Compare different IDs | 243.70 | 248.37 | 248.37 | +1.91% |

For the first four rows, add `check_in_frame`, `slot` plus `receipt_materialized`, `register` and `eval_frame` respectively. Count an attempted evaluation even when it returns to the original path. The accounting omits a frame’s private reads. Compare probes only at the source lookup boundary. One such call can still make more than one physical probe. The [control](evidence/architecture-slot-variants.csv) shares the same checker source digest, `bdc4314e`, as this round's control.

[Credit only reductions in calls](evidence/architecture-link-budget.csv) as in the [earlier estimate](#give-the-shortcut-every-saving-it-appears-to-earn), using the workers of each threaded export. Counting the old names alone would suggest 196–198 CPU-seconds of savings. Including the replacements leaves **11.5–12.0 CPU-seconds** even if all increases and additional code are free. These are two projections on the original recordings. The cost of a replacement call could differ substantially.

[Four fresh Proofiler captures on Init](evidence/architecture-link-profile.csv) show where the time went. In AB then BA order, `infer_miss` went from 6.49 and 6.30 worker CPU-seconds to 1.55 and 1.63. Together with the new functions it took **7.74 and 7.60**. Each sample goes to the nearest named function once. These are groups of visible operations. The new functions also do comparison and binding work. The CSV marks the new paths with `replacement=1`. These native O2 recordings have ordinary symbols, so inlined callees can land on their callers. Use those totals to investigate the shift. Keep them separate from the full recordings with inlined symbols above.

In two reversed pairs without the diagnostic counters the same algorithm **increased** retired user instructions by 4.10% [4.07, 4.13] on Init and 4.39% [4.39, 4.40] on Std. These are 95% paired log intervals for the O2 builds. Keep the current evaluator. Require any replacement to reduce the cost across both paths, including the work that crosses back from a successful shortcut.

## Can transitive equality remove most comparisons?

**Count what remains after the existing shortcut.** In a [fresh check of all 278 exports](evidence/architecture-prior.csv) the 88 proof workers compared different IDs 240,396,859 times. In 118,330,280 of those calls (49.22%) the two IDs were already connected. But the checker already found a positive pair in its table 95,758,495 times and obtained the same ID by forcing both sides another 9,699,200 times. Just 12,650,537 connected pairs (5.26% of all calls) reached `quick`. Earlier exits, including direct congruence, account for the remainder.

Keep one disjoint-set forest per evaluation graph. Join IDs after a successful comparison, a redirect on force or memo replacement, a weak head or core reduction or a successful definition unfolding. Ask whether the IDs are connected **on entry**. Keep running the original checker in every case. It returned false in six of the connected calls and aborted a probe in 17,604. These are intermediate calls, including speculative attempts. Connectivity alone has no authority to change a result. Both resource charges and all 162 accepts and 116 rejects matched the reference.

In the CSV, `hit_*` counts every operation inside one or more such calls once. These subtrees contain **zero** of the 349,515,121 argument checks and only 76,338 of the 138,809,855 inference misses. To estimate the scope, multiply each [operation’s exclusive worker time](evidence/architecture-slot-service.csv) on each export by the fraction of its entries inside those calls. The two recordings give 139.5–141.0 CPU-seconds (14.0–14.2% of worker time). Leaving the cost of the existing pair and forced-ID shortcuts in place subtracts their share of comparison entries alone, giving 23.3–23.4 CPU-seconds. These are sensitivity estimates with equal cost per entry. Fast returns likely cost less than average. Neither range is a measured saving or a confidence interval.

### What if the checker knew every later equality?

At graph disposal, revisit original allocations. As in the [rebuilding step in egg](https://arxiv.org/pdf/2004.03082#page=6), wait until the queries have finished to repair congruence. Here two simple passes repeat until nothing merges. Give each binding a number keyed by parent, value and optional type. Merge values with equal constructor fields after substituting representatives. Preserve the source, level instance, local ID, projection tags and argument order where applicable. Try once with singleton sets, then independently with all the joins observed at run time.

[Two reversed pairs on each input](evidence/architecture-classes.csv) gave identical counts across repeats. Sum the worker graphs separately. The last three columns show misses, then distinct keys after each reconstruction. Keep source row, environment, level instance and checking mode in each key, including failed attempts.

| Workers | Values created | Structural classes | With all joins | Inference misses | Structural keys | Keys with all joins |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Init | 10,558,286 | 10,117,961 | 4,291,522 | 3,738,962 | 3,729,339 | 3,719,440 |
| Std | 17,920,777 | 17,223,611 | 7,542,190 | 6,313,682 | 6,273,365 | 6,258,691 |

Even hindsight leaves distinct keys for all but 0.52% and 0.87% of the inference misses while merging 59% and 58% of the values. The smaller graph counts say little about peak live storage or work avoidable before the first check. The observer kept its own memory outside managed accounting and reproduced both charges. [Observer CPU time](evidence/architecture-class-cost.csv) rose 723% [653, 799] on Init and 700% [132, 2,666] on Std, with 95% paired log intervals. Use this reconstruction only to study opportunities.

## What happens when the value travels with its type?

**Preserve one identity for a suspended computation.** The checker has to verify the argument’s type even when substitution discards the value. Delaying the construction of a value and keeping its identity private have different effects on later comparison.

Run [four diagnostic modes on Init](evidence/architecture-link-demand.csv) in the same image. All four let a definition read an incoming sequence of arguments as its binding environment. Change two decisions independently. First, build bounded applications with known neutral heads immediately or delay them. Second, publish suspensions in the ordinary evaluation memo or keep them local until forced. A neutral head can take arguments without yet reducing its body.

| When built | Suspension ID | Comparisons, millions | Weak-head calls in comparison, millions | New values, millions | Managed peak, GiB |
| --- | --- | ---: | ---: | ---: | ---: |
| At producer | Published | 4.53 | 1.77 | 10.83 | 2.05 |
| On demand | Published | 7.44 | 2.12 | 15.65 | 2.30 |
| At producer | Local | 5.28 | 3.51 | 14.40 | 2.36 |
| On demand | Local | 9.68 | 5.43 | 26.49 | 3.02 |

These counts cover all threads. Both changes together added 1.49 million comparisons and 1.57 million weak-head calls beyond the sum of their separate effects. The interaction is the last row minus both middle rows plus the first. All four accepted. The first and last modes reproduced all counts and charges in a second diagnostic build. The two middle modes are single observations.

Only one design reduced user instructions on both small inputs. It produced an argument’s intrinsic type and its neutral value in a single traversal. The [eight proof workers](evidence/architecture-link-edges.csv) did this for 287,086 of 8,824,828 checked arguments on Init and 501,208 of 14,875,213 on Std. A separate experiment kept the type but allocated a fresh suspension per link. On Init that yielded 543,141 force attempts for 557,544 new links and only **two** direct reads of a pending link’s type. A force can be retried. Counting the attempts measures work.

### Which results carried over to the whole suite?

[Local screens](evidence/architecture-link-variants.csv) report paired changes in retired user instructions with 95% Student intervals on log ratios. Each uses one AB and one BA pair in fresh processes. These are native Intel O2 screening builds from `5ca5ad4` with both graph features, mimalloc and 24 codegen units, without PGO, LTO or diagnostic counters. All cases used automatic parallelism.

| Experiment | Change | Init | Std |
| --- | --- | ---: | ---: |
| `bridge` | Pass argument slots through recursive checks | +3.81% [+3.80, +3.82] | +4.28% [+4.28, +4.29] |
| `registers` | Also evaluate short applications from those slots | +4.10% [+4.07, +4.13] | +4.39% [+4.39, +4.40] |
| `walk` | Use slots only to instantiate the arguments and result | +1.69% [+1.68, +1.70] | +1.48% [+1.48, +1.49] |
| `direct` | Give the checked application its own suspension | +4.61% [+4.60, +4.63] | +4.98% [+4.97, +4.99] |
| `paired` | Produce the neutral value and intrinsic type together | −0.268% [−0.286, −0.251] | −0.039% [−0.053, −0.026] |
| `plain` | Delay applications that produce a type | +3.43% [+3.41, +3.44] | +3.31% [+3.27, +3.36] |
| `need` | Also try structural comparison before forcing | +12.36% [+12.35, +12.37] | +12.02% [+12.02, +12.02] |
| `spine` | Let a definition read its incoming arguments directly | +1.66% [+1.63, +1.69] | +1.92% [+1.91, +1.92] |
| `demand` | Also defer neutral construction and keep suspensions local | +41.89% [+41.87, +41.91] | +35.39% [+35.38, +35.40] |

**The local winner lost its advantage.** Test `paired` on [all 278 exports](evidence/architecture-link-arena.csv) in AB, BA, AB order. A separate analysis overlapped A in the first pair for about eleven seconds. The primary comparison uses the two clean pairs. Including all three changes the wall estimate to −0.25% [−1.92, +1.44] and instructions to +0.339% [+0.338, +0.340]. These are screening builds. Compare variants within this experiment.

| All exports | A, original | B, paired | Paired change, 95% interval |
| --- | ---: | ---: | ---: |
| Elapsed, s | 179.09 | 178.00 | −0.61% [−4.25, +3.17] |
| Child CPU, s | 1,264.91 | 1,277.10 | +0.96% [+0.47, +1.46] |
| Retired user instructions, billions | 2,128.15 | 2,135.37 | +0.339% [+0.335, +0.343] |
| L2 fills, billions | 60.46 | 63.47 | +4.98% [+4.38, +5.59] |
| Branch misses, billions | 14.10 | 14.32 | +1.54% [+0.77, +2.32] |
| Peak RSS, GiB | 10.04 | 9.81 | −2.23% [−38.16, +54.57] |
| Median RSS, GiB | 6.70 | 6.55 | −2.33% [−5.56, +1.02] |

Of the nine inputs above ten billion user instructions, only Init and Std saved instructions. Mathlib alone added 2.65 billion, +0.246% [+0.235, +0.257]. Every run reproduced all 162 accepts, 116 rejects and the non-accounting report fields. Charges were repeatable per image. Work changed on 80 inputs, rising on 28. Peak managed capacity changed on 26, rising on 15.

Counters covered the full measured interval. Child CPU includes `perf stat`. Sample the sum of checker RSS at 100 ms intervals, which can count shared pages several times. In the clean pairs the longest gap between samples was 117 ms and the sampler used 2.77 CPU-seconds on average. The intervals are too wide to establish any improvement in wall time or memory.

## Can a different reducer save enough?

**The reducer saved about 1% of full-suite instructions.** The new reducer remembered completed intermediate results and recognized values already in head form when allocating them. The original evaluator can force a delayed argument before spending a reduction frame. Entering the new reducer first changed which valid terms fit.

[Four complete Arena checks](evidence/architecture-heads-arena.csv) in AB then BA order compared the parent (A) with this reducer (B). Each run checked all 278 fresh exports, with 162 accepts and 116 rejects. All reports matched except for work charges on 202 exports and managed peaks on 20. These are Intel screening builds from `4f2e65b`, native O2 with 24 codegen units, both graph features, automatic proof workers and mimalloc, without LTO or PGO. Use the [production comparison](PERFORMANCE-PARALLEL.md#does-this-help-the-intel-minute) for the current speed.

| Across 278 checks | A mean | B mean | Paired change, 95% CI |
| --- | ---: | ---: | ---: |
| Elapsed seconds | 182.01 | 179.03 | −1.63% [−7.44%, +4.54%] |
| Child CPU seconds | 1,268.54 | 1,260.86 | −0.61% [−3.46%, +2.33%] |
| Retired user instructions, billions | 2,128.15 | 2,107.20 | −0.985% [−0.986%, −0.983%] |
| User L2 fills, billions | 59.85 | 60.88 | +1.73% [−0.30%, +3.80%] |
| Sampled peak RSS, GiB | 10.14 | 9.90 | −2.35% [−29.07%, +34.45%] |
| Sampled median RSS, GiB | 6.59 | 6.50 | −1.39% [−5.06%, +2.42%] |

Intervals use Student's t on the two log ratios. The 100 ms process sampler itself used 29.71 CPU-seconds per run on average, outside the child counts. A 0.63 s Proofiler test overlapped the second A run. The wall-time estimate cannot settle a small gain.

**Test the depth limit directly.** Give [a delayed identity application](../../src/check/environment/kernel/eval.rs) zero through five remaining frames. Each observation starts with a fresh graph. After a refusal check that the depth is restored and retry. Core observation stops before unfolding a definition. Full observation can also unfold definitions.

| First success in remaining frames | Core | Full |
| --- | ---: | ---: |
| Original | 2 | 2 |
| Timed reducer | 3 | 4 |
| Force before entering the reducer | 2 | 2 |

The repaired ordering passed this diagnostic. The table of times describes the original prototype. Keep the depth test. The experiment gives no timing estimate for the repair.

### What else moved the cost?

[Local runs](evidence/architecture-heads-local.csv) used the same compiler settings in two reversed pairs on each of Init and Std. Each alternative ran separately against the same parent. The columns give percentage changes in retired user instructions with paired 95% intervals. A different number of instructions can reflect different sharing, table sizes, retention decisions or failed attempts.

| Change | Init | Std |
| --- | ---: | ---: |
| Reuse intermediate heads and classify constants (`reducer`) | −1.26 [−1.27, −1.25] | −1.02 [−1.05, −1.00] |
| Keep classification and the comparison guard alone (`classification`) | −0.63 [−0.64, −0.61] | −0.63 [−0.64, −0.62] |
| Compare two deferred type views (`deferred`) | +1.81 [+1.81, +1.81] | +1.40 [+1.38, +1.42] |
| Check a candidate result ID during inference (`candidate`) | −1.52 [−1.52, −1.52] | −1.13 [−1.15, −1.11] |
| Compile short applications on first use (`selectors`) | +0.635 [+0.580, +0.691] | +0.509 [+0.506, +0.512] |
| Pass the original operand views to the evaluator (`views`) | +2.23 [+2.19, +2.28] | +2.15 [+2.14, +2.15] |
| Store common evaluation keys inline (`compact`) | +2.61 [+2.60, +2.62] | +2.15 [+2.13, +2.16] |
| Intern entire short neutral applications (`spine`) | −0.59 [−0.60, −0.57] | −0.51 [−0.52, −0.50] |
| Use only the exact checked cache for nested calls (`checked`) | −2.03 [−2.04, −2.02] | −0.98 [−1.02, −0.94] |
| Also produce and pass used neutral arguments (`carry`) | −0.07 [−0.07, −0.06] | +0.84 [+0.83, +0.85] |
| Try the source slot before mixing in bindings (`source`) | +0.89 [+0.84, +0.93] | +0.98 [+0.97, +0.98] |
| Reuse the borrowed source row in checking and inference (`borrowed`) | −1.351 [−1.369, −1.333] | −1.144 [−1.150, −1.137] |

Several tradeoffs explain why these are still experiments.

* Carrying the consumer's type into the producer (`candidate`) permits reuse only after independently deriving the same head, universes, prefix and every argument ID. Init instructions fell, yet L2 fills rose 4.25% [3.15%, 5.36%] and elapsed time rose 4.83% [2.77%, 6.93%].
* The compact table used 16-byte slots in one array with a separate append-only store for long keys. It kept the original bucket sequence. Two 24-bit IDs and 15 remaining bits for instance and tag fit the short form. This reduced the Std managed peak from 3.39 to 3.30 GB. Its L2 fills changed −0.27% [−3.27%, +2.82%].
* Exact interning of short applications (`spine`) let a call in two steps find a call made in one. It checked the entire ordered argument sequence under the same head and levels, without crossing projections. On Std the managed peak rose 0.70% and branch misses rose 2.80% [2.55%, 3.05%].
* Using the source ordinal as the first probe (`source`) kept exact keys and charges. On collisions it used a mixed offset and an odd stride through the same array. Std L2 fills increased 17.86% [13.88%, 21.99%]. Avoiding a hash on the first probe can still mean more memory traffic.

### Did syntax reuse survive the production build?

Rebuild the control and the borrowed-row change with native O3, one codegen unit, synthetic PGO and fat LTO. The [four local pairs](evidence/architecture-heads-local.csv) labeled `borrowed-pgo` used AB, BA, BA, AB order. Reports including work and managed peaks agreed. Instruction savings shrank to 0.451% [0.448%, 0.455%] on Init and 0.384% [0.379%, 0.390%] on Std. The 95% intervals for elapsed time span zero on both inputs. On Std the change was +1.56% [−2.81%, +6.14%] and L2 fills rose 1.82% [0.59%, 3.06%]. Keep the current evaluator. Reusing one row leaves the costs of constructing values, maintaining bindings and comparing results in place.

## Could the evaluator keep its bindings in two stacks?

A proof worker repeatedly extends one environment while reading a different one. For example, a Pi type supplies the expected domain, but the argument lives in the caller's environment. After checking the argument the worker extends the Pi environment and goes on to the next domain. A single mutable stack can spend more work switching between the two paths than checking them.

[Baker's shallow binding](https://www.plover.com/~mjd/misc/hbaker-archive/ShallowBinding.html) suggests measuring how far an active view of the bindings would have to move. Keep the persistent parent links for suspended work. On a read, move the view to the requested environment. On an extension, move to the parent and finish on the resulting child. Charge one extra write for that extension even if the child already exists. An upward step removes a binding and a downward step restores one. With two views, pick the nearer by distance through the lowest common ancestor. Replace the less recently used view on a tie. No information about the next request enters either choice.

### Measure movement before replacing the stack

Use a separate depth and jump link per environment. Each jump merges two equal-length spans below the new edge if possible. Compare the resulting distances with explicit walks on generated branching trees, including paths 131,072 edges deep. Keep the links with a retained graph but restart the cursors at its root. Count operations after the work check in thread-local storage. The observer [recorded all 278 fresh checks](evidence/binding-motion.csv) at `ca94eea` and reproduced every outcome and both resource charges. Its side storage is outside those charges. Two additional observations each on Init and Std reproduced the counts. The worker totals, including 8,875,425 reads stopped at the work check, agree with an [independent earlier observer](evidence/architecture-slot-workers.csv). Denied requests do not move either cursor.

| Worker requests | Count | One cursor, edges per request | Two cursors, edges per request |
| --- | ---: | ---: | ---: |
| Read | 1,046,889,726 | 4.23 | 0.96 |
| Extend | 693,218,020 | 9.10 | 3.37 |
| Both, in execution order | 1,740,107,746 | 6.17 | 1.92 |
| Replay reads alone | 1,046,889,726 | 4.98 | 1.99 |

These are counts of hypothetical switches, excluding the extension write. The first two rows partition the third. The last row ignores all extensions and leaves the cursors where the previous read left them. The CSV separates reads of the top, indices 1–63 and deeper indices, and typed and untyped extensions. Use `one_up + one_down` and `two_up + two_down` for distance. The `all` rows include the per-file rows. The `mixed` columns count switches between reading and extending. The `tail64` columns select movements of at least 64 edges regardless of the variable index. Counts of attempts and denials appear only on the top row.

**Moving less often still leaves billions of operations.** With two cursors, extensions cause 70.0% of the movement. Including their writes gives 4.033 billion steps, compared with 11.426 billion for one cursor. At an illustrative additional 5 ns of CPU per step, those would cost 20.16 and 57.13 CPU-seconds. The [5× evaluator scenarios](evidence/architecture-callback-schedule.csv) allow 42.56–44.16 CPU-seconds after reserving 64 for idle capacity. Select `bridge`, both callbacks, factor five and zero added cost. Even the two-cursor design would have only 10.55–10.95 ns per step if it spent the entire margin here. These are sensitivities. They assume the evaluator already achieves 5× before any additional movement. Selection, restoration, cache traffic and changes in the number of requests all need measurement.

### Test what the new representation could replace

A worker could also keep the type and the value of each expression side by side. A [direct directory](evidence/reader-directory.csv) used the high 16 bits and two successive bytes of the original source ID. An occupied field with a different scope still required an exact lookup in the old table. Let N be occupied source rows and D be rows publishing both fields. With a 32-byte pair and 20-byte separate entries, even a free directory would require D/N above 60% to save payload. The observed fractions were 47.11% and 47.34% on Init and Std. Compute D as `e_after_t + t_after_e`. Of those pairs 97.76% and 97.58% published a type first. That suggested passing the argument row from checking to evaluation. Using the source ID alone would lose binding and universe identity.

[Paired observations](evidence/reader-screens.csv) use two pairs in opposite orders per export, native O2 with 24 code generation units, automatic proof teams, mimalloc and both graph features, without LTO or PGO. Compare with the current checker built the same way. Both coordinator variants and their control also record one timestamp before frozen verification. Keep their results separate. Intervals are paired 95% Student intervals on log ratios. Each checker produced the reference outcome and report apart from the separately recorded build, work and storage fields.

| Experiment | Init user instructions, change in % [95% CI] | Std user instructions, change in % [95% CI] |
| --- | ---: | ---: |
| Direct directory for types and values | +1.48 [+1.46, +1.49] | +0.71 [+0.66, +0.77] |
| Reuse a 64-byte application plan between evaluation and inference | +1.02 [+1.00, +1.04] | +0.98 [+0.98, +0.98] |
| Pass the argument row through checking and delayed evaluation | −1.54 [−1.55, −1.52] | −1.26 [−1.27, −1.24] |
| Split at a shared function prefix | +0.61 [+0.61, +0.62] | +0.60 [+0.57, +0.63] |
| Reuse completed reductions during substitution | +1.24 [+1.24, +1.25] | +1.59 [+1.59, +1.59] |
| Advance two binding stacks on reads and extensions | +2.85 [+2.85, +2.86] | +2.63 [+2.63, +2.63] |
| Update the stacks only on reads | +2.23 [+2.22, +2.24] | +2.02 [+2.02, +2.03] |
| Compile operand classification into two tables and combine shallow depths directly | −0.75 [−0.76, −0.73] | −0.64 [−0.65, −0.63] |
| Intern exact 128-bit universe support sets | −0.17 [−0.19, −0.16] | −0.15 [−0.16, −0.14] |

The two stack experiments test a cheaper approximation. Use two circular arrays of 64 environment IDs and keep the exact parent chain as the authority. Reuse a view on an exact match and replace the older view on a miss. Fill positions lazily by following the real parents. Read index zero directly and preserve the long jump for indices beyond the window. Clear both views on restoring a graph. These implementations keep interning and the full evaluation path. They test the cost of adding movable views, while the movement counts above describe a potential replacement with an exact distance calculation.

Checking the circular views against explicit ancestor walks passed on 65,535 extensions and 262,140 reads. The read-only variant still took 2.23% more instructions on Init and 2.02% more on Std. Wall time changed by +2.97% [−15.36%, +25.26%] and +0.73% [−34.77%, +55.54%]. The timing data leave the sign open. Keep the two views as an option for a machine that can **remove** interning and repeated environment construction on its common path. Adding a cache in front of the existing one did not demonstrate that saving.

A different experiment used a [shared application prefix](https://github.com/tani/Lean.jl/blob/3b04e6eb00129ae84e9868561b979ae11b3081d8/src/infer.jl#L153-L180) as the unit of inference. Count incoming function edges in two spare header bits and split only at a repeated bounded neutral prefix. Neither these bits nor an already available weak head establish a typing result. Substituting completed reductions reduced charged work by 5.78% and 3.20% but raised retired instructions on both inputs. Charged work misses the cost of reading more metadata.

### Could an earlier reader finish pay for the difference?

[Timing the isolated Mathlib reader](evidence/reader-gate.csv) through stream cleanup gave 22.478 → 21.309 s for the wider universe sets. The change was −5.21% [−12.46%, +2.65%]. At that point charged work fell by 1.826% and managed peak increased by 512 KiB in both pairs. The support set is accepted only after an exact match. A collision or a name outside its range uses the original walk.

Stop each private process after the marker. The marker precedes frozen proof verification and can even precede an error. These four observations have **no Mathlib verdict**, and the time through process termination in the CSV includes an additional 7.8–8.5 ms. This isolates one stage. Concurrent starts and the time needed to verify every job still determine the deadline.

## Can we compare a type before reducing it?

**Yes, when its head cannot change.** On the full Intel suite, [direct comparison in `05b7a34`](https://github.com/SaveTheRbtz/kefir/blob/05b7a346d3ebbe73789c4904ba63906504d62240/src/check/environment/kernel/defeq.rs#L133) saved 5.50 billion instructions per pass. Wall time fell by 1.09 seconds, with a paired 95% interval from 3.54 seconds faster to 1.36 seconds slower.

We withdrew the change in `472c618`. In [two reversed Zen 3 pairs](README.md#paired-branch-measurements), compact GRH took 23.17 s with the parent and 39.82 s with the shortcut. Restoring the parent saved 41.82% [38.11%, 45.30%] of the time and 8.99% [8.68%, 9.29%] of the instructions. Both builds accepted the same 204,583 declarations. One pair on full GRH gave 1,869.39 s and 1,872.94 s respectively, with no interval.

Distinct local variables denote distinct type heads. For a constant, first exclude recursion, quotient and unfolding rules. A fully applied inductive family denotes a type even when it occurs as an argument. In all three cases the ordinary comparison still checks the universe levels and arguments. It has to distinguish different propositions and identify interchangeable proofs of the same proposition.

### Which judgments account for the saving?

In each [control](evidence/rigid-controls.csv), generate 4,096 theorems that check a proof of `F x` against `F y`. For a local family, bind the proof as a hypothesis. For a global family, use a separate axiom for the hypothesis. Declare two proofs `x y : A` of a proposition and take `F : A → Prop`. Binding F locally reduced instructions by 0.639% [0.6388%, 0.6393%]. Declaring F as an axiom saved 0.595% [0.5948%, 0.5953%]. For a negative control, use distinct terms of an arbitrary type and define `F := fun _ => P` for a fixed proposition P. Conversion must unfold F to erase the distinct arguments. Instructions changed by +0.0072% [+0.0070%, +0.0075%].

Compare A (`17db52a`) and B (`05b7a34`) in AB, BA, BA, AB order. Use native O3, synthetic PGO, fat LTO and the same allocator on eight logical CPUs. For [Init and Std](evidence/rigid-local.csv), sum costs and take the larger peak within each block. On [Arena](evidence/rigid-arena.csv), time all 278 fresh checks together and sample aggregate RSS every 100 ms. Means show 95% intervals. Percentage changes use paired log ratios. The hardware events ran for the entire counting window.

| Metric | Init + Std, A → B | Local Δ % [95% CI] | Arena, A → B | Arena Δ % [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Wall (s) | 9.37 ± 0.28 → 9.59 ± 0.61 | +2.26 [−4.16, +9.11] | 135.07 ± 5.08 → 133.98 ± 4.36 | −0.80 [−2.60, +1.03] |
| CPU (s) | 48.66 ± 0.90 → 48.59 ± 0.76 | −0.15 [−2.62, +2.38] | 954.93 ± 5.35 → 952.97 ± 4.93 | −0.21 [−0.62, +0.21] |
| Instructions (G) | 83.372 ± 0.002 → 82.893 ± 0.001 | −0.574 [−0.575, −0.572] | 1494.084 ± 0.004 → 1488.586 ± 0.010 | −0.368 [−0.369, −0.367] |
| L2 fills (G) | 2.818 ± 0.014 → 2.754 ± 0.035 | −2.30 [−3.65, −0.92] | 52.663 ± 0.481 → 51.691 ± 0.395 | −1.84 [−2.86, −0.82] |
| Branch misses (G) | 0.685 ± 0.001 → 0.687 ± 0.002 | +0.23 [−0.08, +0.55] | 11.564 ± 0.025 → 11.565 ± 0.011 | +0.01 [−0.23, +0.26] |
| Peak RSS (GiB) | 2.578 ± 0.068 → 2.574 ± 0.039 | −0.15 [−2.80, +2.58] | 8.685 ± 0.485 → 8.733 ± 0.208 | +0.59 [−3.00, +4.31] |

All eight passes matched 162 accepts and 116 rejections. [Charges](evidence/rigid-charges.csv) repeated exactly within each build. Of 158 changes in charged work, seven were increases. Fifteen managed peaks changed, with the largest increase on con-leche (36.5 MiB). The [individual resident measurements](evidence/rigid-resident.csv) can move differently from the [sum at the busiest sample](evidence/rigid-peaks.csv). For example, the median for Init rose 9.43% [5.85%, 13.14%] while its managed peak fell 13.1 MiB. Suite median RSS changed by +2.61% [−1.79%, +7.20%]. Host memory controller traffic changed by −0.19% [−3.38%, +3.11%].

[Instructions by export](evidence/rigid-exports.csv) fell 0.275% [0.273%, 0.276%] on Mathlib and 0.350% [0.348%, 0.351%] on CSLib. The 1.09 s average wall difference includes 0.58 s [−1.69, +2.85] less competing CPU time divided by eight. On [Zen 3](evidence/rigid-zen.csv), four paired blocks gave wall changes of −0.36% [−1.61%, +0.92%] on Arena and −0.86% [−3.50%, +1.84%] on Navier–Stokes. The evidence supports less work on Intel. None of those three timing intervals resolves a speedup.

### Where can the next change remove work?

In [two reversed screening pairs](evidence/rigid-pilots.csv) on Init and Std at native O2, storing reusable application operands increased instructions by 0.398% [0.391%, 0.406%]. [Separate counters](evidence/rigid-observers.csv) found 5.43 million hits in 19.09 million probes. Delaying record creation still cost 0.186% [0.167%, 0.204%]. On ordinary 3–8 argument calls to bare constants, workers read 7.63 million of 8.74 million newly stored argument lists. The remaining 13% is an upper bound on wholly unused lists because the counter excludes length and raw equality probes. Combining suspended evaluation with forcing saved 0.269% [0.260%, 0.279%] of instructions. A sparse reduction table added 0.384% [0.371%, 0.397%]. These screens cover the measured binaries only.

A separate Proofiler capture took 132.62 s. Across [four physical cores](evidence/rigid-cores.csv), checker use summed across both siblings ranged from 88.39% to 90.92%. Of about 59.89 CPU-seconds with too few runnable checker threads, [38.32 came before the first proof worker](evidence/rigid-phases.csv). During the Mathlib team’s lifetime only 0.97 CPU-seconds fell into that category. The exit timestamp uncertainty was below 0.004 CPU-seconds. This is one trace, so it has no repetition interval.

Closing the startup gap alone would free at most 4.79 s at the observed service cost. The union of stacks under `source_miss`, `infer_inner` and `defeq_with` accounts for 101.83 s of work divided by eight. With 17.50 s of other work and 13.28 s of lost capacity unchanged, that union needs a 3.49× improvement to reach 60 s. Test a different way of producing and reusing whole judgments alongside earlier dispatch.

### How can a cheaper proof make later proofs cost more?

Kefir uses steps both to limit work and to decide what to keep. A cheaper proof can fall below the [4,096 steps needed to save the first evaluation graph](../../src/check/environment/kernel.rs) or the [1,024 steps needed to save a check under local binders](../../src/check/environment/kernel/source_judgments.rs). Subsequent proofs may then repeat the same work.

Generate a theorem with a balanced tree of applications. Follow it with theorems that use the same operands with different global combiners, or the same left subtree under three local binders with a new right child. Both force comparisons of `F x` with `F y`, where `x` and `y` prove the same proposition. Use `--reject` to give them an arbitrary type instead. Both builds must reject that input.

```sh
python3 scripts/bench/retention_controls.py global 314 global.ndjson --repeats 64
python3 scripts/bench/retention_controls.py local 64 local.ndjson --repeats 256
IN=global.ndjson ./kefir --axiom-policy=allow-all-declared-axioms
IN=local.ndjson ./kefir --axiom-policy=allow-all-declared-axioms
```

Compare the [two optimized builds](evidence/retention-builds.json) in AB then BA order. A used the parent, B the shortcut. Both include the same test-only addition. The [18 inputs](evidence/retention-pairs.csv) reproduced their decisions, charged work and peak managed bytes exactly on both passes. Work is the checker’s deterministic count. The percentages below measure neither CPU instructions nor elapsed time.

| Tree | Later proofs | Width below | Width crossing the threshold | Width above |
| --- | ---: | ---: | ---: | ---: |
| Global | 64 | 313, −0.40% | **314, +6.42%** | 341, −0.01% |
| Local | 256 | 63, −1.69% | **64, +18.51%** | 68, −0.04% |

**Which decision changed?** Run a separate [diagnostic](evidence/retention-decisions.csv) with three later proofs. Restoring the two calls to `whnf_core` reproduced A's charges on all eight widths. Restoring their cache writes alone reproduced B's charges. For these local heads and axioms each missed call would record the head itself and cost one step. Count these skipped steps separately and let exactly one retention decision see them. Leave all resource charges unchanged by the counter itself.

| Tree | First proof, A → B | Each later proof, A → B | Count skipped steps for graph only | Count them for open judgments only |
| --- | ---: | ---: | ---: | ---: |
| Global 314 | 4,097 → 3,782 | 1,023 → 3,086 | **1,023** | 3,086 |
| Local 64 | 2,117 → 1,988 | 89 → 1,043 | 1,043 | **87** |

The global case loses the entire graph. The local case loses one reusable check inside the proof, which fell from 1,035 to 970 steps. Only the matching intervention fixes each case. This identifies two causes on synthetic proofs. To attribute a real regression, locate the first changed decision in that proof and check whether restoring it eliminates the extra work.

### Did the restoration reproduce the earlier Intel measurements?

Run the same [two binaries](evidence/retention-builds.json) used for the small proofs on [Init and Std](evidence/retention-local.csv) and [all 278 Arena exports](evidence/retention-arena.csv). Here the direction is **shortcut B → restored A**. Both binaries have the regression test, synthetic PGO and fat LTO. The local order was BA, AB, AB, BA. Two more full pairs ran BA, AB. Every run matched the expected verdicts and reproduced the [original differences in work and managed memory](evidence/rigid-charges.csv) exactly.

| Intel | Seconds, B → A | Time change [95% CI] | Instructions change [95% CI] | Peak RSS change [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Init + Std | 10.47 → 10.44 | −0.28% [−3.97%, +3.54%] | +0.575% [+0.572%, +0.578%] | −0.43% [−4.00%, +3.27%] |
| Arena | 138.41 → 145.13 | +4.85% [−7.63%, +19.02%] | +0.369% [+0.358%, +0.380%] | −0.71% [−6.46%, +5.40%] |

The instruction cost reproduced. The timing estimate remains imprecise. During the restored runs other processes used 42.25 more CPU-seconds [36.31, 48.18] per Arena pass. Total memory-controller traffic rose 4.09% [1.60%, 6.63%] across the host. Neither measurement isolates the checker’s memory traffic or tells us how quickly it would run alone.

## Can the checker reuse both heads after the first comparison?

**The checker saved 25.726 ± 0.010 billion instructions per Arena pass.**
The 95% intervals for wall time, CPU time and peak RSS still include zero
change. All four builds below checked the same 278 exports.

* **A** uses the production code at `97ba25c`, built before two additions
  to its tests.
* **B** reuses the classification of two forced operands after the first
  comparison is inconclusive. The current metadata must exclude a recursor,
  quotient and any applicable natural reduction. The two visits to the weak
  head cache still occur in order with the same step charges.
* **C** (`163f9d0`) checks short lists of simple universe arguments in a
  four-word array. Composite parameterized levels use the original traversal.
* **D** (`ff19e6a`) combines B and C.

[Four blocks per workload](evidence/head-reuse.csv) on the i5-10210U used
native O3, synthetic PGO, fat LTO, one codegen unit, mimalloc and automatic
workers. Init and Std each ran in order ACDB, BDCA, CBAD, DABC.
For the pair, sum the costs within each block and take the higher peak.
Arena ran in order BACD, DCAB, DCAB, BACD. Each of the 16 fresh passes returned
162 accepts and 116 rejects. Percent changes use paired log ratios with
95% Student intervals. The peak is sampled RSS across processes at 100 ms
intervals. Memory controller traffic includes all processes. Each
comparison uses the two specified builds within the same block.

| Arena | Wall time (%) | Instructions (%) | CPU time (%) | Peak RSS (%) |
| --- | ---: | ---: | ---: | ---: |
| A → B | +2.12 [-2.18, +6.61] | -1.382 [-1.383, -1.381] | -0.31 [-2.38, +1.80] | +2.39 [-0.39, +5.25] |
| A → C | +1.20 [-2.92, +5.49] | -0.399 [-0.400, -0.398] | -0.28 [-1.22, +0.67] | -1.22 [-4.76, +2.45] |
| B → D | -2.76 [-7.79, +2.54] | -0.369 [-0.370, -0.367] | -0.80 [-1.96, +0.37] | -2.08 [-5.77, +1.75] |
| C → D | -1.88 [-7.45, +4.03] | -1.352 [-1.353, -1.352] | -0.84 [-2.44, +0.78] | +1.49 [-2.70, +5.87] |
| A → D | -0.70 [-6.88, +5.89] | -1.746 [-1.746, -1.745] | -1.12 [-2.95, +0.75] | +0.26 [-1.45, +1.99] |

On Init plus Std, D reduced instructions by 1.722% [1.719, 1.726] relative
to A. Wall time changed by −0.41% [−1.43, +0.62]. On Arena the means were
128.11 ± 2.59 s for A and 127.28 ± 7.91 s for D. During the same runs,
other processes used 38.24 ± 6.13 and 44.86 ± 49.94 CPU-seconds.
Keep all four pairs. The standalone B increased L2 fills by 1.99%
[0.58, 3.42]. For D the change from A was −0.16% [−1.15, +0.84].

The three largest exports by instruction count on A explain most of the
saving. The table also includes a counterexample among the smaller files.
Changes are paired means ± 95% Student intervals in billions of instructions.

| Arena export | A | D minus A |
| --- | ---: | ---: |
| Mathlib | 734.691 ± 0.008 | −13.167 ± 0.004 |
| CSLib | 246.967 ± 0.003 | −4.147 ± 0.008 |
| `navier-stokes-euler` | 167.756 ± 0.002 | −4.204 ± 0.004 |
| `perf/magma-list-pair-n21` | 13.0310 ± 0.0016 | +0.0110 ± 0.0014 |

In separate [Proofiler](README.md#proof-timelines) recordings of A and D,
too few running or ready threads accounted for 66.5 and 66.4 unused CPU-seconds.
The period before the first proof worker accounted for 35.6 and
38.5 of those seconds. Both recordings include a stretch with only
the Mathlib and CSLib checkers running. These are single traces.
The combined image used 920.0 CPU-seconds in its capture. A minute
on the eight logical CPUs allows at most 480.

## Can the graph itself carry the argument check?

**Checking on the graph cost more than checking the original application.**
Two prototypes moved type inference onto the evaluator’s existing value and
spine arrays. A third compared the producer’s result with the consumer’s
domain while both were still source expressions.

The design follows the distinction between [building a call](https://github.com/Goldbach-Proofs/leck/blob/091210930832fdd5ee3df20ffb74b290037abb38/kernel/src/check.rs#L771-L924)
and [checking the complete call](https://github.com/Goldbach-Proofs/leck/blob/091210930832fdd5ee3df20ffb74b290037abb38/kernel/src/check/infer.rs#L196-L291)
in Leck. Only a restricted set of values can stand in for syntax. If a
function discards its argument during reduction, the result loses the
evidence needed to check that argument.

In the `graph` panel of the [Intel measurements](evidence/argument-graphs.csv),
A uses `ff19e6a`. B starts at a checked application inference miss. C
starts on an argument before the checked-argument cache. Both use the
existing bounded neutral application summary at instance zero. Check the
original constant occurrence before interning it. A bound variable can
represent itself only if it is a bare local with the exact declared type.
Keep every other operand in a fresh suspension until that occurrence
checks. Walk the resulting spine, checking each argument before extending
the environment with its ID. A separate 256-slot table holds only
completed intrinsic types for these graph nodes.

D checks the original operands and compares source expressions for shared
as well as private calls. A successful comparison licenses that check.
It cannot replace an inferred type with the expected type.

| Init + Std | Elapsed Δ (%) | Instructions Δ (%) | Peak RSS Δ (%) |
| --- | ---: | ---: | ---: |
| B · Inference misses | +22.61 [+13.44, +32.52] | +24.38 [+24.38, +24.38] | +31.63 [+27.92, +35.45] |
| C · Before argument lookup | +49.51 [+33.74, +67.13] | +74.48 [+74.48, +74.49] | +44.90 [+38.94, +51.11] |
| D · Source comparison | +3.50 [-3.20, +10.66] | +2.67 [+2.67, +2.67] | +0.36 [-1.33, +2.08] |

All three prototypes matched 2,044 generated outcomes, including declines.
Additional tests reused a value with a different annotation and put a bad
argument under a function that ignores it. D saved 3.23% [3.22, 3.25] of
instructions on `perf/grind-field-kernel-cancel` alone.

### Did the argument cache explain the cost?

In the `miss` panel, E builds the graph only after the existing
checked-argument cache misses. F also checks for a cached intrinsic type
and publishes the inferred type after the graph walk. G limits E to
arguments with a private caller and no potential bound head. Each version uses the
control from its own panel. The two panels ran separately.

| Init | Elapsed Δ (%) | Instructions Δ (%) | Peak RSS Δ (%) |
| --- | ---: | ---: | ---: |
| E · After argument lookup | +37.08 [+22.05, +53.97] | +44.28 [+44.28, +44.29] | +21.27 [+16.38, +26.37] |
| F · Also reuse intrinsic types | +27.06 [+20.02, +34.50] | +33.16 [+33.15, +33.16] | +15.37 [+11.89, +18.97] |
| G · Private caller | +18.13 [+6.20, +31.41] | +25.53 [+25.52, +25.53] | +13.91 [+10.07, +17.88] |

B through D in the second panel tested a separate first-use filter. A
bit selected by the exact key’s hash can defer admission once. A set bit
always takes the usual verified lookup. Double the bit array with the
directory and copy the old marks to both halves. B covers non-strict
ready arguments using a binding digest. C extends B to smaller open
keys. D includes strict calls with the neutral syntax hint. All three
increased instructions on Init and the field proof.

Use native O2, 24 codegen units, both graph features, automatic workers
and mimalloc on the i5-10210U. These are screening builds. For each pair
of workloads sum the costs and take the higher process peak. Percentages
use four paired log ratios and 95% Student intervals. Each panel has one
compiled image per option and records its own order. These intervals
cover repeated executions of those images only.
