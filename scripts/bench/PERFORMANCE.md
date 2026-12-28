# Performance engineering for Kefir

Kefir's target is **under 10 seconds from starting fresh checks of all [514 current Arena exports](README.md#current-arena-suite) on eight Intel logical CPUs until the last verified report**. Every acceptance and rejection counts. Compilers, library-independent tables and synthetic training profiles may be prepared in advance. Work that depends on a measured export belongs inside the check. The original GRH and Navier–Stokes exports on Windows Zen 3 test whether an explanation travels to other proofs and another machine.

Keep the previous 278-export series separate. Changing export formats changes the inputs, the checks performed and the expected outcomes. Compare revisions only on a common corpus.

## What evidence supports a speedup?

Use cheap instruction comparisons to choose experiments. A change can earn
its place on fewer instructions alone. Describe it as an instruction saving
until a [production timing comparison](README.md#confirm-production-wall-time)
establishes the elapsed effect.

| When | Required measurement | What to report |
|---|---|---|
| First full check of each active benchmarking day and before a wall-time claim | Launch the release checker directly for all 514 exports. Keep perf, Proofiler, memory sampling and internal counters in separate replays. | Measured revision, elapsed time through the last checked report, CPU service, host load and all verdicts. A single run has no interval. |
| Once per active week and after a scheduling or concurrency change | Run the same pair on a quiet host and with a specified CPU competitor. Reverse which condition runs first in the next block. | Separate idle and contention results. Keep unplanned background activity in its own series. Preserve every excluded block and the reason. |
| Once per active week, on compiler or training changes and before claiming a gain survives rebuilding | Rebuild and retrain both arms independently for each block. Reuse that block's images across the two load conditions. | Input, profile and executable hashes, build count, repeats per build, and separate 95% intervals for fixed binaries and for independently retrained pairs. |

Freeze the revisions, build count, number of pairs, order, load bounds
and decision threshold before timing. Use the weekly comparison to cover
the daily check too. A busy host can still supply a shared-host baseline.
Leave the quiet result pending until a complete block qualifies. Never
subtract competing CPU time from the measured wall clock.

**Why keep the clocks separate?** In 32 distinct Intel Arena runs for
[binder comparison](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/evidence/binders318-blocks.csv),
[binding lookup](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/evidence/links389-blocks.csv) and
[body sharing](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/evidence/bodies403-blocks.csv), dividing `other_s` by
`wall_s` on each `arena` row gave 0.251 to 5.639 other busy CPUs.
Every run exceeded the new 0.2 CPU allowance. These are useful measurements
of instructions under load. They cannot establish idle production time.

For each load condition, average the repeated times of each executable
within a build pair. Compare those two means, then calculate the paired
interval across independent rebuilds. Four repeats of one image pair give
one observation at this level. Report how often profiles and executables
were byte-identical. The interval includes run noise and host drift as
well as build variation. It cannot attribute that variation to PGO alone.
[Kalibera and Jones on levels of repetition](https://kar.kent.ac.uk/33611/45/p63-kaliber.pdf#page=10)

Use the **idle** result for the ten-second target. Check the upper 95%
limit on the candidate mean against ten seconds. For a speedup, compare
the paired interval against the agreed minimum saving. Report a reversal
under contention even if the idle result is decisive. An interval that
allows both worthwhile improvement and regression leaves timing unresolved.

## Choose the next experiment

**Start with the last result to finish and the total work left to do.**
In the [review of 566 runs](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#how-did-each-decision-fare),
reuse and layout took nearly eight of the 19 hours of full checks. The
[integrated evaluator](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#did-the-four-changes-work-together)
was the only comparison to clearly close a tenth of both the elapsed
and CPU gaps. Give the first full check to an implementation that can
change the whole path. Use smaller experiments to explain the outcome.

### 1. Set a budget for the change

Take a fresh control and a separate [Proofiler recording](README.md#proof-timelines).
Track [Arena virtual time](README.md#arena-virtual-time-and-elapsed-time)
for mathlib and the full suite alongside elapsed time. Virtual seconds
measure instruction volume. Memory stalls can cost real time without
adding instructions. Use the following two constraints for the deadline.

* **Total work.** Divide checker CPU time by the available logical CPUs.
  Eight logical CPUs can supply 80 CPU-seconds in ten seconds. Include
  failed attempts and ordinary retries. Count each sample once even
  when several candidate functions appear on its stack.
* **Late work.** At each release, take its timestamp and add the CPU
  time of work that could only start then or later, divided by eight.
  Check all files that could finish last, including background work.
  Use [`budget --waves`](https://github.com/SaveTheRbtz/kefir-proofiler/tree/c7b77302b0d1a11e7e332eb4332463cddc4632e8#could-faster-workers-meet-a-deadline)
  for a streaming reader. In [one trace](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#did-an-earlier-start-make-the-last-result-available-sooner)
  the first team started at 7.72 s. The last had to wait until 71.44 s.

Take the **maximum** of these time bounds. They cover overlapping work.
A change can move the releases and the cost per operation. Remeasure
both after integration. Use [`variation.py --target`](README.md#timing-variation)
to test the share of the gap the project is meant to close. An interval
spanning zero can still [exclude a gain of the required size](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#was-the-gain-large-enough).
Keep inexpensive improvements and redirect the main effort when that
happens.

### 2. Choose one decision and a competing explanation

Describe the change along the [nine independent decisions](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#separate-the-decisions-before-changing-the-code).
They help design controls. Their effects can interact.

| Decision | What to vary | What to hold fixed or check |
| --- | --- | --- |
| Demand | Which intermediate values get constructed | Check all premises, including [discarded arguments](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#how-much-of-an-earlier-application-can-we-trust). Follow requests through the last consumer. |
| Identity | Which inputs denote the same object | Keep placement fixed and vary equality. Check [displaced matches](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#what-did-the-new-matches-displace) and hash collisions. |
| Reuse | Which established result a hit can supply | Run the probe with normal construction, then allow the shortcut. Count [all requests and allocations](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#did-avoiding-a-value-avoid-the-work) per proof. |
| Retention | How long a graph or entry remains available | Replay [the original discard decisions](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#did-the-smaller-table-cause-the-higher-peak). Count inherited bytes separately from new allocations. |
| Recovery | Which work survives an interrupted attempt | Keep the same obligation, limits and order. Include [replay cost](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#did-fewer-fallbacks-save-work) and check [live charges at the retry](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#can-a-correct-report-hide-a-lifetime-bug). |
| Layout | Where keys, values and edges live | Preserve capacity, keys and access order when possible. Measure service per visit and memory traffic. |
| Primitive | How to execute one operation | Compare scalar and vector operations on the same layout, then price the layout against the original. |
| Code generation | Compiler, flags or profile | Match source, features, proof and charges. Inspect [both callers and callees](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#did-inlining-explain-the-reversal). |
| Scheduling | When and where jobs run | Use the same partition with and without a barrier. Measure reader wait, release times, work lost to repartitioning and last exit. |

Before coding, write what each explanation predicts for the affected
operation, CPU time, peak memory and finish. Choose the observation on
which the explanations disagree. If two edits affect the same work,
test the original, each edit alone and both together. [Estimate the
interaction inside each block](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#do-independent-choices-save-independent-amounts-of-work).

### 3. Spend the next machine minute where it can change the decision

* **Find prior attempts.** Search by operation and inspect the actual
  control. State what has changed since an earlier failure. A new proof
  family, graph lifetime or build can change the result.
* **Make the first comparison cheap.** Use the quick build to test
  correctness and find the first changed request. Give copied Rust trees
  separate Cargo targets or rebuild the local crate. Verify the test
  executable came from the right tree. For compiled reductions, include
  partial and excess arguments, new bindings, interrupted publication
  and retries. Count total misses and allocations alongside activations.
  [Skipping 7.5 million calls added 14.1 million probes](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#does-bypassing-the-structural-index-save-lookups).
* **Separate the build from the proof.** Change the recipe on one fixed
  input. Then freeze both optimized images and change the proof. Include
  one that crosses the relevant memory or scheduling boundary. A [gain
  on Std and CSLib](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#which-changes-survived-the-larger-proofs)
  reversed on the remaining 276 exports.
* **Give the full pair priority.** Overlap design, review and analysis
  with timed runs. Schedule builds, tracing and CPU-intensive analysis
  outside the reserved measurement slot. Keep a whole block together.
  Use [saved controls](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#which-measurements-can-we-reuse)
  for early instruction estimates and live pairs for timing. Track
  compilation, queueing and measurement time separately.

### 4. Separate discovery from confirmation

In [50 balanced comparisons](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md#would-it-have-been-better-to-predict-no-gain),
extrapolating the first two pairs beat predicting no change only 16
times for elapsed time. Instruction changes kept their direction in
47 of 49 comparisons. Use two pairs to check the mechanism. Carry zero
elapsed savings in the plan until a fresh repeat supports a gain.
Freeze both images within each build pair. Reverse the order and report
new blocks separately. Pool only observations from the same load and
measurement design at the [appropriate level](#what-evidence-supports-a-speedup).

Reconcile each paired change in seconds. Keep wall time as measured.
Price the candidate's instructions at the control's CPU cost per
instruction. The difference
from observed CPU time includes changes in per-proof costs and in the
mix of work. Check [`suite.event_changes` and `suite.case_reversals`](README.md#timing-variation)
on the motivating proof and the rest. For a full-host run, divide the
checker and other busy CPU times by the logical CPU count. Subtract
both from elapsed time to find unused capacity. Inspect Proofiler
before blaming an empty queue. A worker may be ready and competing for
CPU. Other software can also run longer just because a check took longer.

### Reproduce the decisions

The [historical review](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-RETROSPECTIVE.md) and its
[analysis script](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/retrospective.py) describe the original runs.
For a reproducible checkout including their input tables, run the following
from the repository root.

```sh
git worktree add --detach ../kefir-studies a18cd3299eb444917df8e0ae4d3b2dd48b8a5564
(cd ../kefir-studies && python3 -B scripts/bench/retrospective.py --all)
```

## Run one investigation

For the ten-second target, start with the [CPU, energy and memory traffic measurements](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-TARGET.md).
For parallel experiments, use the [guide to testing a quick benchmark](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-DISCOVERY.md).
It covers independent searches, scheduling full checks and detecting when a local test starts ranking edits incorrectly.

Start with a slow verified result. Capture a [proof timeline](README.md#proof-timelines) on the same workload. Rank the intervals by unoccupied CPU time and identify the work still running at the last join. Work backwards from the finish and forwards from the input until both accounts meet at the same operation. Then change one cause, capture a second timeline and compare the same boundaries. Confirm the finish in separate untraced pairs.

Check the **Global gap** lane before choosing a scheduling experiment. Separate gaps with ready work from intervals where too few threads were visibly available. Compare each last worker's exposure [alone and in the full run](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-TIMELINE.md#which-worker-tails-are-covered). Divide total checker CPU time by available logical CPUs to estimate the time needed at full occupancy with unchanged service cost. If even that exceeds the target, the next experiment needs to reduce the cost of the work itself.

| Step | Evidence to bring back | What would change the next step? |
| --- | --- | --- |
| Establish demand | A fresh ordinary run, expected accepts and rejects, a count of required results and their input mix. Trace one expensive result back to its source. | If the benchmark exercises a different path, fix the experiment. |
| Locate delay | On a Gantt chart mark running, runnable, blocked and waiting for prerequisites. Trace each join back to the work or wakeup it awaited. Check utilization, saturation and errors on the resources involved. | A long runnable interval directs attention to competing work. A sleeping worker needs a waker. A busy worker needs a measure of progress. |
| Estimate the possible saving | Count avoidable requests. Estimate service per request, the next path to finish and the cost that must remain. State which quantities the change could move. | If the optimistic saving is too small, move upstream to the decision that creates the work or find a change shared by several paths. |
| Try to break the explanation | Predict an intermediate result and the finish under two rival causes. Change the proposed cause where their predictions disagree. | If the operation changes but service stays high, find replacement work. If service falls but the finish stays late, retrace the dependencies. |
| Confirm and learn | Pair ordinary runs on the full workload. Check a different workload. Compare outcomes with the predictions saved before measurement. | If the endpoint improves for an unexpected reason, keep the useful result and test the new explanation before relying on it elsewhere. |

Keep a short record for the next decision. For example, “If late publication starves workers, releasing the same ready prefix earlier should increase **required proofs completed by a fixed time** and advance the join. If the reader already limits progress, its finish may slip and erase the gain. Compare early and late release, then run both with a single worker where overlap is disabled. Revisit the reader if workers start sooner but the join stays put.” [Active benchmarking](https://www.brendangregg.com/activebenchmarking.html) · [USE method](https://www.brendangregg.com/usemethod.html) · [Worked timelines](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#find-what-determines-the-finish)

## What could still fool us?

- **Could a different cause produce the same profile?** Name the engineering decision each explanation implies. Predict the direction and approximate size of their disagreement.
- **Could the experiment make both explanations look right?** Identify what the intervention changes besides its target and what the instrument misses. Try a nearby case in which the effect should disappear and a second observation with a different source of error.
- **How would we notice a habit of picking the wrong cause?** Score saved predictions on later ordinary runs, including a sample of changes the method would discard. Record the cost of finding each mistake and which earlier test could have exposed it.

Choose the least costly experiment whose plausible outcomes lead to different actions. If several explanations favor the same cheap, reversible change, test it directly against the endpoint. Before an expensive rewrite, test the assumption they share. If every observation still fits both explanations, state what remains unresolved. [Basili on deriving metrics from a goal](https://drum.lib.umd.edu/items/8119803a-362b-42ec-b6ce-2311713e7236) · [Platt on testing rival explanations](https://pubmed.ncbi.nlm.nih.gov/17739513/) · [Abseil on estimating what a change can save](https://abseil.io/fast/90)

Ask **what the benchmark actually makes the executable do**. Follow one costly request from the pinned input to the operation it demands. Two Arena cases named for list lookups encode multiplication, addition and remainder in that operation. They also change the number of quantified variables when the domain grows. Vary the operation and domain independently, measure setup, and predict the cost at an unseen size before opening its result. Then change the allegedly expensive operation at a fixed size. In these proofs, eight held-out instruction forecasts missed by at most 9.94%. Replacing the suspected arithmetic recovered only 1.50% [1.48, 1.52] and 1.72% [1.71, 1.74] of the final check’s instructions at the two original domains. A good forecast can coexist with a poor choice of code to rewrite. [Gregg on active benchmarking](https://www.brendangregg.com/activebenchmarking.html) · [Goldsmith et al. on empirical complexity](https://theory.stanford.edu/~aiken/publications/papers/fse07.pdf) · [Matched finite-domain proofs](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#test-what-the-workload-actually-varies)

## Decide which claim the evidence supports

Separate three decisions that often get bundled together. **Where should we investigate?** A profile can tell us. **What should we change?** Find a relationship that should change if our explanation is right. **Should we ship this implementation?** Measure its total effect on fresh checks, including what we had to add.

Draw the shortest chain that connects the proposed edit to the finish. Mark each link as observed, guaranteed by the code or inferred. For each inference, write down another way the same observations could arise. Try removing the weakest link. If a different implementation would now win, spend the next measurement on that link. If both explanations lead to the same decision, record the uncertainty and move on. [Argus on ambiguous dependencies](https://www.usenix.org/conference/atc21/presentation/weng) · [Perspect on relations between events](https://www.usenix.org/conference/osdi23/presentation/ren)

For example, a worker starts just after a new batch appears. It might have taken a job already in the queue. Match the job ID to its publication, then check how long that *same job* waited while runnable. In a CPU profile, a load that misses cache may overlap another load. Count the lines the edit could eliminate and test whether fewer requests shorten service for the same completed work. Each example has two observations in the right order. What connects them is the part that needs testing.

When an idea needs a supporting change, measure **three versions**. Compare the complete design with a version that pays for the supporting change but leaves out the proposed benefit. Then compare both with the original. One comparison tells us whether the benefit is real under those conditions. The other tells us whether it pays for the design. If the answers differ, keep the evidence for the mechanism and look for a cheaper way to obtain it. If the supporting change also affects the suspected cause, describe the joint change and look for a second way to vary it. [A cache layout experiment](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#which-cost-does-a-cache-line-explain)

**Could yesterday’s result reverse the next decision?** If either change can run alone, include all four combinations. For example, is a new decoder cheaper with the cache shortcut enabled? In each block divide its cost ratio with the shortcut by its cost ratio without the shortcut. A ratio of one means the proportional effect stayed the same. Estimate uncertainty across those block ratios. For a budget in seconds, compare seconds saved instead. Choosing the scale matters. Even a clear interaction in instruction count can leave the timing question open. [NIST on interactions](https://www.itl.nist.gov/div898/handbook/pri/section5/pri594.htm) · [A decoder whose effect depended on a cache](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#when-does-one-change-alter-the-payoff-of-another)

## Account for the time a change can reach

Count the requests for an operation, the service each request consumes, and the dependency that puts it on the path to completion. Each quantity suggests a different change. For a slow allocation, follow the caller back to the judgment it needs. Reconstructing equivalent values suggests eliminating requests. Keeping old and new representations alive together suggests changing ownership. High service for genuinely distinct allocations suggests testing the allocator. Check the units and reconcile the total with an independent clock. Nested calls share time, and simultaneous workers share elapsed time. [Ousterhout on measuring one level deeper](https://web.stanford.edu/~ouster/cgi-bin/papers/measureDeeper.pdf) · [Denning and Buzen on operational analysis](https://www.columbia.edu/~ww2040/8100S12/DenningBuzen1978.pdf)

**What takes over if the last job gets faster?** Two parallel branches finish at 12.0 and 11.7 s. Delaying the first by a second delays the join by a second. Speeding it up by a second saves only 0.3 s. Speeding up both by a second saves the whole second. A delay can verify that an observer sees a dependency. To predict a gain, shorten the candidate intervals, recompute each join, then check the new schedule in a live run. [Hollingsworth and Miller on slack](https://www.cs.umd.edu/~hollings/papers/sc92.pdf) · [TaskProf](https://arxiv.org/abs/1705.01522)

In three fresh Intel runs, `perf/grind-ring-5` returned last each time. Only 0.411, 0.349 and 0.363 s remained at its launch (mean 0.374 s, 95% CI 0.294–0.455). Hold the other returns fixed too, and the maximum saving at the join falls to **65, 129 and 31 ms** respectively. The suite took **165.24 s [163.13, 167.35]**. Investigate what delayed dispatch and which kernel work several exports share. An improvement affecting other returns needs a new estimate. [Process launches and verified finishes](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/evidence/arena-screen-confirmation.csv)

Across those same runs, the eight logical CPUs supplied 7.39 busy CPU equivalents on average [7.32, 7.47]. At the measured service demand, perfect occupancy would still need **152.70 s [151.85, 153.54]**. Better scheduling alone could recover at most **12.55 s [10.81, 14.28]** if service stayed fixed. Vary worker count on a fixed set of checks to test whether contention, extra work or interference also changes service. [Reanalyzing saved runs](README.md#timing-variation) · [Fixed-work concurrency study](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#worked-diagnosis-of-idle-proof-workers)

For a proposed rewrite, budget for the code it will still call. If other service stays fixed and a new engine speeds a fraction `f` of current proof-check CPU service `S` by a factor `k`, its total demand is `U + S × (1 − f + f/k) + H`, where `U` is other service and `H` is new overhead. A minute on eight CPUs allows 480 CPU-seconds. In two full diagnostic runs, even doubling the speed of *every completed proof check* would still require 82.70 and 84.17 elapsed seconds at full occupancy (mean bound 83.43 s, 95% CI 74.10–92.77). A rewrite covering 80% of that service would need **5.72× and 6.11×** on the covered work with zero new overhead. Measure the union of delegated helper intervals on each thread before committing to that scope. [Per-workload proof service](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/evidence/arena-completed-service-by-workload.csv)

Before implementing a large change, [check it against the time target](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-DISCOVERY.md#could-the-change-reach-a-minute). A worker pool can fit the total CPU budget and still start too late to meet the deadline. State which costs and release times the change could move. Test the most favorable defensible case first.

## Test what the instrument can see

**How much measurement error would change the decision?** Calculate the smallest bias that would move your estimate across the threshold. Compare it with a run that disables the observer. If the two are close, vary how you measure the work. Sampling twice as often still pays the same cost to mark each function entry. [A rewrite near its CPU budget](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#how-expensive-could-the-measuring-instrument-be)

Complete the sentence “this is a fraction of ___.” A stack taken at a retry limit describes work that reached the limit. An on-CPU sample weights time spent running. A cache hit counter weights each lookup once, including cheap hits. For reuse, follow every occurrence of sampled keys, verify the full context at each use, and price the service a hit could avoid. For memory, establish which objects were simultaneously live and when the allocator actually ran. [Profiler sampling bias](https://plv.colorado.edu/papers/mytkowicz-pldi10.pdf) · [SHARDS key sampling](https://www.usenix.org/conference/fast15/technical-sessions/presentation/waldspurger)

**Would a different caller hit the same limit?** On original GRH, two different operations asked to append a row. Both reached an array size where the old and replacement capacities together consumed the entire budget. The stack identifies who requested the last row. The capacity rule explains why either request would fail in that state. Explaining why billions of rows were still live requires evidence about their producers and lifetimes. Choose the level of explanation that predicts what your proposed change will fix, then test it on a different path into the same state. [Allspaw on contributing conditions](https://github.com/readme/guides/root-cause) · [Peters et al. on predictions across settings](https://arxiv.org/abs/1501.01332) · [GRH observations and one-byte replay](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#test-what-triggered-a-limit)

Keep unobserved work in the estimate. If 8 of 100 CPU-seconds definitely qualify, 72 definitely require different results, and 20 are unclassified, the eligibility range is 8–28 CPU-seconds. Repetition can narrow a confidence interval while that range stays unchanged. If the extremes imply different decisions, improve coverage or change the probe. In a real CSLib prefix, the same open expression evaluated to ordinary equality in one declaration and heterogeneous equality in another. The cost of repeating the source, the share whose results can be reused, and the cost of importing such a result deserve separate measurements. [Manski on incomplete observations](https://www.sciencedirect.com/science/article/pii/S0888613X04001124) · [Kefir's cross-context evidence](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/evidence/owner-cross-graph-provenance.json)

**Could the trace depth determine your answer?** Count records with no frames. Then shorten the same call chains in analysis and repeat the estimate. On Init, restoring deeper frames changed the visible evaluator share by half a percentage point and the combined evaluation or inference share by almost sixteen percentage points. [Call depth experiment](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#would-a-shorter-trace-change-the-proposed-rewrite)

**Did the compiler move the operation into a caller?** Group the same instruction addresses by outermost and innermost source frame. In Kefir, changing that choice moved the cycle share assigned to two table files from 2% to 31%. Before rewriting the hash, count the extra slots visited and change the bucket mapping while keeping the keys fixed. [Attribution and a direct test of the hash explanation](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#does-a-hot-lookup-mean-the-hash-is-bad)

**Could the slowdown itself explain the metric?** A lower bandwidth reading can come from doing the same transfers over more seconds. Write the numerator and denominator for each run. For a fixed set of verified results, the ratio of read rates equals the ratio of total bytes divided by the ratio of elapsed times. In the [cache layout study](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#which-cost-does-a-cache-line-explain), socket read bandwidth fell 2.31% [0.60, 3.99] while elapsed time rose 2.38% [0.19, 4.62]. The change in total bytes was +0.02% [−1.82, +1.89]. The rate and the time share the same clock. Counting them as independent evidence would make the diagnosis look stronger than it is.

## Intervene on the explanation

**Did the decision happen on a real proof?** Record the input hash, limits and
team size. Count opportunities, changed decisions and completed checks
separately. A planned split can disappear when the evaluator flattens an
application. A narrower wait can find every producer ready. For recovery,
record the first refused request, the route that consumed it and the final
verdict separately. A retry can fail somewhere else.

Use forced cases to check the mechanism and its failure paths. Repeat on an
unchanged export at normal limits. If the decision never changes, the run
measures overhead or reach. If it changes, compare with the same analysis
enabled and its decision ignored. Check both the last worker and the whole
file. Replicate a choice found by searching many partitions on another proof
before making it the default. [Scheduling experiments](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-EXPERIMENTS.md#what-can-run-concurrently)

**Where else could the same work go?** Count a shared operation at entry and once on each path into it. Make the totals agree in each build, then compare their changes. A proposed saving of 100 calls predicts 100 fewer entries only if the other paths stay fixed. On Init, 792,877 fewer evaluations through one path came with 735,972 more through another. If two changes can redirect the same work, try each alone and both together. Check whether the conclusion survives a change of input. [Worked example with four builds](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#did-the-work-disappear-or-change-callers)

**Would the new policy still see these requests?** An admission changes what stays in memory. That can change future misses, sizes and admissions. Measure where two rules disagree along each execution, then rerun from the same input with just the suspect decision changed. Let later requests follow from that decision. A large difference between the two counts tells you that the events you are counting depend on which rule generated them. Repeating a fixed trace more often cannot resolve that ambiguity. [Two views of the same retention rule](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#does-the-optimization-change-the-trace) · [CausalSim](https://www.usenix.org/conference/nsdi23/presentation/alomar)

**Who created the work, and who happened to pay for it?** Shift a suspected threshold while preserving the input and result. Look for the cost at its predicted new location and compare totals. Moving one table resize reduced the instructions charged to a proof by 94%, while the whole process used only 0.015% fewer instructions. [Where the missing instructions went, with uncertainty](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#move-the-expense-to-another-proof)

Change the proposed cause while preserving the required work. For idle workers, record when a proof first has all its prerequisites, when it becomes visible to a worker, and when the worker starts. Then advance or delay publication of the same legally ready proof. Predict changes to worker start, producer CPU, and the final join. Earlier worker starts with a later finish would favor a different design. Check a case with no early-ready proof, and check that a known change at the awaited boundary is large enough for the instrument to detect. When two changes can affect the same work, try each alone and both together. [Coz causal profiling](https://arxiv.org/abs/1608.03676) · [NIST on factorial experiments](https://www.itl.nist.gov/div898/handbook/pri/section3/pri333.htm)

If the change can move a milestone, compare progress at a common elapsed time as well as at the milestone. A later last read gives the consumer more time to work. At `P` logical CPUs, at most `P × Δt` extra CPU-seconds fit in that additional interval. An increase beyond that bound establishes greater CPU service by the earlier time. To identify the work, count the same required completions there. Likewise, selecting only runs with equal queue depths or cache hit rates can hide an effect of the policy that changed them. Match the input and worker grant before execution and measure the resulting queues and hits. [Eight original Windows runs and the calculation](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#use-independent-evidence-and-comparable-intervals) · [Cinelli et al. on choosing control variables](https://ftp.cs.ucla.edu/pub/stat_ser/r493-reprint.pdf)

**Could two effects be hiding each other?** A smaller record can make an object cheap enough to keep. That object may later trigger a large allocation. Cross the physical representation with the size used to make the retention decision, charging actual storage throughout. Compare each change with the other held fixed. On [CSLib](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#how-can-a-smaller-record-raise-the-peak), restoring just the old decision rule recovered more than the entire increase in charged peak. The smaller records were saving space at the same time.

**Did the experiment change the cause?** Write down the setting, the amount actually delivered, the operation it should change and the verified finish. Test each link separately. In a code layout experiment, quadrupling the training rounds produced fewer retained branch samples. If the first link fails, repair the experiment before interpreting a flat result. If only a downstream link fails, look for competing costs or a different path to completion. [Training and instruction delivery on Intel](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#would-a-faster-instruction-cache-fix-a-frontend-bottleneck)

**What must finish before another operation can start?** A loop can spend most of its instructions on bookkeeping while its speed depends on a few loads. First vary the work per result while keeping its dependencies. Then hold the work fixed and vary how much can run independently. If those tests disagree about the value of reducing instructions, find out which dependencies the application can actually remove. [Two controls for a chain of binding lookups](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#which-work-must-run-in-sequence)

Choose the tool that can distinguish the remaining explanations.

| Unresolved question | First observation | Discriminating check |
| --- | --- | --- |
| Is a late worker blocked, runnable, or waiting for legal work? | Scheduler timeline, proof readiness and final join. Use a Gantt chart to locate the interval. | Compare the same interval on a common clock after varying handoff. Measure useful completions and producer delay. |
| Are cores limited by a shared resource? | For each resource inspect utilization, saturation and errors. Use Intel top-down or AMD IBS on the hot phase. | Hold useful work fixed and vary competing demand. Check the load actually delivered, including CPU service and progress. [Controlled interference](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#verify-the-load-a-controlled-experiment-delivers) |
| Does a cache, queue, SIMD path or compiler change help the operation we care about? | Measure key validity and lifetime, work transferred, input length or emitted code as appropriate. | Exercise the proposed fast path and a nearby case that bypasses it. Count the replacement work, including lookup, synchronization, scalar tails or code growth. |

Use process-local or thread-local observations where possible. Compare the same binary with site clocks off and on. A separately compiled observer can change inlining, layout and cache traffic. When reading another implementation, identify its proof obligations, build policy and input format. Include input-dependent packing and use the other checker's own expected reports. A whole-program speed difference establishes the size of a comparison worth investigating. Test a proposed algorithm *within* an implementation to estimate its contribution there. [USE method](https://www.brendangregg.com/usemethod.html) · [Rust and hardware tool reference](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#follow-rust-code-down-to-the-machine) · [Independent checker comparison](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#compare-algorithms-across-implementations)

**How much of the saving returns if we put one operation back?** Give “explains most” a threshold before measuring. Restore the suspected work in the faster path while keeping its other decisions fixed. Count how often that work actually ran. Compare the restored cost with half the independently measured saving, including uncertainty in both. Ask how far the restored operation could differ from the original before the decision reverses. Confirm wall time separately. [Restoring a strategy across workloads](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#test-how-much-of-the-gap-a-strategy-explains) · [Restoring validation on a cache hit](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#what-happens-if-we-put-the-work-back)

**Test the difference you care about directly.** When two counts rise and fall together, separate error bars can hide the answer. Suppose extra instruction fetches should explain at least half the extra L2 fills. Collect both counts in each run. Within each pair subtract half the change in fills from the change in fetch misses. Put an interval around that difference. State the assumed conversion between events, then try an edit predicted to reverse the effect. [A case where both counts were uncertain but their difference was informative](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#can-a-larger-executable-explain-extra-cache-traffic)

## Confirm the endpoint and audit the decision

1. **Preserve correctness and identity.** Record input, source and executable hashes, compiler and flags, effective allocator, worker grant and resource contract. In a reversed block, [follow the executable through the reversal](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#which-program-actually-ran-first) and verify the raw report belongs to it. Verify true proofs, nearby false proofs, ordered errors, timeouts and limits. Report work and peak-capacity changes even when verdicts agree. Test the ordinary entry point.
2. **Pair the comparisons.** Randomize the starting arm before a comparison and balance the order across blocks. Use fresh processes, shared host conditions and a fixed confirmation size. Run the ordinary endpoint without profiling. Report individual full-suite times, an absolute 95% interval, and the paired interval for a relative change. Keep one concurrent suite as one observation. A long trace gives many samples of one execution. [Rigorous benchmarking with uncertainty](https://kar.kent.ac.uk/33611/) · [Runner and commands](README.md)
3. **Find the link that failed.** Did the change affect its intended operation? Did that lower service? Did the lower service advance the verified finish? If the finish improved by another path, keep the improvement and correct the explanation before applying it elsewhere. Test the prediction on another proof family and on the same tractable input on both hosts to separate workload changes from platform changes. Compare the effects directly across hosts. One precise estimate and one uncertain estimate can still describe similar changes. [Independent evidence with different biases](https://pmc.ncbi.nlm.nih.gov/articles/PMC5841843/) · [Original Windows comparison](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#use-independent-evidence-and-comparable-intervals) · [Cross-host interval](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#did-the-effect-change-between-hosts)
4. **Check the method against future results.** Freeze competing forecasts before unblinding. Include simple controls such as predicting the same elapsed time. Audit disagreements and occasional candidates both screens would discard. Compare missed worthwhile changes, prediction error and machine time under the same confirmation budget. In 38 archived comparisons the first instruction count predicted the second pair's elapsed direction 24 times. Predicting the more frequent direction among *other* parent builds scored 27. On a later ordinary block, the instruction forecast beat a forecast of equal times for one candidate and lost for the other. We also measured a candidate the local screen had left undecided. Its full-suite wall change was −0.27% [−3.26, +2.81]. Keep measuring missed opportunities as well as promoted candidates. [Forecast evaluation](https://robjhyndman.com/papers/forecast-accuracy.pdf) · [Selective labels in decision audits](https://www.cs.cornell.edu/home/kleinber/kdd17-selective.pdf) · [Kefir's screening audit](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md#audit-the-screen-against-a-simple-forecast)

Put the decision, its prediction, **local and full-suite** results with units and intervals, correctness, and Windows validation status in each performance commit. Record which rival still fits. That gives the next engineer both a runnable baseline and a reason for choosing the next experiment. [Worked studies, research and profiling commands](https://github.com/SaveTheRbtz/kefir/blob/a18cd3299eb444917df8e0ae4d3b2dd48b8a5564/scripts/bench/PERFORMANCE-STUDIES.md)
