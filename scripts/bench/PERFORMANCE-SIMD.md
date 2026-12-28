# Could eight independent checks share a vector instruction?

**Only under a tight cost limit.** In a replay of 278 fresh Arena checks, pushing similar requests into batches could fit [one minute on the Intel laptop](PERFORMANCE-TARGET.md) if a batch of eight cost at most 1.27 times one scalar call on average. Requiring a closer match left too much work for the scalar tail. The times below are cost models. The production checker still uses the original rules and has no vector interpreter.

[Relaxing the matching rule at the end](#how-cheap-would-each-extra-shape-have-to-be) reduced the proportion of mixed batches to 7.35%. Even if different shapes cost nothing extra, this put one Mathlib worker at 60.12 seconds in one recording. [The next design](#which-design-still-has-room) needs to reduce work inside the checks and bring the last worker in earlier.

An Intel AVX2 vector holds eight 32-bit IDs. Consider a worker with several suspended proof checks. Whenever it needs a comparison, a binding lookup or another operation, it puts the job into that operation’s queue. Up to eight jobs execute the same rule together. [Laine, Karras and Aila](https://research.nvidia.com/sites/default/files/pubs/2013-07_Megakernels-Considered-Harmful/laine2013hpg_paper.pdf#page=4) use queues to collect similar work in a renderer. For a proof checker, the first question is whether enough similar work is ready at once.

## Measure how many lanes can be filled

Record the sequence of entries to the [eleven operations](PERFORMANCE-APPLICATIONS.md#count-each-instant-once) within each frozen declaration, one byte per entry. Keep the original checker in charge of every proof. After the final declaration on each worker, replay its requests in memory. Every request advances one cursor. Each job exposes only its next request, including through recursion. A completed job gives up its place to the next assigned declaration. Keep the active set local to each worker.

1. Group the next requests by operation. Prefer the queue that can supply the most jobs, up to eight. Break ties by operation number then shape. Take jobs in arrival order. Expose their successors only after choosing the entire group.
2. For a second test require a closer match. For a comparison, distinguish both heads as constant, local, delayed or other. For a new value use that same classification. For a multiple application or sequence extension use argument count. For a binding read or memo probe use index or loose range. Cap these numbers at 15. For a binding push distinguish empty parent and typed binding. For the remaining operations use the syntax tag of the argument, subject, first function or suspended expression.
3. Repeat with a stricter rule about dependencies. Whenever a declaration begins with a published graph on its worker, append its requests to the preceding stream. Admit a new stream only at the start of a chain. This tests a design that gives one cursor exclusive use of each graph. It can serialize jobs that would never use the same value.

The replays give the scheduler advance access to future jobs and preserve every hit in the original order. An implementation might have to wait for earlier declarations to establish premises or recompute entries in isolated graphs. Inside a job the model keeps entry order, so an implementation that exposes several independent premises at once could find more parallelism. Queue depth alone cannot settle this question.

## Price a batch and check the longest worker

For each export and operation, multiply [exclusive CPU time](evidence/architecture-slot-service.csv) by batches divided by original calls. A batch costs one original call even when branches diverge. Keep all residual calls, unmatched work, nonworker time and 267 other inputs at full price. Give [Proofiler](README.md#proof-timelines) each export's remaining worker fraction. Treat CPU capacity, recorded gaps and latest worker finish as separate constraints.

Measure dispatch on each worker’s CPU clock, including setup, choosing the next batch, routing, replenishing and counting. Exclude the original check, recording, construction of the stream boundaries and counting the scalar tail. Each next operation fits in a byte. Real vector code would also have to gather operands and store suspended state.

To check the latest finish, use each export's delay to first dispatch plus each worker's modeled time. The two runs do not identify corresponding workers. Within each export, pair longest service with shortest dispatch to minimize the latest finish. Pair longest with longest to maximize it. Take the latest finish over the suite in each case. These bounds assume the original work fraction applies to every worker of an export and that a worker runs continuously once dispatched.

Under the [64 idle CPU-second scenario](PERFORMANCE-TARGET.md#what-would-fit-in-a-minute), let `S` be the original CPU time for the calls put into batches, `V` their discounted cost, `D` measured dispatch CPU time and `F` all fixed costs, including the scalar tail. A batch costing `r` times its assumed price must satisfy

```text
F + D + r × V ≤ 416 CPU-seconds
```

At `r = 1`, the margin as a fraction of the modeled saving is `(416 − F − D − V) / (S − V)`. A negative margin rules out this schedule under these assumptions. In the CSV, a blank limit means even zero would cost too much.

**Check the bytes too.** One extra 64-byte memory transfer per request would consume 353 GiB. Two would use 707 GiB, almost the whole 732 ± 2 GiB per minute at the [observed controller rate](PERFORMANCE-TARGET.md#can-the-same-work-just-run-faster). This rate can change. Measure traffic through the entire check.

## How much time is left for scheduling?

**About 6 ns of CPU time per original request if execution itself gets 4× faster.** The eleven operations account for 958–960 CPU-seconds. With 64 idle CPU-seconds and 140.7 CPU-seconds outside these operations, they have 275.3 CPU-seconds left. Across 5,926,839,792 entries that is **46.45 ns** each, down from 161.7–162.0. At 4× the remaining 5.95–6.04 ns must cover all new overhead. A design that removes requests can spend more on each remaining one.

The [replay](evidence/architecture-packets-counts.csv) started with 1,444,142 jobs on 88 workers. Preserving ownership produced 2,147 chains. The lane count is total calls divided by total batches. The [modeled seconds](evidence/architecture-packets-budget.csv) include eight seconds for unused capacity. Show the range over two timings of the original checks, rounded to tenths. The one replay measures the queue cost once. These ranges describe model sensitivity, with no allowance for uncertainty in dispatch.

| Queues | Active limit per worker | Lanes used | Dispatch CPU-s | Model without dispatch, s | With dispatch, s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Operation | 8 | 2.228 | 281.6 | 83.6–83.9 | 118.8–119.1 |
| Operation | 32 | 5.659 | 257.6 | 47.2 | 79.4 |
| Also shape | 32 | 1.351 | 290.0 | 110.3–110.5 | 146.5–146.7 |
| Also shape | 128 | 3.062 | 265.2 | 64.9 | 98.0–98.1 |
| Also shape | 512 | 5.057 | 227.6 | 48.8 | 77.2–77.3 |
| Operation, exclusive graph | 8 | 1.607 | 285.9 | 101.5–101.7 | 137.2–137.5 |
| Also shape, exclusive graph | 128 | 1.047 | 299.4 | 132.2–132.3 | 169.6–169.7 |

With a limit of 128 and the same shape keys, graph ownership dropped the average from 3.062 to 1.047 lanes. Relax ownership and increase the limit to 512. Even then, taking the fullest queue cost 38.41 ns per request when the model allowed about 15.1 ns for dispatch at that occupancy.

## Push a batch as soon as the eighth job arrives

Test whether maintaining a priority for every queue consumed the available time. Keep one partial batch per key. On the eighth arrival, move that batch onto a stack. Each worker takes its newest full batch and routes each successor to the right queue. Open the next nonempty job only when the stack is empty. With `K` queues, this needs at most `7K + 1` active cursors. If there are no more jobs, pay scalar cost for every remaining request. The replay checks that eight times full batches plus residual calls equals the original count for **each operation on each worker**.

Run once with 11 keys, then with up to 176 keys including shape. Repeat both on the graph chains. To test the sensitivity to admission order, sort independent jobs by decreasing final request count for one extra run with shape. This last policy needs hindsight.

## One policy clears the CPU budget if different shapes cost the same

The [push replay](evidence/architecture-fill-counts.csv) reproduced the same set of per-worker job, chain and operation counts on each export. Both full runs reproduced all 278 outcomes and charges. The [two Proofiler projections](evidence/architecture-fill-budget.csv) use the same 64 idle CPU-seconds as above. The peak column counts active cursors on the busiest worker.

| Queues | Peak | Requests in full batches | Dispatch CPU-s | Model without dispatch, s | With dispatch, s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Operation | 78 | 94.49% | 80.66 | 46.14–46.16 | 56.23–56.25 |
| Also shape | 587 | 84.06% | 73.87 | 57.14–57.17 | 66.37–66.41 |
| Shape, longest job first | 592 | 90.62% | 79.55 | 50.55–50.58 | 60.49–60.53 |
| Operation, exclusive graph | 68 | 0.0020% | <0.01 | 145.35–145.60 | 145.35–145.60 |
| Also shape, exclusive graph | 123 | 0.0003% | <0.01 | 145.35–145.60 | 145.35–145.60 |

**How much can the lanes diverge?** Matching only the operation leaves about 30 CPU-seconds. The average batch could cost at most 1.27 times one original call, including any additional memory traffic and control flow. Matching the shape reduces this risk, but the tail then costs 151–152 CPU-seconds at scalar speed. Even with advance knowledge of job lengths it costs 91–92 CPU-seconds. A policy that takes only full batches can also stall almost immediately on the small number of independent graph chains. Its near-zero queue time reflects how little it did.

## What if one worker gets most of the scalar tail?

Check the assumption of equal savings across a team. Compute each worker's original and remaining service separately using its own operation counts, full batches and tail, with the original mean prices per operation on that export. Divide the unmatched cost evenly. Add that worker’s own measured dispatch time and the export's time to first dispatch. Take the maximum as `per_worker_s`.

For a second sensitivity test retain the recorded spread in service as well. Multiply each original worker time by a replay worker's remaining fraction before adding that replay worker’s dispatch cost and the same start delay. Test all one-to-one pairings within each team. To minimize the latest finish, keep the best maximum so far for each subset of assigned workers. The largest single pairing gives the other extreme. The CSV columns `per_worker_min_s` and `per_worker_max_s` give the latest finish over all teams for these two cases. Actual scheduling could take longer.

The first Mathlib worker started 37.24 or 40.54 seconds after launch in the two timelines. With the operation as the only key, the latest worker would finish at **54.29–57.73 s** with its own counts and dispatch cost. The alternative pairings give 53.59–57.74 s. With shape matching those ranges rise to 58.87–62.27 s and 57.47–62.29 s. Crediting every worker with the same percentage saving would hide part of the tail.

## How reproducible were these measurements?

Each replay uses a separate native O2 diagnostic build of the same checker as `46480df`, with automatic parallelism, 24 codegen units and mimalloc. Observer allocations are outside the managed budget. Each job runs in its normal position. Reordering takes place only on the side recording. Check all input hashes, outcomes, report fields and both charges. The counters have to reproduce the [reference call totals](evidence/architecture-slot-workers.csv) per operation and export.

[Pull](evidence/architecture-packets-local.csv) and [push](evidence/architecture-fill-local.csv) repeated in AB then BA order on Init and Std. Every count reproduced, excluding timers. The paired builds measure the additional cost of recording and simulating **all** policies. Use CPU time spent inside a particular replay to compare dispatchers. On Std, queue costs per packet were 125.78 ± 21.91 ns for pulling with shape and a limit of 512, 98.87 ± 4.73 ns for pushing by operation and 102.45 ± 18.47 ns for pushing by shape. These are 95% Student intervals on two trial means. Compare packets of different widths by their **total** cost across the suite.

## Which boundary would leave time to schedule?

**Try leaving intermediate work on the current worker.** The [staged pipelines of Menon et al.](https://www.vldb.org/pvldb/vol11/p1-menon.pdf#page=5) buffer results at selected boundaries and fuse work inside each stage. Kefir could use two boundaries where it already has a proof obligation. One is checking a dependent argument. The other is comparing two different IDs. Keep substitution, reduction and value access within the current obligation. Pass only operands and a place for the answer to another stage. Never share a judgment across fresh checks.

The [two boundaries](PERFORMANCE-APPLICATIONS.md#count-the-entire-subtree-that-might-disappear) have **349,515,121 + 240,396,859** entries on proof workers, one tenth of the low-level event count. Count recursive entries too. Their subtrees together cover **94.83 ± 0.46%** of worker time. That high fraction includes all the work a replacement still has to do.

| Speed inside those subtrees | Total CPU-s before new overhead | Allowance per entry with 64 idle CPU-s |
| ---: | ---: | ---: |
| 3× | 469.1–471.0 | Already 53–55 CPU-s over budget |
| 4× | 390.4–392.3 | 40.1–43.5 ns |
| 5× | 343.1–345.1 | 120.2–123.5 ns |

For each [`inside_union` capacity row](evidence/architecture-inversion-budget.csv), multiply `fixed_s + eligible_s / speed` by eight, subtract from 416 and divide by 589,911,980. Ranges span four combinations of timelines and sampling periods. The two event streams carry very different amounts of work. Measure divergence and time inside the fused code before spending that allowance. Reusing a type needs its own completed check even if the argument is discarded.

## Do eight similar checks need the same work?

Test [both boundaries on the same inputs](evidence/architecture-stages-counts.csv). Give each call to one of the other nine operations to its innermost active argument check or comparison. On return restore the caller’s counters. Requests outside both scopes keep their original cost. Replay the sequence of entries to those two boundaries, with one cursor per job and the same rule for pushing full batches. Keep processing all nested checks in the replay. This test allows a parent to suspend and resume at no cost, with each child assigned independently to a batch. The dispatcher here is free.

For each batch of eight checks, charge one entry. For each of the nine operations charge the **maximum** count over the eight lanes. For example, if only one lane needs four lookups, the whole batch pays for four lookups. This assumes perfect alignment of the instruction streams for each operation even if the calls occur in a different order or on different sides of a recursive call. It ignores differences within a single lookup. Compare with dividing the same batched work by eight. Both estimates keep scalar tails and all other work at the measured prices.

The `hint` row has advance knowledge of how many helper calls that entry will make, excluding nested checks. Group by boundary and the integer part of log₂(1 + helpers), capped at 15. It cannot be used as a prediction at entry. The separate `longest` row sorts whole jobs by their final number of boundary entries and groups by input shape.

| Queues | Entries in full batches | If perfectly balanced, s | With lane maxima, s |
| --- | ---: | ---: | ---: |
| Boundary | 97.75% | 45.67–45.71 | 86.09–86.21 |
| Also shape | 91.57% | 51.90–51.92 | 82.28–82.44 |
| Shape, longest job first | 94.81% | 48.31–48.36 | 80.08–80.25 |
| Future number of helpers | 92.27% | 51.74–51.75 | 59.73–59.78 |
| Boundary, exclusive graph | 30.45% | 112.44–112.46 | 126.29–126.32 |
| Shape, exclusive graph | 0.003% | 145.35–145.60 | 145.35–145.60 |

These [projections](evidence/architecture-stages-budget.csv) use 64 idle CPU-seconds. The two policies using advance information show why prioritizing large jobs and grouping checks of similar cost are different decisions. Even the future helper count leaves just **1.74–2.18 CPU-seconds**, about three nanoseconds per entry for the scheduler, gathering operands and any additional divergence. A different evaluator that removes helper calls would change the calculation.

The [observer](evidence/architecture-stages-local.csv) counted all 5,926,839,792 requests again, with the same verdicts, charges and per-worker totals. Two reversed pairs on Init and Std repeated all counts. On Std, recording and replaying the six policies added 31.2% [7.7, 59.8] CPU and 44.4% [23.9, 68.2] peak RSS, with 95% paired log intervals. These costs belong to the measurement.

## How cheap would each extra shape have to be?

Return to the eleven operations. With the [same inputs and checks](evidence/architecture-mix-counts.csv), count the distinct shapes in each batch. Two controls repeat the original push policies. In `relax`, after the last job has started and no full batch remains, regroup the partial batches by operation alone. Continue sending full batches until no more can run. In `judgments`, first drop the shape constraint only for value operations. Retain it for argument checking, inference and comparison until the next stall. Finally, finish the remaining requests at scalar cost.

Suppose one full batch can share the first shape's entire cost. Each additional shape costs a fraction `a` of an original call to that operation on that export. The [cost model](evidence/architecture-mix-budget.csv) adds up the prices of additional shapes as `additional_shape_s`. Multiply this number by `a` and subtract from the spare CPU budget. A shape distinguishes possible work. Two syntax tags can share code, and two identical tags can still branch in different directions. The calculation is a test of sensitivity to divergence.

| Policy | Requests in full batches | Batches with multiple shapes | Model if extra shapes are free, s | At one call per shape, s |
| --- | ---: | ---: | ---: | ---: |
| Operation | 94.49% | 95.23% | 56.37–56.39 | 91.58–91.65 |
| Shape | 84.06% | 0% | 66.28–66.32 | 66.28–66.32 |
| Relax once | 91.23% | 7.35% | 59.85–59.88 | 62.53–62.55 |
| Relax in two steps | 90.85% | 6.67% | 59.95–59.97 | 62.07–62.09 |

These estimates include dispatch and 64 idle CPU-seconds. Each row uses one full diagnostic with two reference timelines. With just the operation as key, the average packet contained **3.70 shapes**. The allowance per extra shape was 10.2–10.3% of an original call. With one relaxation it dropped to 4.6–5.4%. Even at zero extra cost, that policy’s last worker reached **56.70–60.12 s** using its own counts, or 55.52–60.13 s over alternative pairings.

**The margin is too small to call a win.** The two control policies exactly reproduced the earlier counts. Their measured dispatch costs changed by +1.16 and −0.72 CPU-seconds in this rerun, which also counts shapes. The one-step policy has only 0.98–1.17 CPU-seconds to spare. On [two reversed pairs on Std](evidence/architecture-mix-local.csv), that dispatcher cost 99.26 ± 12.94 ns per packet, a 95% Student interval. The full diagnostic and both small checks again reproduced all verdicts and charges.

For a more demanding test, price one call per shape. With one relaxation the dispatcher would have **59.79–59.91 CPU-seconds** available, compared with 80.16 measured. Even a 25% cut would leave almost no room to save and reload suspended checks. An online implementation also needs to respect declaration release times and preserve already validated premises.

## Which design still has room?

**Reduce the work each lane needs before trying to fill every lane.** The [joint model](PERFORMANCE-APPLICATIONS.md#what-if-one-side-improves-much-more) gives 55.53–55.59 s if both value operations and judgments cost a quarter as much and the schedule loses 64 CPU-seconds. Keeping the recorded gaps gives 61.40–64.00 s. The longest worker including launch needs 56.04–59.49 s even assuming continuous service. Near the slower end, half a second of delay could erase the remaining margin on that worker.

The [argument slot prototype](PERFORMANCE-APPLICATIONS.md#did-passing-the-argument-directly-eliminate-the-lookup) put the caller's bindings in reach and still made more inference and conversion requests. To revisit [compiled rules](PERFORMANCE-TARGET.md#what-would-make-a-large-change-plausible), first change which operands get constructed. Carry a checked producer's result and a consumer's domain into the same loop. Compare the two substitutions directly through nested applications and reductions. Use the same suspended value ID if a binder escapes. Share one instruction across operands already in that loop where possible, so obtaining the operands needs no queues of unrelated declarations. Every argument still needs independent type evidence.

Build the declaration plan during the fresh check. Count setup, every return to the ordinary evaluator and all the helpers that moved into the loop. Use [the adverse examples](PERFORMANCE-DISCOVERY.md#are-two-paths-still-sharing-the-right-work) and take a time sample under the whole replacement on each export. At a 4× target the spare time beyond that model is only **35–36 CPU-seconds**. Returning 50 CPU-seconds of original work to scalar speed would cost 37.5 CPU-seconds before setup. That would already miss. These limits are specific to this schedule and the two recorded service distributions.
