# Performance engineering for Kefir

Kefir's target is **under 60 seconds from starting fresh checks of all 278 Arena exports on Intel until the last verified report**. Every acceptance and rejection counts. Compilers, library-independent tables and synthetic training profiles may be prepared in advance. Work that depends on a measured export belongs inside the check. The original GRH and Navier–Stokes exports on Windows Zen 3 test whether an explanation travels to other proofs and another machine.

## Choose the next experiment

Search for previous attempts by operation, including experiments that
never shipped. For example, run
`python3 -B scripts/bench/retrospective.py --find universe coverage`.
Read the control and proof before comparing numbers. Write down what
changed since the earlier attempt and one prediction that distinguishes
the new explanation. When the only difference is the experiment's name,
reuse the earlier evidence.

Start from the [remaining work on Intel](PERFORMANCE-TARGET.md).
In the [review of 566 checks](PERFORMANCE-RETROSPECTIVE.md#how-did-each-decision-fare),
only the integrated evaluator clearly removed a tenth of both the elapsed
and CPU gaps. Give the first full comparison to a working path through a
whole proof. Include construction, type checking, comparison and fallback.
In parallel, find ordered work the reader can skip or hand off once.
Track the larger of two times on every build. Divide total checker
CPU time by the available logical CPUs. For the last large proof, add
its team start time to the team's remaining CPU time divided by the same
CPU count. These bounds overlap. The [substitution trace](PERFORMANCE-RETROSPECTIVE.md#how-far-can-the-new-evaluator-go)
shows why both matter. Halving three overlapping worker costs would
put the first estimate below 60 seconds while the second still exceeds 68.

Use `python3 -B scripts/bench/retrospective.py --budget 2` to test
halving **all** Mathlib CPU work after launch, leaving other work fixed.
Replace 2 with any proposed speedup. Read the two signed margins for
each build. A positive CPU excess needs work removed elsewhere. A
positive launch delay means the team also needs more time or a faster
worker path. Negative values indicate spare capacity under the stated
assumptions. The last column takes the larger bound **within each run**.
Even a value below 60 leaves contention and the actual last finisher to
test. See [the measured example](PERFORMANCE-RETROSPECTIVE.md#could-mathlib-alone-get-us-to-a-minute).

**Check whether the early estimate predicts a repeat.** Run
`python3 -B scripts/bench/retrospective.py --repeatability` for the
[historical errors](PERFORMANCE-RETROSPECTIVE.md#would-it-have-been-better-to-predict-no-gain).
Extrapolating the first two pairs beat predicting zero elapsed savings
in just 16 of 50 comparisons. Use those pairs to locate work and check the
proposed mechanism. Freeze the candidate and control, predict the
next reversed blocks and report them separately before pooling.

Check a suspected scheduling win with
`python3 -B scripts/bench/retrospective.py --balance`. Compare checker
CPU, other busy CPU and remaining capacity in the same pairs. A faster
finish can reduce other busy seconds simply by shortening the window.
Check the other busy **CPUs** column too. If the elapsed result rests
on a shift in host activity, keep the pair and repeat in reverse order.
Before changing the queue, locate the missing runnable work in Proofiler.
For a streaming reader, use [`budget --waves`](https://github.com/SaveTheRbtz/kefir-proofiler/tree/c7b77302b0d1a11e7e332eb4332463cddc4632e8#could-faster-workers-meet-a-deadline)
to check the **last** release and its remaining CPU work. The first
dispatch can be early even while the final group waits for input.
See [two scheduling changes with opposite results](PERFORMANCE-RETROSPECTIVE.md#which-part-of-an-elapsed-change-came-from-the-checker).

**Check how far an improvement travels.** Run
`python3 -B scripts/bench/retrospective.py --transfer std cslib` to
compare instruction changes on those two proofs with the remaining
276 exports. Try them individually too. A fast case can hide a slower
one in the sum. Compare the largest loss with the largest saving
before choosing the inputs for the next iteration. Use the optimized
images from the same Arena blocks to isolate the effect of changing
proofs. Separately [change the build on the same input](PERFORMANCE-RETROSPECTIVE.md#does-the-build-change-the-answer).

Before the next build, name the quantity that should move. For work
elimination, price the removable instructions at the current CPU rate.
On the [three-reader graph](PERFORMANCE-RETROSPECTIVE.md#were-the-instruction-savings-large-enough),
cutting a tenth of the remaining CPU gap requires about 36 billion fewer
instructions at that rate. For locality, predict CPU time per visit at
equal request counts. For overlap, predict the last exit of
**every file that could finish last**, including idle-priority work.
Recompute these budgets after integration.

**Keep two predictions for a change in representation.** How much time
would fewer instructions save at the old rate? What would have to get
cheaper within each proof to close the rest of the gap? Keep a whole-path
experiment when it tests both, even if instruction count alone rules out
the desired saving. The [substitution compiler](PERFORMANCE-RETROSPECTIVE.md#what-would-an-instruction-cutoff-have-missed)
crossed that threshold. Use [paired event changes](README.md#timing-variation)
on the largest proof and the rest before blaming memory stalls or a shift
in work. Check host activity and the finish independently.

For a pipeline, compare three versions. Keep the current reader, split
its work into batches with an explicit wait, then overlap those same
batches. Measure the first and final team launches, all checking CPU
time, time ready to run and the contribution of each live file at the
suite peak. On [Intel](PERFORMANCE-RETROSPECTIVE.md#why-did-lower-memory-on-std-turn-into-a-higher-arena-peak),
starting checks earlier reduced the shortage of runnable work while
keeping background proofs alive longer. A worker can spend less time
on CPU and still be the last to finish.

Use the [nine decisions](PERFORMANCE-RETROSPECTIVE.md#separate-the-decisions-before-changing-the-code)
to choose the smallest experiment that explains the outcome. Before
building another variant, write down what changed in the previous one.
If the expected work disappeared but the finish stayed put, locate the
new cost in the same runs. If the work stayed, change the point where
the consumer makes its decision. Keep cheap, independently verified
improvements. Return to the complete path before refining another part.

**Check the build before expanding the search.** Use the incremental
build for correctness and for counting the operations a design can
remove. For a candidate that changes a hot loop, run the same proof on
both optimized executables as soon as they are ready. Keep the first
complete Arena pair ahead of extra screens and builds in the measurement
queue. Record queue time separately. Between the two halves of a pair,
use the interval for analysis or source edits and keep the machine free
for the second measurement.

Run `python3 -B scripts/bench/retrospective.py --builds` to see
[which results transferred](PERFORMANCE-RETROSPECTIVE.md#does-the-build-change-the-answer).
When the sign changes, check that both source trees, input, verdicts
and charges match across recipes. Compare instruction samples across the
whole caller and its callees. Inspect the call sites before blaming a
function that gained samples. Test one suspected change in code generation
while holding the algorithm fixed. In [the substitution experiment](PERFORMANCE-RETROSPECTIVE.md#did-inlining-explain-the-reversal)
the caller shrank and its callees grew. Changing the inlining decisions
recovered the lost instructions but left the cost of reserving larger
graphs. The two recipes differ in several
compiler settings, so a reversal alone cannot identify the cause.

Before changing a cache or a queue, decide which problem you have.

| Observation | Next comparison | What would disprove the idea? |
| --- | --- | --- |
| The same input key misses again | Count work under the outermost repeat in each graph, including lookup in any secondary table. | Most of the repeated work reaches an old value through a different key. A better eviction policy cannot recognize those requests. |
| A new key returns an existing value | Test whether enough information to recognize it exists **before** traversing its children. Measure the recognition cost on misses too. | The discriminator costs as much as construction, or a hit loses a required premise. |
| A shortcut matches most requests | Run the same probe and force normal construction, then let the hit skip it. Compare both with the original. | [Most matches displace other hits](PERFORMANCE-RETROSPECTIVE.md#did-most-successful-matches-avoid-construction) or the probe costs more than it saves. |
| A new match rule finds many hits | Keep the new bucket selection with the old equality test. Then enable the match rule. Count ordinary misses, protected lookups and replayed jobs in each run. | Moving the entries alone creates more work than the additional matches save. |
| An earlier derivation appears to cover a new argument | [Block the direct comparison](PERFORMANCE-RETROSPECTIVE.md#how-much-of-an-earlier-application-can-we-trust) while allowing both comparisons through the old type. | The shortcut succeeds by changing the required goal. Recheck the new argument against the actual domain. |
| The graph completes more proofs on its first attempt | [Add the work of successful attempts, failed attempts and replay](PERFORMANCE-RETROSPECTIVE.md#did-fewer-fallbacks-save-work) for the same declarations. | The new rule moves similar work into the first attempt or removes only cheap retries. |
| A smaller structure raises peak memory | Replay the original graph discard points with the new layout. Check component peaks and work on each worker. | If growth persists, look inside the same job. If it disappears, price the additional work of earlier release. |
| The first team starts sooner | Split the paired change into time to the team and time from there to the final exit. Check the last finisher on each run. | A [longer second interval](PERFORMANCE-RETROSPECTIVE.md#did-an-earlier-start-bring-the-last-finish-forward) consumes the gain. Trace where runnable time moved. |

When compiling repeated operations, compare the number of **misses**
and allocations removed per use alongside the hit count. Compare each
extension with the same optimized interpreter. Then measure the whole
interpreter against its parent in fresh blocks. A program can avoid
work on one call and cost more on partial calls, failed compilations,
or a later ordinary retry. Test incomplete and excessive arguments,
two substitutions of the same body and interrupted publication.

1. **Set the budget from the current executable.** Measure fresh whole-suite
   service and the last large proof's release time. Compute both limits
   before choosing a project. Use one exclusive cost per sample, including
   failed attempts. Do not add savings from overlapping stacks. State how
   much of the gap this project must close to justify its cost. Use
   [`variation.py --target`](README.md#timing-variation) to compare the
   saving with that requirement inside each pair. An interval can cross
   zero improvement and still [rule out a large enough saving](PERFORMANCE-RETROSPECTIVE.md#was-the-gain-large-enough).
   If it does, keep cheap wins and stop refining that mechanism as the
   main route to a minute. Revisit it if a new design changes its reach.
2. **Change one decision.** Specify which obligation disappears, moves or
   becomes cheaper. Predict the next consumer's requests, the live memory
   peak and the finish. Name a rival explanation and a control that can
   separate them. For a replacement evaluator, test the complete path early
   and isolate the contributions afterwards. When two edits affect the
   same requests or memory, measure neither, each alone and both together.
   [Estimate their interaction within each block](PERFORMANCE-RETROSPECTIVE.md#do-independent-choices-save-independent-amounts-of-work)
   before crediting both savings. For a peak increase, align the same
   worker's jobs and compare what each job inherited with what it added.
   [Saving an allocation can keep a graph alive until a larger one](PERFORMANCE-RETROSPECTIVE.md#how-can-fewer-entries-cost-more-memory).
   Test this by [restoring just the earlier discard decisions](PERFORMANCE-RETROSPECTIVE.md#did-the-smaller-table-cause-the-higher-peak)
   in a diagnostic run. Keep charges active and check the unaffected
   workers. Choose the deployment policy using only information available
   at the time of the decision.
3. **Separate build effects from proof effects.** Give copied Rust source
   trees separate Cargo targets or force a rebuild of the local crate.
   Check that the variant's own tests ran. Preserved timestamps can leave
   a shared target with another variant's test executable.
   Use the quick build to locate the first changed request.
   Before refining the design, rerun that
   input on the optimized control and candidate. Match source, features
   and accounting for each across builds. [Changing the build alone erased
   most of one apparent saving](PERFORMANCE-RETROSPECTIVE.md#what-changed-between-the-quick-build-and-deployment).
   Then keep the optimized images fixed and change the proof. Choose one
   that crosses the relevant graph, scheduling or memory boundary. Check
   admissions and retries separately from verdicts. At fixed proof coverage
   compare total requests (`hits_plus_misses`) before interpreting hit rates.
   [Avoiding a graph value raised both the hit rate and the amount of work](PERFORMANCE-RETROSPECTIVE.md#did-avoiding-a-value-avoid-the-work).
   For a bypass, count activations separately from total traffic at the
   bypassed table. Check distinct results and downstream misses. [Skipping
   7.5 million calls increased total probes by 14.1 million](PERFORMANCE-RETROSPECTIVE.md#does-bypassing-the-structural-index-save-lookups).
   For a lifetime change,
   [check a live entry across a retry](PERFORMANCE-RETROSPECTIVE.md#can-a-correct-report-hide-a-lifetime-bug)
   before spending time on full runs. Reconcile its charge at the point of
   release. A proof can finish with the expected verdict, total work and
   peak even if the checker temporarily stopped charging live memory.
4. **Spend repeats where they can change the decision.** Small tests and
   Arena disagreed on elapsed direction in [22 of 43 comparisons](PERFORMANCE-RETROSPECTIVE.md#what-to-change-about-the-search).
   For a design that should eliminate work, read the first fresh Arena
   instruction counts against a [saved control](PERFORMANCE-RETROSPECTIVE.md#which-measurements-can-we-reuse)
   as soon as they arrive. If the predicted work remains on the affected
   proofs, inspect those paths before refining the implementation.
   For a layout or schedule the payoff can come from faster execution
   of the same work. Run the live control from the start.

   Choose the next discovery run by the cost it can remove and the
   uncertainty it resolves. [Replay of two days of runs](PERFORMANCE-RETROSPECTIVE.md#which-comparisons-deserved-more-time)
   suggests checking changes to L2 fills alongside CPU time. Include
   challenges to that ranking, especially when the change moves a memory
   boundary, releases work earlier or prevents a retry. Record those
   reasons before seeing the next pair.
5. **Compare the exact deployment builds.** Keep profiling out of timing.
   [Separate selection from confirmation](PERFORMANCE-RETROSPECTIVE.md#how-much-depends-on-choosing-the-best-result-after-the-search).
   Freeze the candidate, control, primary metric and repeat count. Use
   fresh blocks, mirror the whole order, rotate subsequent blocks and
   retain every valid pair. While repeats run,
   use the first balanced pair of blocks to check the predicted work on
   each large proof and start the next experiment. If CPU time and L2
   fills move in opposite directions, [check which work survived](PERFORMANCE-RETROSPECTIVE.md#which-early-signals-deserve-a-closer-look).
   For a cache, replay the same admission decisions. For a schedule,
   run the same partition sequentially before crediting overlap. Keep
   the job assignment and budget fixed in that control. Reserve elapsed claims
   for the completed run. [Early elapsed estimates reversed in 29 of 50
   comparisons](PERFORMANCE-RETROSPECTIVE.md#would-the-first-two-arena-pairs-have-led-to-the-same-decision).
   Report failures and unresolved intervals. Check correctness and memory
   limits throughout.
6. **Reconcile the seconds.** Use [paired accounting](README.md#timing-variation)
   and Proofiler to separate work, service cost and time outside the CPU floor.
   Record `task-clock` with the hardware events. Compare the proofs that
   motivated the design with the remaining exports using `variation.py
   --case`. For a scheduling change, use `timeline_seconds` to distinguish
   earlier starts, [changes in overlap](evidence/retrospective-overlap.csv)
   and a longer tail. When the pool spans the host, divide the available
   CPU-seconds into checker service, other host work and unused capacity
   within each run. Check when the last large proof got its workers.
   [Fewer idle CPUs can coincide with a later start](PERFORMANCE-RETROSPECTIVE.md#what-did-a-third-reader-change).
   Keep the measured elapsed time. Other processes may get more work
   done because a run is longer.
   Check `suite.event_changes` before attributing a better aggregate rate
   to locality or code generation. If the change comes from a shift in
   instruction shares, look for the proof where a traversal disappeared.
   Check `suite.case_reversals` before calling the gain broad.
   [A single proof changed the direction in seven comparisons](PERFORMANCE-RETROSPECTIVE.md#can-one-proof-reverse-the-conclusion).
   Trace both sides of a reversal. Look for the first difference in
   requests, graph growth or retries. Keep the full result as the decision
   metric and test the explanation on a fresh workload.

## Run one investigation

For the one-minute target, start with the [CPU, energy and memory traffic measurements](PERFORMANCE-TARGET.md).
For parallel experiments, use the [guide to testing a quick benchmark](PERFORMANCE-DISCOVERY.md).
It covers independent searches, scheduling full checks and detecting when a local test starts ranking edits incorrectly.

Start with a slow verified result. Capture a [proof timeline](README.md#proof-timelines) on the same workload. Rank the intervals by unoccupied CPU time and identify the work still running at the last join. Work backwards from the finish and forwards from the input until both accounts meet at the same operation. Then change one cause, capture a second timeline and compare the same boundaries. Confirm the finish in separate untraced pairs.

Check the **Global gap** lane before choosing a scheduling experiment. Separate gaps with ready work from intervals where too few threads were visibly available. Compare each last worker's exposure [alone and in the full run](PERFORMANCE-TIMELINE.md#which-worker-tails-are-covered). Divide total checker CPU time by available logical CPUs to estimate the time needed at full occupancy with unchanged service cost. If even that exceeds the target, the next experiment needs to reduce the cost of the work itself.

| Step | Evidence to bring back | What would change the next step? |
| --- | --- | --- |
| Establish demand | A fresh ordinary run, expected accepts and rejects, a count of required results and their input mix. Trace one expensive result back to its source. | If the benchmark exercises a different path, fix the experiment. |
| Locate delay | On a Gantt chart mark running, runnable, blocked and waiting for prerequisites. Trace each join back to the work or wakeup it awaited. Check utilization, saturation and errors on the resources involved. | A long runnable interval directs attention to competing work. A sleeping worker needs a waker. A busy worker needs a measure of progress. |
| Estimate the possible saving | Count avoidable requests. Estimate service per request, the next path to finish and the cost that must remain. State which quantities the change could move. | If the optimistic saving is too small, move upstream to the decision that creates the work or find a change shared by several paths. |
| Try to break the explanation | Predict an intermediate result and the finish under two rival causes. Change the proposed cause where their predictions disagree. | If the operation changes but service stays high, find replacement work. If service falls but the finish stays late, retrace the dependencies. |
| Confirm and learn | Pair ordinary runs on the full workload. Check a different workload. Compare outcomes with the predictions saved before measurement. | If the endpoint improves for an unexpected reason, keep the useful result and test the new explanation before relying on it elsewhere. |

Keep a short record for the next decision. For example, “If late publication starves workers, releasing the same ready prefix earlier should increase **required proofs completed by a fixed time** and advance the join. If the reader already limits progress, its finish may slip and erase the gain. Compare early and late release, then run both with a single worker where overlap is disabled. Revisit the reader if workers start sooner but the join stays put.” [Active benchmarking](https://www.brendangregg.com/activebenchmarking.html) · [USE method](https://www.brendangregg.com/usemethod.html) · [Worked timelines](PERFORMANCE-STUDIES.md#find-what-determines-the-finish)

## What could still fool us?

- **Could a different cause produce the same profile?** Name the engineering decision each explanation implies. Predict the direction and approximate size of their disagreement.
- **Could the experiment make both explanations look right?** Identify what the intervention changes besides its target and what the instrument misses. Try a nearby case in which the effect should disappear and a second observation with a different source of error.
- **How would we notice a habit of picking the wrong cause?** Score saved predictions on later ordinary runs, including a sample of changes the method would discard. Record the cost of finding each mistake and which earlier test could have exposed it.

Choose the least costly experiment whose plausible outcomes lead to different actions. If several explanations favor the same cheap, reversible change, test it directly against the endpoint. Before an expensive rewrite, test the assumption they share. If every observation still fits both explanations, state what remains unresolved. [Basili on deriving metrics from a goal](https://drum.lib.umd.edu/items/8119803a-362b-42ec-b6ce-2311713e7236) · [Platt on testing rival explanations](https://pubmed.ncbi.nlm.nih.gov/17739513/) · [Abseil on estimating what a change can save](https://abseil.io/fast/90)

Ask **what the benchmark actually makes the executable do**. Follow one costly request from the pinned input to the operation it demands. Two Arena cases named for list lookups encode multiplication, addition and remainder in that operation. They also change the number of quantified variables when the domain grows. Vary the operation and domain independently, measure setup, and predict the cost at an unseen size before opening its result. Then change the allegedly expensive operation at a fixed size. In these proofs, eight held-out instruction forecasts missed by at most 9.94%. Replacing the suspected arithmetic recovered only 1.50% [1.48, 1.52] and 1.72% [1.71, 1.74] of the final check’s instructions at the two original domains. A good forecast can coexist with a poor choice of code to rewrite. [Gregg on active benchmarking](https://www.brendangregg.com/activebenchmarking.html) · [Goldsmith et al. on empirical complexity](https://theory.stanford.edu/~aiken/publications/papers/fse07.pdf) · [Matched finite-domain proofs](PERFORMANCE-STUDIES.md#test-what-the-workload-actually-varies)

## Decide which claim the evidence supports

Separate three decisions that often get bundled together. **Where should we investigate?** A profile can tell us. **What should we change?** Find a relationship that should change if our explanation is right. **Should we ship this implementation?** Measure its total effect on fresh checks, including what we had to add.

Draw the shortest chain that connects the proposed edit to the finish. Mark each link as observed, guaranteed by the code or inferred. For each inference, write down another way the same observations could arise. Try removing the weakest link. If a different implementation would now win, spend the next measurement on that link. If both explanations lead to the same decision, record the uncertainty and move on. [Argus on ambiguous dependencies](https://www.usenix.org/conference/atc21/presentation/weng) · [Perspect on relations between events](https://www.usenix.org/conference/osdi23/presentation/ren)

For example, a worker starts just after a new batch appears. It might have taken a job already in the queue. Match the job ID to its publication, then check how long that *same job* waited while runnable. In a CPU profile, a load that misses cache may overlap another load. Count the lines the edit could eliminate and test whether fewer requests shorten service for the same completed work. Each example has two observations in the right order. What connects them is the part that needs testing.

When an idea needs a supporting change, measure **three versions**. Compare the complete design with a version that pays for the supporting change but leaves out the proposed benefit. Then compare both with the original. One comparison tells us whether the benefit is real under those conditions. The other tells us whether it pays for the design. If the answers differ, keep the evidence for the mechanism and look for a cheaper way to obtain it. If the supporting change also affects the suspected cause, describe the joint change and look for a second way to vary it. [A cache layout experiment](PERFORMANCE-STUDIES.md#which-cost-does-a-cache-line-explain)

**Could yesterday’s result reverse the next decision?** If either change can run alone, include all four combinations. For example, is a new decoder cheaper with the cache shortcut enabled? In each block divide its cost ratio with the shortcut by its cost ratio without the shortcut. A ratio of one means the proportional effect stayed the same. Estimate uncertainty across those block ratios. For a budget in seconds, compare seconds saved instead. Choosing the scale matters. Even a clear interaction in instruction count can leave the timing question open. [NIST on interactions](https://www.itl.nist.gov/div898/handbook/pri/section5/pri594.htm) · [A decoder whose effect depended on a cache](PERFORMANCE-STUDIES.md#when-does-one-change-alter-the-payoff-of-another)

## Account for the time a change can reach

Count the requests for an operation, the service each request consumes, and the dependency that puts it on the path to completion. Each quantity suggests a different change. For a slow allocation, follow the caller back to the judgment it needs. Reconstructing equivalent values suggests eliminating requests. Keeping old and new representations alive together suggests changing ownership. High service for genuinely distinct allocations suggests testing the allocator. Check the units and reconcile the total with an independent clock. Nested calls share time, and simultaneous workers share elapsed time. [Ousterhout on measuring one level deeper](https://web.stanford.edu/~ouster/cgi-bin/papers/measureDeeper.pdf) · [Denning and Buzen on operational analysis](https://www.columbia.edu/~ww2040/8100S12/DenningBuzen1978.pdf)

**What takes over if the last job gets faster?** Two parallel branches finish at 12.0 and 11.7 s. Delaying the first by a second delays the join by a second. Speeding it up by a second saves only 0.3 s. Speeding up both by a second saves the whole second. A delay can verify that an observer sees a dependency. To predict a gain, shorten the candidate intervals, recompute each join, then check the new schedule in a live run. [Hollingsworth and Miller on slack](https://www.cs.umd.edu/~hollings/papers/sc92.pdf) · [TaskProf](https://arxiv.org/abs/1705.01522)

In three fresh Intel runs, `perf/grind-ring-5` returned last each time. Only 0.411, 0.349 and 0.363 s remained at its launch (mean 0.374 s, 95% CI 0.294–0.455). Hold the other returns fixed too, and the maximum saving at the join falls to **65, 129 and 31 ms** respectively. The suite took **165.24 s [163.13, 167.35]**. Investigate what delayed dispatch and which kernel work several exports share. An improvement affecting other returns needs a new estimate. [Process launches and verified finishes](evidence/arena-screen-confirmation.csv)

Across those same runs, the eight logical CPUs supplied 7.39 busy CPU equivalents on average [7.32, 7.47]. At the measured service demand, perfect occupancy would still need **152.70 s [151.85, 153.54]**. Better scheduling alone could recover at most **12.55 s [10.81, 14.28]** if service stayed fixed. Vary worker count on a fixed set of checks to test whether contention, extra work or interference also changes service. [Reanalyzing saved runs](README.md#timing-variation) · [Fixed-work concurrency study](PERFORMANCE-STUDIES.md#worked-diagnosis-of-idle-proof-workers)

For a proposed rewrite, budget for the code it will still call. If other service stays fixed and a new engine speeds a fraction `f` of current proof-check CPU service `S` by a factor `k`, its total demand is `U + S × (1 − f + f/k) + H`, where `U` is other service and `H` is new overhead. A minute on eight CPUs allows 480 CPU-seconds. In two full diagnostic runs, even doubling the speed of *every completed proof check* would still require 82.70 and 84.17 elapsed seconds at full occupancy (mean bound 83.43 s, 95% CI 74.10–92.77). A rewrite covering 80% of that service would need **5.72× and 6.11×** on the covered work with zero new overhead. Measure the union of delegated helper intervals on each thread before committing to that scope. [Per-workload proof service](evidence/arena-completed-service-by-workload.csv)

Before implementing a large change, [check it against the time target](PERFORMANCE-DISCOVERY.md#could-the-change-reach-a-minute). A worker pool can fit the total CPU budget and still start too late to meet the deadline. State which costs and release times the change could move. Test the most favorable defensible case first.

## Test what the instrument can see

**How much measurement error would change the decision?** Calculate the smallest bias that would move your estimate across the threshold. Compare it with a run that disables the observer. If the two are close, vary how you measure the work. Sampling twice as often still pays the same cost to mark each function entry. [A rewrite near its CPU budget](PERFORMANCE-STUDIES.md#how-expensive-could-the-measuring-instrument-be)

Complete the sentence “this is a fraction of ___.” A stack taken at a retry limit describes work that reached the limit. An on-CPU sample weights time spent running. A cache hit counter weights each lookup once, including cheap hits. For reuse, follow every occurrence of sampled keys, verify the full context at each use, and price the service a hit could avoid. For memory, establish which objects were simultaneously live and when the allocator actually ran. [Profiler sampling bias](https://plv.colorado.edu/papers/mytkowicz-pldi10.pdf) · [SHARDS key sampling](https://www.usenix.org/conference/fast15/technical-sessions/presentation/waldspurger)

**Would a different caller hit the same limit?** On original GRH, two different operations asked to append a row. Both reached an array size where the old and replacement capacities together consumed the entire budget. The stack identifies who requested the last row. The capacity rule explains why either request would fail in that state. Explaining why billions of rows were still live requires evidence about their producers and lifetimes. Choose the level of explanation that predicts what your proposed change will fix, then test it on a different path into the same state. [Allspaw on contributing conditions](https://github.com/readme/guides/root-cause) · [Peters et al. on predictions across settings](https://arxiv.org/abs/1501.01332) · [GRH observations and one-byte replay](PERFORMANCE-STUDIES.md#test-what-triggered-a-limit)

Keep unobserved work in the estimate. If 8 of 100 CPU-seconds definitely qualify, 72 definitely require different results, and 20 are unclassified, the eligibility range is 8–28 CPU-seconds. Repetition can narrow a confidence interval while that range stays unchanged. If the extremes imply different decisions, improve coverage or change the probe. In a real CSLib prefix, the same open expression evaluated to ordinary equality in one declaration and heterogeneous equality in another. The cost of repeating the source, the share whose results can be reused, and the cost of importing such a result deserve separate measurements. [Manski on incomplete observations](https://www.sciencedirect.com/science/article/pii/S0888613X04001124) · [Kefir's cross-context evidence](evidence/owner-cross-graph-provenance.json)

**Could the trace depth determine your answer?** Count records with no frames. Then shorten the same call chains in analysis and repeat the estimate. On Init, restoring deeper frames changed the visible evaluator share by half a percentage point and the combined evaluation or inference share by almost sixteen percentage points. [Call depth experiment](PERFORMANCE-STUDIES.md#would-a-shorter-trace-change-the-proposed-rewrite)

**Did the compiler move the operation into a caller?** Group the same instruction addresses by outermost and innermost source frame. In Kefir, changing that choice moved the cycle share assigned to two table files from 2% to 31%. Before rewriting the hash, count the extra slots visited and change the bucket mapping while keeping the keys fixed. [Attribution and a direct test of the hash explanation](PERFORMANCE-STUDIES.md#does-a-hot-lookup-mean-the-hash-is-bad)

**Could the slowdown itself explain the metric?** A lower bandwidth reading can come from doing the same transfers over more seconds. Write the numerator and denominator for each run. For a fixed set of verified results, the ratio of read rates equals the ratio of total bytes divided by the ratio of elapsed times. In the [cache layout study](PERFORMANCE-STUDIES.md#which-cost-does-a-cache-line-explain), socket read bandwidth fell 2.31% [0.60, 3.99] while elapsed time rose 2.38% [0.19, 4.62]. The change in total bytes was +0.02% [−1.82, +1.89]. The rate and the time share the same clock. Counting them as independent evidence would make the diagnosis look stronger than it is.

## Intervene on the explanation

**Where else could the same work go?** Count a shared operation at entry and once on each path into it. Make the totals agree in each build, then compare their changes. A proposed saving of 100 calls predicts 100 fewer entries only if the other paths stay fixed. On Init, 792,877 fewer evaluations through one path came with 735,972 more through another. If two changes can redirect the same work, try each alone and both together. Check whether the conclusion survives a change of input. [Worked example with four builds](PERFORMANCE-STUDIES.md#did-the-work-disappear-or-change-callers)

**Would the new policy still see these requests?** An admission changes what stays in memory. That can change future misses, sizes and admissions. Measure where two rules disagree along each execution, then rerun from the same input with just the suspect decision changed. Let later requests follow from that decision. A large difference between the two counts tells you that the events you are counting depend on which rule generated them. Repeating a fixed trace more often cannot resolve that ambiguity. [Two views of the same retention rule](PERFORMANCE-STUDIES.md#does-the-optimization-change-the-trace) · [CausalSim](https://www.usenix.org/conference/nsdi23/presentation/alomar)

**Who created the work, and who happened to pay for it?** Shift a suspected threshold while preserving the input and result. Look for the cost at its predicted new location and compare totals. Moving one table resize reduced the instructions charged to a proof by 94%, while the whole process used only 0.015% fewer instructions. [Where the missing instructions went, with uncertainty](PERFORMANCE-STUDIES.md#move-the-expense-to-another-proof)

Change the proposed cause while preserving the required work. For idle workers, record when a proof first has all its prerequisites, when it becomes visible to a worker, and when the worker starts. Then advance or delay publication of the same legally ready proof. Predict changes to worker start, producer CPU, and the final join. Earlier worker starts with a later finish would favor a different design. Check a case with no early-ready proof, and check that a known change at the awaited boundary is large enough for the instrument to detect. When two changes can affect the same work, try each alone and both together. [Coz causal profiling](https://arxiv.org/abs/1608.03676) · [NIST on factorial experiments](https://www.itl.nist.gov/div898/handbook/pri/section3/pri333.htm)

If the change can move a milestone, compare progress at a common elapsed time as well as at the milestone. A later last read gives the consumer more time to work. At `P` logical CPUs, at most `P × Δt` extra CPU-seconds fit in that additional interval. An increase beyond that bound establishes greater CPU service by the earlier time. To identify the work, count the same required completions there. Likewise, selecting only runs with equal queue depths or cache hit rates can hide an effect of the policy that changed them. Match the input and worker grant before execution and measure the resulting queues and hits. [Eight original Windows runs and the calculation](PERFORMANCE-STUDIES.md#use-independent-evidence-and-comparable-intervals) · [Cinelli et al. on choosing control variables](https://ftp.cs.ucla.edu/pub/stat_ser/r493-reprint.pdf)

**Could two effects be hiding each other?** A smaller record can make an object cheap enough to keep. That object may later trigger a large allocation. Cross the physical representation with the size used to make the retention decision, charging actual storage throughout. Compare each change with the other held fixed. On [CSLib](PERFORMANCE-STUDIES.md#how-can-a-smaller-record-raise-the-peak), restoring just the old decision rule recovered more than the entire increase in charged peak. The smaller records were saving space at the same time.

**Did the experiment change the cause?** Write down the setting, the amount actually delivered, the operation it should change and the verified finish. Test each link separately. In a code layout experiment, quadrupling the training rounds produced fewer retained branch samples. If the first link fails, repair the experiment before interpreting a flat result. If only a downstream link fails, look for competing costs or a different path to completion. [Training and instruction delivery on Intel](PERFORMANCE-STUDIES.md#would-a-faster-instruction-cache-fix-a-frontend-bottleneck)

**What must finish before another operation can start?** A loop can spend most of its instructions on bookkeeping while its speed depends on a few loads. First vary the work per result while keeping its dependencies. Then hold the work fixed and vary how much can run independently. If those tests disagree about the value of reducing instructions, find out which dependencies the application can actually remove. [Two controls for a chain of binding lookups](PERFORMANCE-STUDIES.md#which-work-must-run-in-sequence)

Choose the tool that can distinguish the remaining explanations.

| Unresolved question | First observation | Discriminating check |
| --- | --- | --- |
| Is a late worker blocked, runnable, or waiting for legal work? | Scheduler timeline, proof readiness and final join. Use a Gantt chart to locate the interval. | Compare the same interval on a common clock after varying handoff. Measure useful completions and producer delay. |
| Are cores limited by a shared resource? | For each resource inspect utilization, saturation and errors. Use Intel top-down or AMD IBS on the hot phase. | Hold useful work fixed and vary competing demand. Check the load actually delivered, including CPU service and progress. [Controlled interference](PERFORMANCE-STUDIES.md#verify-the-load-a-controlled-experiment-delivers) |
| Does a cache, queue, SIMD path or compiler change help the operation we care about? | Measure key validity and lifetime, work transferred, input length or emitted code as appropriate. | Exercise the proposed fast path and a nearby case that bypasses it. Count the replacement work, including lookup, synchronization, scalar tails or code growth. |

Use process-local or thread-local observations where possible. Compare the same binary with site clocks off and on. A separately compiled observer can change inlining, layout and cache traffic. When reading another implementation, identify its proof obligations, build policy and input format. Include input-dependent packing and use the other checker's own expected reports. A whole-program speed difference establishes the size of a comparison worth investigating. Test a proposed algorithm *within* an implementation to estimate its contribution there. [USE method](https://www.brendangregg.com/usemethod.html) · [Rust and hardware tool reference](PERFORMANCE-STUDIES.md#follow-rust-code-down-to-the-machine) · [Independent checker comparison](PERFORMANCE-STUDIES.md#compare-algorithms-across-implementations)

**How much of the saving returns if we put one operation back?** Give “explains most” a threshold before measuring. Restore the suspected work in the faster path while keeping its other decisions fixed. Count how often that work actually ran. Compare the restored cost with half the independently measured saving, including uncertainty in both. Ask how far the restored operation could differ from the original before the decision reverses. Confirm wall time separately. [Restoring a strategy across workloads](PERFORMANCE-STUDIES.md#test-how-much-of-the-gap-a-strategy-explains) · [Restoring validation on a cache hit](PERFORMANCE-STUDIES.md#what-happens-if-we-put-the-work-back)

**Test the difference you care about directly.** When two counts rise and fall together, separate error bars can hide the answer. Suppose extra instruction fetches should explain at least half the extra L2 fills. Collect both counts in each run. Within each pair subtract half the change in fills from the change in fetch misses. Put an interval around that difference. State the assumed conversion between events, then try an edit predicted to reverse the effect. [A case where both counts were uncertain but their difference was informative](PERFORMANCE-STUDIES.md#can-a-larger-executable-explain-extra-cache-traffic)

## Confirm the endpoint and audit the decision

1. **Preserve correctness and identity.** Record input, source and executable hashes, compiler and flags, effective allocator, worker grant and resource contract. In a reversed block, [follow the executable through the reversal](PERFORMANCE-STUDIES.md#which-program-actually-ran-first) and verify the raw report belongs to it. Verify true proofs, nearby false proofs, ordered errors, timeouts and limits. Report work and peak-capacity changes even when verdicts agree. Test the ordinary entry point.
2. **Pair the comparisons.** Randomize the starting arm before a comparison and balance the order across blocks. Use fresh processes, shared host conditions and a fixed confirmation size. Run the ordinary endpoint without profiling. Report individual full-suite times, an absolute 95% interval, and the paired interval for a relative change. Keep one concurrent suite as one observation. A long trace gives many samples of one execution. [Rigorous benchmarking with uncertainty](https://kar.kent.ac.uk/33611/) · [Runner and commands](README.md)
3. **Find the link that failed.** Did the change affect its intended operation? Did that lower service? Did the lower service advance the verified finish? If the finish improved by another path, keep the improvement and correct the explanation before applying it elsewhere. Test the prediction on another proof family and on the same tractable input on both hosts to separate workload changes from platform changes. Compare the effects directly across hosts. One precise estimate and one uncertain estimate can still describe similar changes. [Independent evidence with different biases](https://pmc.ncbi.nlm.nih.gov/articles/PMC5841843/) · [Original Windows comparison](PERFORMANCE-STUDIES.md#use-independent-evidence-and-comparable-intervals) · [Cross-host interval](PERFORMANCE-STUDIES.md#did-the-effect-change-between-hosts)
4. **Check the method against future results.** Freeze competing forecasts before unblinding. Include simple controls such as predicting the same elapsed time. Audit disagreements and occasional candidates both screens would discard. Compare missed worthwhile changes, prediction error and machine time under the same confirmation budget. In 38 archived comparisons the first instruction count predicted the second pair's elapsed direction 24 times. Predicting the more frequent direction among *other* parent builds scored 27. On a later ordinary block, the instruction forecast beat a forecast of equal times for one candidate and lost for the other. We also measured a candidate the local screen had left undecided. Its full-suite wall change was −0.27% [−3.26, +2.81]. Keep measuring missed opportunities as well as promoted candidates. [Forecast evaluation](https://robjhyndman.com/papers/forecast-accuracy.pdf) · [Selective labels in decision audits](https://www.cs.cornell.edu/home/kleinber/kdd17-selective.pdf) · [Kefir's screening audit](PERFORMANCE-STUDIES.md#audit-the-screen-against-a-simple-forecast)

Put the decision, its prediction, **local and full-suite** results with units and intervals, correctness, and Windows validation status in each performance commit. Record which rival still fits. That gives the next engineer both a runnable baseline and a reason for choosing the next experiment. [Worked studies, research and profiling commands](PERFORMANCE-STUDIES.md)
