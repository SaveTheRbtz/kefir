# Which parts of a proof check have to disappear together?

**On this Intel laptop, even making value construction and access free leaves 76 seconds of work at full occupancy.** Making all the other observed typing and conversion work free leaves 79 seconds. Look for an algorithm that removes both the logical steps and the data movement those steps require.

The [production target](PERFORMANCE-TARGET.md) is 60 seconds for 278 fresh checks. The most recent production measurement here is **148.21 ± 3.49 seconds** at `46480df`. Each check reads the original input and starts with an empty proof environment.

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
