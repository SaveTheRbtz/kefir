# Evaluation cache experiments

**Use the vector length to reset the evaluation table and a uniform byte pattern for vacancies.** The selected change, `eda8967`, retired 0.740% fewer user instructions [0.738%, 0.743%] across 278 fresh Intel Arena checks. Its elapsed change was −0.18% [−1.78%, +1.45%]. The observed timing and resident memory differences remain inconclusive.

This table belongs to the worker's evaluation graph. The [temporary expression study](PERFORMANCE-REGIONS.md) found no mid-check collections on Arena. Here the question is how much work can be removed when building and retiring a worker's private graph. The [shared declaration tables](PERFORMANCE-SHARING.md) stay immutable.

## Can a checked application supply its operand?

**Share a suspended argument with its evaluated result inside one graph.**
[This change](../../src/check/environment/kernel/eval.rs) shipped as
`12f68c7` (B). It requires the same source, universe instance and bindings
read by the source. An incomplete read mask requires the same environment.
The caller still checks the argument against the current domain.

[Four blocks](evidence/application-eval.csv) compare each variant with the
standard worker A at `208a716`. B took 145.76 s against 148.46 s.
It retired fewer instructions but pulled more lines into L2. The elapsed
interval includes zero. C keeps the evaluator and its leaf lookup out of
line. D combines B and C and packs the operand and its checked type into
the existing 20-byte inference entry. E only passes the borrowed source
row through inference.

| Change | Wall | User instructions | L2 line fills | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| B vs A | -1.81% [-4.12, +0.56] | -0.691% [-0.692, -0.689] | +2.01% [+1.87, +2.15] | +0.07% [-8.25, +9.14] |
| C vs A | +0.88% [-2.02, +3.87] | +0.917% [+0.915, +0.918] | -1.02% [-1.56, -0.49] | +0.21% [-3.84, +4.44] |
| D vs A | -0.57% [-3.30, +2.24] | -0.418% [-0.419, -0.418] | -2.98% [-3.68, -2.29] | +1.49% [-5.16, +8.60] |
| E vs A | +0.98% [-3.02, +5.14] | -0.051% [-0.052, -0.049] | +1.12% [+0.81, +1.43] | -1.77% [-6.63, +3.34] |

The [cache counters](evidence/application-queries.csv) show why the hit
rate alone can mislead. On Std, D reached the full evaluation table 25.45
million times, down from 32.14 million on A. Its hit rate fell from 53.6%
to 44.2%. The direct table grew from 512 bytes to 2 KiB per attempt and
handled 27.01 million probes, up from 16.07 million. These are separate
single passes with counters enabled.

### Does the stored operand pay for itself?

[Rebuild and train B and D again](evidence/application-rebuild.csv).
The second set ran four blocks with a third schedule P. It uses the D
binary. Once small files run out, idle slots pool their 8 MiB input
allowances and start the smallest remaining files that fit. This limits
input bytes. Resident memory also depends on the work each file causes.

| Change | Wall | User instructions | L2 line fills | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| D vs B, first builds | +1.26% [-2.12, +4.76] | +0.274% [+0.273, +0.276] | -4.89% [-5.48, -4.31] | +1.42% [-1.89, +4.84] |
| D vs B, rebuilds | -1.06% [-6.52, +4.73] | +0.275% [+0.274, +0.276] | -3.01% [-3.62, -2.40] | +0.38% [-4.89, +5.93] |
| P vs D, rebuilds | +0.38% [-4.83, +5.87] | -0.0005% [-0.0013, +0.0003] | +0.26% [-0.39, +0.92] | +2.16% [-3.46, +8.11] |

D consistently reduced L2 line fills and increased instructions.
Neither build pair resolved the elapsed change.
Keep the simpler B. All four P runs started four more files before the
first of the two foreground processes finished. That moved work earlier
without demonstrating a shorter suite. Keep the existing schedule.

### Where did the CPU time go?

[Proofiler](evidence/application-trace.csv) recorded each schedule once,
separately from the timings. Startup lasts until the first observed proof
worker on either initial foreground export. Shortfall counts idle CPU time
with too few running or ready checker threads to fill the machine. The gap
includes all unused capacity, even when another thread was ready.

| Build | Startup (s) | Startup shortfall (CPU-s) | Total shortfall (CPU-s) | Total gap (CPU-s) |
| --- | ---: | ---: | ---: | ---: |
| A | 11.61 | 37.968–38.007 | 61.98 | 95.19 |
| D | 11.61 | 40.421–40.442 | 64.363–64.365 | 86.091–86.096 |
| P | 13.21 | 33.298–33.333 | 53.048–53.050 | 82.597–82.599 |

P recorded less shortfall during startup, but the first proof worker on
either large export started 1.60 s later than in the D capture.
These ranges bound [missing final switches](https://github.com/SaveTheRbtz/kefir-proofiler/tree/182792e#inspect-a-linux-capture-with-a-missing-final-switch).
Startup also allows one microsecond per clipped dispatch or preemption for
display rounding. They describe uncertainty within each trace. D is from
the first build set and P from the second. The paired timing runs isolate
the schedule. Their `cpu_gap_s` is eight times elapsed less child CPU time,
which includes wrapper service and cannot distinguish ready threads.

All 32 timed runs checked 278 fresh exports with 162 accepts and 116
rejects each. Brackets give paired 95% Student intervals on log ratios
within a build set. The i5-10210U used automatic workers, mimalloc, native
O3, fat LTO and synthetic PGO. The second set includes the [level ID guard](../../src/syntax/levels.rs),
which folds away at 16 GiB. The first set shares A on Arena, with a
single row per observation. Init and Std used separate controls for E.
The `front` group uses separate Std runs with instruction delivery counters.
Arena RSS sums checker processes sampled every 100 ms. Local peaks use
the process high-water mark. Managed peaks are per export. Charges repeated per variant. Versus A, B changed work on 78
exports. Of 26 managed peaks that changed, 11 fell and 15 rose.

## Which changes survived the full comparison?

Each of the 18 runs checked all exports and returned 162 accepts and 116 rejects. The three builds ran in the same blocks. The [raw observations](evidence/memo-arena.csv) cover four blocks for time and RSS and two reversed blocks for counters. Brackets give paired 95% intervals on the change. A negative change means a reduction.

| Full suite | Parent | Reset, change [95% CI] | Split and shared probe, change [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 146.93 | 146.66 (−0.18% [−1.78, +1.45]) | 146.18 (−0.51% [−2.24, +1.25]) |
| Checker CPU (s) | 1094.84 | 1090.98 (−0.35% [−1.16, +0.47]) | 1089.54 (−0.48% [−1.06, +0.10]) |
| Peak RSS (GiB) | 13.409 | 13.470 (+0.46% [−6.22, +7.62]) | 13.376 (−0.23% [−7.02, +7.06]) |
| Median RSS (GiB) | 9.004 | 8.957 (−0.52% [−2.66, +1.67]) | 9.022 (+0.19% [−2.53, +2.98]) |
| User instructions (billion) | 1652.718 | 1640.484 (−0.740% [−0.743, −0.738]) | 1693.195 (+2.449% [+2.447, +2.451]) |
| L2 fills (billion) | 62.556 | 60.408 (−3.43% [−5.88, −0.92]) | 58.561 (−6.39% [−11.11, −1.41]) |
| Loads missing L3 (million) | 3450.36 | 3462.49 (+0.35% [−2.11, +2.87]) | 3374.53 (−2.20% [−4.04, −0.32]) |
| Branch misses (million) | 14753.93 | 14760.60 (+0.05% [+0.02, +0.07]) | 14635.06 (−0.81% [−1.97, +0.37]) |
| Socket reads (GiB) | 1400.1 | 1384.3 (−1.12% [−9.43, +7.95]) | 1347.0 (−3.79% [−19.45, +14.91]) |
| Socket writes (GiB) | 423.2 | 423.2 (−0.01% [−6.21, +6.60]) | 417.8 (−1.27% [−12.35, +11.21]) |

The [reset](evidence/memo-ledger-B.csv) preserved every work charge. Managed capacity fell by 32 bytes on 31 exports and 256 bytes on 11, with no other changes. The [split table](evidence/memo-ledger-C.csv) saved 938.3 MiB of managed capacity on Mathlib. It also raised 15 peaks, including 96 MiB on Init, and changed work on six exports. It retired more instructions on every large input. It has no established advantage in elapsed time or physical memory. Keep the single table.

The [eight largest exports](evidence/memo-groups.csv) all retired fewer instructions with the reset. Mathlib accounted for 6.98 billion of the 12.23 billion saved, a reduction of 0.83% [0.82%, 0.85%] on that file. The remaining 270 exports together saved 0.80% [0.75%, 0.86%]. The runner started two foreground jobs and six background jobs. On the selected build the last checker report arrived an average of 4.10 s [3.28, 4.92] after Mathlib finished.

**Can balancing alone reach 60 seconds?** Divide checker CPU time by elapsed time. The selected build used an average of 7.44 [7.38, 7.50] logical CPUs out of eight. Holding the same CPU demand and service rate, perfectly filling all eight gives 136.37 s [135.99, 136.75]. An algorithm that reduces CPU demand or hardware stalls has much more room to improve the result. These are intervals on means over the four direct runs. The model allows no interference change from moving work.

The selected image also passed 56 default and 59 all-feature Rust tests, 354 differential cases, 310 policy checks, six CLI controls and nine comparisons with Wasm. The reset test fills old capacity with new keys and probes both sets. The [Zen 3 comparison](../../README.md#zen-3-benchmarks) reports measured revisions separately. This study makes no transfer claim for the Windows proofs.

## Did Std predict the suite?

| Std | Parent | Reset, change [95% CI] | Split and shared probe, change [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 6.59 | 6.59 (−0.05% [−5.25, +5.44]) | 6.51 (−1.27% [−2.60, +0.07]) |
| Checker CPU (s) | 34.48 | 34.30 (−0.54% [−2.57, +1.52]) | 34.23 (−0.75% [−1.09, −0.40]) |
| User instructions (billion) | 59.028 | 58.634 (−0.667% [−0.672, −0.661]) | 60.342 (+2.226% [+2.221, +2.232]) |
| L2 fills (billion) | 2.124 | 2.017 (−5.01% [−6.49, −3.51]) | 1.948 (−8.28% [−10.81, −5.68]) |
| Loads missing L3 (million) | 113.54 | 113.57 (+0.03% [−0.40, +0.46]) | 111.19 (−2.07% [−2.69, −1.45]) |
| Branch misses (million) | 553.76 | 553.94 (+0.03% [−0.15, +0.22]) | 544.21 (−1.72% [−2.00, −1.44]) |

## What does a load miss tell us?

On the full 278-export parent run, four instructions reading the value word in a 20-byte evaluation slot accounted for about 15.2% of sampled last-level load misses. Two sites were in `thunk_general` (6.34% and 2.39%), one in `small_application` (3.40%) and one in `eval` (3.05%). Each site used a five-word stride and compared the last word with the vacancy marker. These are shares in one profile. They include hits, collisions and empty buckets. They cannot tell us what fraction of runtime would disappear if the table fit in cache.

There are at least three ways to change this load. We can put more entries on a cache line, arrange for fewer entries to be read, or give the compiler fewer copies of the probe loop. To distinguish these effects, measure slot visits, moves during growth, and hardware events on the same exports. [ClickHouse on choosing key representations](https://clickhouse.com/blog/hash-tables-in-clickhouse-and-zero-cost-abstractions) · [Locality in open addressing](https://arxiv.org/abs/2607.16390) · [Growing subtables independently](https://arxiv.org/abs/1705.00997)

## Hold the requests fixed

The [evaluation table](../../src/check/environment/kernel/table.rs) uses linear probing and never evicts an entry during an attempt. The first key word is a reversible transformation of a source ID given the remaining words. It determines the home bucket. Equality requires every word.

In a separate diagnostic, replay the parent's operations into seven tables alongside the real one. Each follows the graph through retention and starts empty on reset. Compare every hit or miss with the checker. Also verify the original table size and vacant index in the single-table replay. Never return a replay value to the kernel. This fixes the request stream even when the tested layouts would change whether a proof graph fits the retention budget.

| Parent requests | Lookups | Hits | Slots visited | Old slots scanned on growth | Entries moved |
| --- | ---: | ---: | ---: | ---: | ---: |
| Init | 18,179,065 | 9,385,339 | 29,191,475 | 17,025,792 | 5,319,574 |
| Std | 31,800,053 | 17,150,500 | 65,991,433 | 29,999,712 | 11,928,833 |
| Cedar | 46,241,095 | 24,983,423 | 92,990,289 | 44,451,376 | 16,862,951 |

Split off ordinary keys that fit 24 bits for each binding word and 14 bits for the universe instance. The two tag bits complete the 64-bit suffix. Preserve the original 32-bit hash word. Wide entries still have all four key words. Test the same partition with 20-byte entries throughout. On these three traces **every ordinary key fit**. The simpler partition on the ordinary versus packed binding tag made identical decisions.

| Change on that partition | Visits | Old slots scanned | Entries moved |
| --- | ---: | ---: | ---: |
| Init | −3.95% | +49.20% | +49.18% |
| Std | −19.38% | −0.04% | −21.44% |
| Cedar | −13.81% | −3.95% | −20.90% |

These [replay counts](evidence/memo-replay.csv) are exact for one observed stream per input. The other partitions test zero binding words (`closed`), a zero last word (`zero`), the high bit of the bucket hash (`uniform`) and ordinary tags 0 and 1 (`low`). For example, the hash split saved **25.49%** of the visits on Std, more than the key split. It also scanned **13.69%** more old slots. A table doubles at half load below 2²¹ slots and three-quarter load from that size. Two independently growing tables can reach different points on this curve. The line-span column models contiguous 20-byte rows at a 64-byte-aligned base, including the last visited row. It is not a hardware counter.

## Let retention and code generation change

On Std in `screen4`, keeping both halves at 20 bytes (`pad`) reduced user instructions by 0.84% [0.838%, 0.842%] and L2 fills by 4.12% [3.50%, 4.74%] versus the parent. Using 16-byte entries where possible (`narrow`) saved 63,008,176 more managed bytes versus `pad` but **increased** instructions by 1.38% [1.38%, 1.39%]. Charged work differed by 1,467 units between those builds. The size change can alter later requests.

A second design (`spill`) kept the original bucket order. Each 16-byte entry either contained the complete key and value or indexed an eight-byte extension holding the binding words. The managed peak fell by 81.6 MiB on Std and 32 MiB on Init. Instructions rose 1.72% [1.72%, 1.73%] and 1.90% [1.89%, 1.90%] respectively. Elapsed time changed −1.11% [−3.80%, +1.65%] and +1.18% [−0.52%, +2.91%].

A third design (`sharedprobe`) compiled `probe_source` once. In [four paired Intel top-down blocks](evidence/memo-topdown.csv) on Init, the frontend-bound share fell from 33.21% to 32.04%, −1.17 percentage points [−1.89, −0.45]. Undelivered micro-ops fell 5.09% [0.71%, 9.27%]. Total slots changed +0.14% [−5.67%, +6.30%]. Use the [two event groups](PERFORMANCE-STUDIES.md#would-a-faster-instruction-cache-fix-a-frontend-bottleneck) with the same denominators. The last two counts in the supply group are undelivered micro-ops and cycles delivering none. In the branch group they are issued micro-ops and any-thread recovery cycles.

Combining `sharedprobe` with `narrow` (`dual`) exposed a reversal. Across four paired blocks it finished Std 2.58% faster [1.19%, 3.94%] and saved 101.3 MiB of managed capacity. On Init it finished 1.17% slower [0.30%, 2.04%] and added 96 MiB. L2 fills fell in both cases.

On Cedar, reserved for the comparison with shared code, six paired counter runs of `dual` took 1.66% less time [0.61%, 2.71%] with a 50.2 MiB smaller managed peak. They retired 1.68% more instructions [1.68%, 1.69%]. The separate four-block confirmation on Std found 8.28% fewer L2 fills [5.68%, 10.81%] and 2.23% more instructions [2.22%, 2.23%]. Direct elapsed time changed −1.27% [−2.60%, +0.07%]. The full workload tests which effects dominate.

Testing the first key word separately gives a cheap way to rule out a collision. In the first probe loop inspected in `thunk_general`, copying a slot into a Rust local caused the compiler to load its key before that test. Borrowing the slot let the test precede the rest of the comparison. With the value word first (`borrowed`), Std instructions fell 0.40% [0.40%, 0.41%]. Elapsed time changed −0.85% [−2.18%, +0.49%] on Std and +1.33% [−4.89%, +7.96%] on Init.

## Which buckets need clearing?

The parent used a separate logical size, kept the backing vector at its high water length, and filled the previous logical prefix with vacancies at reset. A second vector had no users after migration moved in place. The alternative (`vecfill`) makes the [vector length](../../src/check/environment/kernel/table.rs) the only extent a probe may visit. At reset, clear the vector, retaining its allocation. Initialize buckets as they become addressable. Growth first reserves both logical sizes, exactly as before. Each snapshot header loses 32 charged bytes. No slot or key shrinks.

A vacant bucket has no key. Set every word of it to `u32::MAX` and check just the value for vacancy. On the measured target `Exact::insert_probed` contains two calls to `memset` for the initial range and the extension. With only the extent change (`vecmemo`) there were none. Inspect with `nm -CS` and `objdump -d -Mintel`. In the four-way screen on Std, changing only the fill lowered instructions by 0.22% [0.22%, 0.23%], changing only the extent lowered them by 0.41% [0.40%, 0.41%] and combining them lowered them by 0.67% [0.67%, 0.67%]. The two separate L2 changes overlap. Adding them would overpredict the combined result.

A constant-time reset can defer the same initialization to the next operation. Count initialized buckets over the life of each allocation. The parent pays for the largest extent plus every reset prefix. The new version pays for each extent reached after a reset, including the first use. The difference is the high water length minus the final logical extent at disposal. A vector that reaches its largest extent on the last attempt avoids no fills.

On the [recorded requests](evidence/memo-initialization.csv) the number of buckets filled fell by just 2,016 of 17,163,248 on Init, 5,952 of 30,261,504 on Std, and 23,296 of 45,065,152 on Cedar. These are counts on the original trace. The small change in total bytes rules out a proportional reduction in fill volume as the explanation for a 5% L2 change. It leaves open the effects of timing, code placement and how the compiler executes the fills.

## How much of a function application could be reused?

For `((f a) b)`, the evaluator first finds `f`, prepares both arguments and applies them in order. If `f` is already a constant or local variable, this adds argument cells. The step preserves the head. Compare a later call `((f a) c)`. If the prefix really is identical in this graph, the evaluator could recover the prefix from the previous application and prepare only `c`.

To estimate that opportunity, follow each [short application](../../src/check/environment/kernel/eval.rs) with at most eight arguments in a separate diagnostic. Look for the longest matching proper prefix with at least one argument. Publish prefixes only after successful evaluation with an initially neutral head. For every width, map the prefix's source slot to one bucket by multiplying by `0x9e3779b1` modulo 2³², XOR with the high half and mask. In addition to that source ID, compare the normalized universe instance and either the original environment (zero when closed) or the initial key from `source_memo_key`. Reset with the evaluation table and keep its retention decisions. The [shadow counts](evidence/memo-prefixes.csv) include four widths and a second policy that stores only the prefix before the last argument.

| Input | Short applications | Match with 256 slots, environment | Match with 256 slots, binding key | Binding match leaving two arguments |
| --- | ---: | ---: | ---: | ---: |
| Init | 7,753,203 | 1,800,859 | 3,111,489 | 1,971,677 |
| Std | 12,390,062 | 2,563,378 | 4,552,473 | 2,518,639 |
| Cedar | 17,709,706 | 4,074,419 | 6,512,165 | 3,545,830 |

This is one observation per input. Count the kinds of arguments in the matched prefix. On Std, of 9,287,008 arguments in the binding-key matches, 3,526,883 were straightforward variable reads and 3,579,409 were sorts or constants with a dedicated leaf cache. Avoiding one of these and avoiding a nested application can have very different costs. Nested observations overlap. The replay never returns a result or changes the original charge.

### Run the proposed shortcuts

The following screens compare to `vecfill`. Keep each test table in the current kernel attempt. On a hit require equality of the full selected key, retain the head and cells owned by that graph, and prepare the remaining arguments in source order. No result can pass between proof workers. The scope and slot selection here can give different request counts from the replay.

* `siblings` uses 32 entries, an environment key and one remaining argument. `fork2` uses 256 entries and two remaining arguments. `mask2` also uses two but switches to the binding key. All three reuse a prefix of an earlier result's argument list.
* `ends` repeats the two-argument binding-key experiment with space to remember the original head value and arity. `samespan` recovers the old prepared argument IDs and submits the entire sequence under the original head, keeping the application charge of `ends`. `rerun` passes those IDs through the ordinary full application, with its usual charge.

A shorter suffix changes how Kefir looks for a previously built application. The [sequence index](../../src/check/environment/kernel/values.rs) uses the supplied base and argument list to find a candidate, then checks the head, prior cells and every argument. Identical results can get distinct identities when built by different routes. A new identity can affect every later cache using that ID.

On Std, `siblings`, `fork2` and `mask2` changed elapsed time by +2.36% [+0.75%, +4.00%], +2.67% [+1.54%, +3.81%] and +4.79% [+2.65%, +6.97%] respectively. The last design reduced the work charge by 1.26% while raising instructions 3.97% [3.97%, 3.97%].

To test the role of the sequence lookup, keep the table at 256 entries of 32 bytes. The following are four paired blocks on Std. Each change compares against the same `vecfill` baseline.

| Lookup | Peak managed change (MiB) | Work change | Instructions, change [95% CI] | Elapsed, change [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Short suffix (`ends`) | +296.5 | −1.26% | +4.420% [+4.415, +4.425] | +3.84% [+2.40, +5.29] |
| Full sequence, short charge (`samespan`) | +79.9 | −1.84% | +2.46% [+2.46, +2.47] | +2.08% [+0.43, +3.76] |
| Ordinary full application (`rerun`) | −1.7 | −1.51% | +2.450% [+2.446, +2.454] | +1.61% [−0.73, +4.02] |

Comparing the first two directly, the full sequence ran 1.69% faster [0.41%, 2.96%]. Restoring the ordinary application changed the peak again. On Init that last design raised managed memory by 16.4 MiB and retired 2.78% more instructions [2.77%, 2.78%]. These changes affect both the graph and when it can be retained. They do not isolate a count of duplicated values.

### Could inference reuse a checked prefix?

Run a second replay in the [type checker](../../src/check/environment/kernel/infer.rs). Store the source slot, level instance and environment for previously checked proper prefixes of calls with up to eight arguments. Scope entries to one attempt. The other key discards a suffix of unused innermost bindings using the source mask and the same eight-link limit as ordinary inference. Preserve all remaining type annotations. Look up prefixes when entering a call. Publish them once it succeeds. Count entries into five methods during the part a hit would omit. Merge nested intervals so that each observed entry counts at most once per method and model.

With 256 entries and the reduced scope, matches on Std covered 8.12% of all calls to `infer`, 6.63% of `check_expr`, 3.30% of `eval_node`, 1.15% of `thunk`, and only 0.14% of `small_application`. All five methods can call each other. Each percentage uses its own denominator. [Original counts and alternative keys](evidence/memo-inference.csv)

Test just the case where the next function type is already a known syntactic Pi. Cache its closure after the preceding arguments pass checking. Only ordinary checked calls with level instance zero, no formation or external context and no active markers are eligible. Check the remaining arguments as before. Compare 256 slots keyed by the original environment (`piraw`), by the reduced scope with two arguments left (`pitwo`), and by the reduced scope for all proper prefixes (`pihead`).

The experiment exposed another change in the request stream. On Std, `piraw` lowered charged work 0.45% and instructions 0.26% [0.26%, 0.27%]. The L2 fill count rose 7.15% [6.06%, 8.26%]. On Init it rose 7.11% [6.22%, 8.00%]. Even though the reduced scope found more matches on the original stream, `pihead` increased work about 0.95% on each input. Its elapsed changes on Std and Init were −1.58% [−6.81%, +3.95%] and +1.55% [−1.64%, +4.84%]. None of these three designs demonstrated a reliable speedup on either input.

These are exploratory controls on specific traces. A match in replay establishes a possible place to intervene. It cannot predict the cost of building the index, the resulting graph identities, or which later work will fit in memory.

## Would sharing more source expressions balance the work?

[Gruszka](https://github.com/jasisz/gruszka#readme) groups related declarations by namespace. Each [Kefir worker](../../src/check/environment/frozen.rs) must still advance through the original export in order. Is there enough locality left to gain by changing which worker gets the next job?

Record the input frontier, immediate name prefix, original worker and work charge of each job. Compare the current two ranges per worker with a replay that prefers the previous worker for the same prefix. For a new prefix or when that worker would exceed the mean input weight, use the least loaded worker, breaking ties by worker index. As in the current partition, weight a job by the advance in expression frontier plus 32 times the advance in declaration ordinal. Keep file order on every worker.

| Export | Jobs | Distinct (source, worker) pairs, change [95%] | Busiest worker’s charged work / mean, original → replay |
| --- | ---: | ---: | ---: |
| Init | 51,821 | −7.05% [−7.76%, −6.34%] | 1.48 → 1.93 |
| Std | 91,157 | −5.49% [−6.05%, −4.93%] | 1.30 → 1.71 |
| Cedar | 127,627 | −3.91% [−4.28%, −3.54%] | 1.33 → 1.28 |
| CSLib | 365,385 | −6.15% [−6.40%, −5.89%] | 1.09 → 1.10 |

[Job totals](evidence/memo-placement.csv) fix the charge of each job to the one observed on the original schedule. This is a load model. Running a different schedule can change those charges. One range per worker is a second control. On Std the original maximum assigned input weight exceeded the mean by only 1.43%. Making that difference even smaller did little to guarantee even service.

A source ID alone cannot justify sharing a result. Consider just those memo queries where the source ID is the only nonzero field allowed. The decrease in distinct worker copies for that subset divided by **all** sampled lookups on Std was 0.060% [0.039%, 0.104%]. One copy can be expensive to rebuild. These counts give neither a time estimate nor permission to reuse a judgment across worker environments.

Sample source IDs at worker memo lookups by taking `h = source.wrapping_mul(0x9e3779b1)` in 32 bits. Keep the source if the top six bits are zero and the ID precedes the job's expression frontier. Group by the next five bits. Resample [32 groups](evidence/memo-strata.csv) with replacement 5,000 times using Python’s `Random(531).choices`, separately for each input. Recompute each ratio and take sorted elements 125 and 4,874, counting from zero. The intervals describe variation across sampled sources on one trace. Work ratios are exact for that replay. Keep the current scheduler.

## Why did four OpenAI proofs reach the work limit?

The four [published solutions that declined on Zen 3](evidence/zen3-math.json)
all reached the same
`ME.counts` declaration. Reproduce one with
[`TranscendentalExpExp`](windows/published.json) on Intel. The one-worker
diagnostic observed 163,151 repeated operand fingerprints among 164,344
decimal multiplications costing at least 2¹⁸ units. Fingerprints indicate
possible reuse. The checker never trusts them.

The [arithmetic store](../../src/check/environment/kernel/natural_store.rs)
used to evict at 256 results even with less than 1 MiB of its 16 MiB occupied.
Recomputing discarded operands could reach the 32-level replay limit
and send checking to the syntax evaluator. Two independent changes each
allowed the proof to finish at the original work limit. Replacing recursive
replay with a charged explicit stack took 1.685 trillion units. Keeping
the recursion limit and letting the store grow past 256 took 1.667 trillion.
At 4,096 entries the latter held 8,103,416 bytes of payload. These are
single observations of resource charges, distinct from CPU instructions.

The [cache counters](evidence/natural-hits.csv) also explain why choosing
an eviction policy on that proof alone would have been misleading. The
serial control evicted 3,087 results before refusal. With eight workers,
both SIEVE and indexed LRU finished with 29,326 hits and no evictions.
The largest store held 5,501 entries and the maximum charge was
10,797,632 bytes. The original counter measured payload only. The new
counter includes the index.

Arena's `perf/gf3-matrix-product` filled the store. The control
missed six times in 98,266 probes. [SIEVE](https://www.usenix.org/conference/nsdi24/presentation/zhang-yazhuo)
with a second chance for powers missed 772 times. A variant that
protected powers within a quarter of the allowance hit the work limit. The [indexed list](../../src/check/environment/kernel/natural_store.rs)
keeps exact recency and restores six misses. Each hit can move one slot
directly. Victim selection skips at most the original 16 preferred
powers and one pinned operand. The depth limit still applies on a miss.

[Fresh Intel measurements](evidence/natural-family.csv) use eight logical
CPUs, native O3, synthetic PGO and fat LTO. All six orders ran on
`TranscendentalExpExp` for the standard checker at `a5ab9f0` (A),
protected SIEVE (B) and second-chance SIEVE (C). Indexed LRU at `c19d32b` (D)
ran separately four times. These are arithmetic means ± 95% Student
intervals.

| TranscendentalExpExp | Declarations | Result | Wall (s) | User instructions (G) | Peak RSS (GiB) |
| --- | ---: | --- | ---: | ---: | ---: |
| A | 137,652 | work decline | 109.44 ± 1.49 | 545.637 ± 0.004 | 4.316 ± 0.042 |
| B | 137,799 | accept | 18.90 ± 0.59 | 168.489 ± 0.002 | 3.993 ± 0.109 |
| C | 137,799 | accept | 19.33 ± 1.21 | 168.490 ± 0.003 | 4.068 ± 0.053 |
| D | 137,799 | accept | 18.75 ± 1.36 | 168.491 ± 0.002 | 3.998 ± 0.088 |

A measures time to refusal. Each of the three related exports ran once
per build. A declined all three. B, C and D checked them. All four
solutions share the failure site.

[Four paired checks](evidence/natural-local.csv) of the matrix product
in AD, DA, DA, AD order took 1.001 ± 0.023 s in A and 0.962 ± 0.011 s
in D. Paired wall change was −3.88% [−5.93%, −1.78%], instructions
−3.778% [−3.778%, −3.777%] and L2 fills −2.72% [−4.68%, −0.72%].
Managed peak fell from 62,112,226 to 55,553,386 bytes. Process peak
changed by +0.08% [−0.21%, +0.37%]. Init and Std both retained the same
work and memory charges. Paired instruction changes were −0.001%
[−0.006%, +0.004%] and −0.002% [−0.006%, +0.001%] respectively.
Paired intervals use log ratios.

The [full comparison](evidence/natural-arena.csv) used AD, DA, AD.
Each run checked all 278 exports afresh, with 162 accepts and 116
rejects. Only the matrix product changed resource charges. The memory
columns use summed checker RSS sampled at 100 ms. Every Linux counter
had at least 95% coverage.

| Full Arena | A | D | Paired change, 95% CI (%) |
| --- | ---: | ---: | ---: |
| Wall (s) | 147.79 ± 8.31 | 146.38 ± 4.82 | −0.94 [−3.96, +2.17] |
| CPU (s) | 1087.75 ± 6.30 | 1086.78 ± 7.12 | −0.09 [−0.33, +0.15] |
| Instructions (G) | 1647.227 ± 0.013 | 1646.980 ± 0.042 | −0.0150 [−0.0181, −0.0119] |
| L2 fills (G) | 60.40 ± 0.43 | 60.44 ± 0.31 | +0.06 [−0.34, +0.46] |
| Peak (GiB) | 10.02 ± 0.75 | 9.99 ± 0.48 | −0.33 [−8.07, +8.05] |
| Median (GiB) | 6.96 ± 0.40 | 6.87 ± 0.37 | −1.37 [−11.17, +9.52] |

The [earlier comparison](evidence/natural-stream.csv) used ACE, CEA,
EAC on Arena, with E an independent prototype using substitution frames.
C added 0.426% [0.422%, 0.429%] to instructions relative to A. The matrix
case alone added 7.0445–7.0446 billion per run. The paired wall change
was +0.90% [−1.98%, +3.86%]. A file transfer overlapped the second C
run. The same file includes six orders on Init and Std.

## Did the arithmetic change transfer to Zen 3?

The [main series](evidence/zen3-math.json) at `0d6f6db` declined four
OpenAI solutions for work. [Recheck just those four](evidence/natural-zen3.csv)
from fresh input using the fork and the indexed natural store at `c19d32b`.
All four have a common dependency. This is a check of one failure mode,
with one observation per export and build. The full OpenAI table keeps its
original revision and includes only common successes in its time averages.

| Build | Result | Wall (s) | Instructions (G) | Peak (GiB) | Median (GiB) |
| --- | --- | ---: | ---: | ---: | ---: |
| Fork `1f97d53`, fresh | 4 declines | 63.20 | 502.34 | 1.21 | 0.30 |
| Standard `0d6f6db`, earlier | 4 declines | 63.69 | 621.44 | 4.82 | 0.57 |
| Indexed `c19d32b`, fresh | 4 accepts | 6.77 | 193.25 | 4.81 | 0.94 |

These are per-export means. No repeated passes are available for a
confidence interval. Time to refusal and time to acceptance describe
different amounts of checking. The fresh acceptances covered 137,793–137,801
declarations each and consumed every input byte. Individual times ranged
from 6.66 to 6.90 s. Median working set rose relative to the earlier
standard run even though peak working sets were similar.

Use [the Windows protocol](README.md#openai-math) at 16 GiB, MSVC native
Zen 3, O3, synthetic PGO and fat LTO. The follow-up records identify the
source by the SHA-256 of the release manifest, verified against
`git show c19d32b:release-manifest.json`. Both arms use the same published
solution hashes as the main series.

## When can a product stay open?

To fold multiplication into a literal, the checker needs two numerals.
For `(x + k) * y`, where `y` is a variable, trying to
expose `x + k` as a literal can unfold a recursor proportional to
`k`. The checker then discovers that `y` cannot be a numeral. Multiplication’s
ordinary definition can inspect `y` first.

[Value reduction](../../src/check/environment/kernel/reduce.rs)
now skips the literal attempt if the right operand is already a local.
[Syntax reduction](../../src/check/environment/normalization/machine/predicate.rs)
checks the head of the right operand, following only function links.
An applied variable such as `g x` also stays neutral. A local with a
definition can reduce, so it still takes the usual path. This changes
which reduction to try. Every argument still needs a typing judgment.

### Can the checker distinguish a false equation?

Use the pinned Arena definitions through `Nat.mul` with the
[generator](open_arithmetic.py). Compare a recursor on the product
with a named copy by reflexivity. Changing only the copy's zero case
makes the theorem false when the right operand is zero.

```sh
python3 -B scripts/bench/open_arithmetic.py "$CHECKER" \
  target/arena-corpus/exports/perf/magma-list-pair-n7.ndjson
```

At `k = 1,000,000` both equations with a variable hit the parent's
4,194,304-step reduction limit after **633,820,858** charged work units.
The new checker accepts the true equation in **3,219,414** units and
rejects the false one in **4,231,142**. Peak managed capacity falls
from 806,777,033 to 3,081,121 bytes for each. These are deterministic
resource charges. The [40 cases](evidence/open-products.csv) also
cover an applied variable, a let-bound numeral and a function that ignores
its argument. Passing an ill-typed argument still fails. The five
declines become three accepts and two rejects. Both builds agree on
the other 35 outcomes.

### Does this resolve a real proof?

Run [two complete exports](evidence/open-products-alpoge.csv) from
the [MIT inventory](windows/mit-solutions.csv)
on Intel with `--single-pass --axiom-policy=allow-all-declared-axioms`.
Verify their decompressed SHA-256 digests. These are independent of the
[Zen 3 comparison](README.md#paired-branch-measurements) between older builds.

| Export | Parent stopped at declaration | New checker accepted | New managed peak (bytes) |
| --- | ---: | ---: | ---: |
| `01-BombieriLangConjectureProvedB` | 121,132 | 187,061 | 4,664,856,126 |
| `02-AbcInequalityRelativeProvedB` | 104,678 | 151,542 | 4,606,549,106 |

The parent exhausted the reduction path on both inputs. A partial read
and a complete check cover different amounts of work. The other 48 Alpoge
declines still need individual tests.

### What does the guard cost on Arena?

Compare the parent at `25dddf1` (A) and both guards (B). Both builds use
native O3, synthetic PGO, fat LTO, mimalloc and automatic proof teams on
all eight logical CPUs of the i5-10210U. Every run checked all its inputs
afresh. The [local comparison](evidence/open-products-local.csv) sums
Init and Std and uses the higher RSS peak of the two.

We ran AB, BA, BA, AB locally and on [all 278 exports](evidence/open-products-arena.csv).
In those four Arena pairs the wall difference was +3.93% [−2.07, +10.31].
All four favored A and the two longest differences coincided with the
largest increases in other CPU use. We added BA, AB for Arena. The table uses
all six Arena pairs. The intervals describe these observations. Choosing
to extend the run after seeing the first four pairs limits what we can
infer from them.

We sampled combined checker RSS every 100 ms on Arena and counted user
instructions per process and memory traffic across the host. Limits are 95% Student
intervals on the means and on paired log ratios transformed to percentages.

| Metric | Init + Std, A → B | Local Δ % [95% CI] | Arena, A → B | Arena Δ % [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Wall (s) | 10.05 ± 0.30 → 10.05 ± 0.83 | −0.09 [−7.53, +7.94] | 136.70 ± 3.90 → 139.61 ± 7.93 | +2.04 [−2.43, +6.71] |
| CPU (s) | 50.27 ± 0.57 → 50.01 ± 1.04 | −0.52 [−1.55, +0.52] | 968.09 ± 19.78 → 974.83 ± 29.35 | +0.68 [−0.40, +1.77] |
| Instructions (G) | 83.371 ± 0.001 → 83.430 ± 0.002 | +0.071 [+0.068, +0.075] | 1494.086 ± 0.009 → 1494.047 ± 0.007 | −0.003 [−0.003, −0.002] |
| L2 fills (G) | 2.809 ± 0.045 → 2.756 ± 0.036 | −1.89 [−3.38, −0.38] | 52.449 ± 0.622 → 52.243 ± 0.548 | −0.39 [−1.03, +0.26] |
| Branch misses (G) | 0.687 ± 0.002 → 0.686 ± 0.001 | −0.23 [−0.60, +0.14] | 11.568 ± 0.010 → 11.564 ± 0.021 | −0.03 [−0.26, +0.19] |
| Peak RSS (GiB) | 2.593 ± 0.022 → 2.601 ± 0.068 | +0.29 [−2.29, +2.95] | 8.930 ± 0.145 → 8.585 ± 0.222 | −3.88 [−6.31, −1.39] |

All twelve Arena runs returned 162 accepts and 116 rejects.
[Charges](evidence/open-products-charges.csv) changed on 28 exports.
Work fell on 20 and rose on eight, a net reduction of 6,009,622 units.
Peak managed bytes fell on six exports and rose on six. All 2,044
separate differential checks agreed on outcomes, work and managed peak.

Other processes used 71.94 ± 18.89 CPU-seconds during A and
86.85 ± 31.82 during B. System memory traffic changed by
+3.70 [−3.60, +11.56]%. Median combined RSS changed by −0.77 [−4.58, +3.19]%.
The change resolves two reduction declines. The time interval still allows
both a speedup and a slowdown on Arena.

## Which bindings must an evaluation lookup compare?

**On the Intel i5-10210U, `15f3c06` checked 278 fresh exports in 133.095 ± 3.938 s**, against 138.563 ± 3.976 s at `b90376f`. Elapsed time fell by 3.95% [95% CI 1.69%, 6.15%]. Every pass produced 162 accepts and 116 rejections. These times come from four pairs without perf wrappers.

[Trial data](evidence/memo-binding-groups.csv) · [Changed resource charges](evidence/memo-group-charges.csv) · [Separate cache counters](evidence/memo-group-counts.csv)

### Separate search from reuse

Count the requests as well as the hits. On Std, the old expression memo saw 25,963,176 probes and accepted 13,664,156 new entries. Using only the selected bindings brought those counts to 25,031,672 and 13,026,537. Hits fell too, from 11,704,852 to 11,558,997. These are event counts from separate builds with thread-local counters, one check per input.

* **E** keeps the environment ID and a digest of the bindings read by an open expression. Equal digests require a comparison of those bindings. In one [test](../../src/check/environment/kernel/eval.rs), removing this comparison returns local 55 instead of 63. Short contiguous keys still fit directly.
* **G** adds eight-slot groups. When the table doubles, the next hash bit sends each entry in its home group to the lower or upper half. Only displaced entries need another probe. Groups can now have holes. Check every candidate in the group before stopping at an empty slot.
* **F** also stores evaluated sorts and constants separately. Their source and universe instance fit beside the result in 12 bytes per bucket. The general table still owns suspensions. **R** includes the regression tests and explicitly enforces the directory's 31-bit index limit, even in builds with larger memory budgets.

| Comparison | Wall Δ % | CPU Δ % | User instructions Δ % | L2 fills Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: |
| A → E | -2.70 [-4.36, -1.02] | -2.16 [-2.33, -1.99] | -1.887 [-1.888, -1.886] | -2.95 [-3.29, -2.61] | +0.76 [-2.81, +4.46] |
| E → G | -1.57 [-3.69, +0.60] | -1.78 [-1.99, -1.57] | +0.251 [+0.250, +0.251] | -2.38 [-3.05, -1.69] | +0.27 [-1.08, +1.63] |
| G → F | -0.74 [-2.30, +0.84] | -0.66 [-0.97, -0.34] | -0.513 [-0.514, -0.512] | -1.58 [-2.50, -0.66] | -1.93 [-3.39, -0.45] |
| A → R | -3.96 [-7.18, -0.62] | -4.18 [-4.65, -3.71] | -2.130 [-2.131, -2.128] | -6.21 [-6.51, -5.91] | -0.96 [-3.78, +1.94] |

In each counter block E and F ran before G, and A ran before R. Time drift can affect those comparisons. The isolated group and leaf changes reduced CPU time, but both wall intervals include zero. G also raised the instruction count. Across A and R, branch misses rose by 0.47% [0.32%, 0.61%]. Use the independently ordered direct series for elapsed time. Its peak RSS moved from 9.176 ± 0.048 to 8.979 ± 0.109 GiB, a decrease of 2.15% [0.71%, 3.57%]. Its median RSS moved from 6.578 ± 0.059 to 6.217 ± 0.044 GiB, down 5.49% [4.77%, 6.20%].

**Check the managed limit separately.** The two tables grow independently. The highest managed charge rose from 5,790,001,642 to 6,138,378,055 bytes on Mathlib (+6.02%). Peak charges also rose on CSLib (+4.48%) and the Euler export (+4.67%). Each input's charges were identical across repeated checks of a given executable. The budget stayed at 16 GiB.

### Does filling the opening gap shorten the run?

The [Proofiler traces](evidence/memo-group-phases.csv) show how easily idle time can move. Before the first proof team started, the control lacked enough runnable checker threads for 36.82 CPU-seconds. In one alternative trace, starting Cedar alongside Mathlib and CSLib cut this to 3.36. Mathlib's team then started at 43.51 s instead of 37.49 s. These are single captures. Across four schedule pairs, elapsed time changed by −1.01% [−5.46%, +3.65%] and peak RSS rose 9.51% [1.26%, 18.42%]. Keep the existing scheduler.

In a separate R trace the four physical cores accumulated 247.7, 245.6, 248.9 and 255.2 CPU-seconds across SMT siblings. The direct checks used 985.43 ± 7.05 CPU-seconds. Even with perfect scheduling, eight logical CPUs supply only 480 CPU-seconds in a minute.

### Reading the trials

Each timed series uses four blocks. Pair by block within a series. Interleaved experiments share one measurement lock. A is the `b90376f` control. E uses the binding change in `b249b5a`. G adds the directory in `8ab9be7`. The intermediate binaries preceded the regression tests and the explicit capacity guard. R matches all compiled Rust sources at `15f3c06`.

C adds delayed readiness checks to E. D combines that change with F. In `binding`, T changes only readiness. In `tables`, L adds only the leaf table to E. Sum Init and Std within a block and take the larger peak. The `guard` series compares F and R. The `counter` series provides the table above. In `schedule`, B changes only the opening order. The `direct` series uses AR, RA, RA, AR. For all full passes the runner sampled aggregate checker RSS every 100 ms.

Split each timeline at the first worker, first Mathlib worker and last Mathlib worker. Integrate the positive part of eight minus running and ready thread counts to get `no_task_s`. Each core total covers the entire capture and includes both SMT siblings.

The timed builds used Rust 1.95, native O3, one codegen unit, fat LTO, synthetic PGO, mimalloc and automatic workers. Their binaries contained no LLVM training counters. The counter runs used `instructions:u,l2_lines_in.all:u,branch-misses:u` with 100% minimum coverage on Arena. Means use 95% Student intervals. Brackets are 95% Student intervals on paired log ratios converted to percentage changes. They describe repeatability on this host. L2 fills count cache traffic. They do not measure DRAM bandwidth.

## When can a constant skip universe substitution?

For a declaration with formals `[u, v]`, opening its type at `[u, v]` can reuse
the original expression. Opening it at `[v, u]` usually cannot. Kefir checks
the order and requires each actual to be the unique decoded handle for that
formal. A second handle with an equal name disables reuse. Private contexts
and levels that can require an `imax` rebuild keep the general evaluator.
Only [template evaluation](../../src/check/environment/kernel/constants.rs)
drops the identity mapping. A constant and its cache keys keep the actuals.

### Intel Arena

[Paired runs](evidence/memo-universe.csv) · [Changed charges](evidence/memo-universe-charges.csv) · [CSLib worker peaks](evidence/memo-universe-peaks.csv)

| All 278 exports | Control | Skip identities | Change in % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 133.348 ± 2.515 | 132.324 ± 1.208 | -0.764 [-2.441, +0.942] |
| CPU (s) | 984.584 ± 3.544 | 975.065 ± 1.327 | -0.967 [-1.420, -0.512] |
| Peak RSS (GiB) | 8.999 ± 0.237 | 9.051 ± 0.365 | +0.556 [-3.691, +4.991] |
| Median RSS (GiB) | 6.199 ± 0.232 | 6.171 ± 0.030 | -0.429 [-3.828, +3.090] |
| User instructions (G) | 1569.353 ± 0.008 | 1549.805 ± 0.014 | -1.246 [-1.246, -1.245] |
| L2 fills (G) | 54.230 ± 0.369 | 54.030 ± 0.265 | -0.369 [-0.897, +0.162] |
| Branch misses (G) | 12.973 ± 0.027 | 12.856 ± 0.026 | -0.904 [-1.049, -0.758] |

All 16 fresh runs produced 162 accepts and 116 rejections. **CPU time and
retired instructions fell.** The elapsed time interval includes zero.
The first four rows use R without perf wrappers. The counter
rows use an earlier build with identical production source apart from
comments. The two optimized builds I and R gave exactly the same work
and capacity charges for each export.

A is `c848d5a`. I is the initial optimization. R (`38ead74`) adds
regression tests and comments. Each series ran four pairs, with the
control first in pairs one and four. Both local series check Init and Std
separately. The Intel i5-10210U used eight logical CPUs, native O3, synthetic PGO,
fat LTO and mimalloc. Means have 95% Student intervals. Compute the
paired interval on log ratios with [variation.py](variation.py). Sum RSS
across live checkers every 100 ms before taking each run's peak and median.
The remaining busy CPU time on the host includes the harness. No time has
been subtracted.

In [one Proofiler capture per image](evidence/memo-universe-traces.csv),
`source_miss` still accounted for 10,246 of 42,340 worker samples on I,
compared with 10,662 of 43,073 on A. Across eight logical CPUs the shortfall
in running and ready threads was 51.822–51.851 CPU-seconds on I and
52.574–52.576 on A. Those bounds cover missing thread exits in each trace.
About 35 CPU-seconds in each came before the first proof worker ran.
Even filling every such gap throughout I at the same processing rate would
recover only about 6.5 wall seconds. The bulk of the cost is in running code.

### Why did CSLib's managed peak rise?

Mathlib still set the suite's largest managed peak. It fell 15.3 MiB.
CSLib went the other way, up 184.0 MiB. The
[worker join](../../src/check/environment/frozen.rs) reserves the sum of
the workers' high-water marks. They can occur at different times.

A separate diagnostic recorded the caller, bytes and job whenever
`Budget::reserve` raised a worker's peak above 192 MiB. Every worker
reached that threshold. Take its final such record and the live charge
before and after that job. The eight peaks plus 992,717,984 fixed bytes
reproduced each timed CSLib charge exactly. In the CSV, `origin` is A,
`identity` is I and `work_charged` is the increase during the job.

Four control peaks and all eight candidate peaks occurred while
[doubling the evaluation table](../../src/check/environment/kernel/table.rs).
Each growth reserved 80 MiB for 2²² slots at 20 bytes apiece while the
previous reservation was live. Each worker ended that job below 1.5 MiB.
The changed pattern of table growth explains the charge increase. The
physical memory comparison uses the RSS samples above.

### What if the first dense rows stay in place?

The evaluation table doubles at three-quarters load once its directory
has 2²¹ buckets. Keep the first 1,572,864 rows in their original vector
and hold later rows in a second one. At the first doubling from 2²¹ buckets, 30 MiB of
the old 40 MiB reservation covers rows that stay put. Reserving the
remaining 50 MiB of the new 80 MiB table brings the transient charge to
90 MiB, down from 120 MiB. A later doubling can still replace the second
vector. The retention policy continues to allow for replacing both.

* **R** uses one vector (`38ead74`).
* **P** selects a vector by comparing each row ID with the fixed split.
* **C** selects by the first vector's length. The same test proves the
  row is in bounds on the common path. Insertions fill that vector to
  its allocated capacity. Its allocation stops growing once it can hold
  the first dense table.

[Paired runs](evidence/memo-dense-growth.csv) · [Changed charges](evidence/memo-dense-charges.csv) · [Isolated CSLib runs](evidence/memo-dense-cslib.csv)

| All 278 exports | R paired with C | C | C vs R, % [95% CI] | P vs its own R, % [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Elapsed (s) | 130.067 ± 1.017 | 130.306 ± 2.696 | +0.178 [-2.358, +2.781] | +2.580 [+1.858, +3.308] |
| CPU (s) | 969.339 ± 2.821 | 968.613 ± 6.220 | -0.075 [-0.758, +0.612] | +0.784 [+0.237, +1.335] |
| Peak RSS (GiB) | 8.961 ± 0.125 | 8.728 ± 0.356 | -2.619 [-7.457, +2.473] | -2.264 [-7.900, +3.717] |
| Median RSS (GiB) | 6.193 ± 0.024 | 5.914 ± 0.113 | -4.510 [-6.250, -2.738] | -1.882 [-8.877, +5.649] |
| User instructions (G) | 1549.799 ± 0.005 | 1548.540 ± 0.008 | -0.081 [-0.082, -0.081] | +0.046 [+0.045, +0.046] |
| L2 fills (G) | 53.861 ± 0.146 | 53.813 ± 0.293 | -0.090 [-0.471, +0.294] | +1.146 [+0.357, +1.941] |
| Branch misses (G) | 12.853 ± 0.019 | 12.799 ± 0.013 | -0.417 [-0.578, -0.256] | +0.427 [+0.167, +0.688] |

Both changes preserved all work charges across 32 full passes, each
with 162 accepts and 116 rejections. Managed peaks were identical for
P and C. Against R they fell on 11 exports, including 228.0 MiB on
Mathlib and 228.3 MiB on CSLib. The extra 24-byte vector header
raised 35 peaks by 24 or 192 bytes. The rest were unchanged.

Each comparison used four pairs with counters (R first in pairs one
and four) and four direct pairs with the orders reversed. The table
uses direct runs for time and RSS. On Init and Std, run every order
of R, P and C once. Compared with P, C changed user instructions by
-0.113 [-0.115, -0.112]% and L2 fills by -1.062 [-1.631, -0.489]%.

For CSLib alone, Linux reported the process peak in `ru_maxrss`
at exit. With six pairs, R used 4.163 ± 0.181 GiB and C used
3.965 ± 0.209 GiB, a paired change of -4.793 [-11.720, +2.677]%.
Four earlier pairs comparing P with R gave -6.875 [-13.486, +0.243]%.

**Kefir uses C (`d4bdd24`).** The length check also serves as the
bounds check. Median RSS fell 4.51% in the direct runs. The peak RSS
and elapsed intervals still include a small regression. The counter
runs showed no clear change in median RSS (+0.12% [−3.99%, +4.40%]).

Keep P as a control. Its elapsed time rose in every direct pair, as did
other host activity (+20.79 ± 4.26 CPU-seconds per run). For C the
host difference was +2.57 ± 18.96 CPU-seconds. Host activity includes
the harness. These four pairs cannot isolate how much of the difference
came from contention.

## Can one walk supply the next bound variable?

**Keep the prefix once per kernel.** On 278 fresh Arena checks,
`808f51c` took 127.52 s versus 129.66 s for `5f45ee9`, a 1.65% saving
(95% CI 1.10–2.19%). Neither memory interval resolves a change.
Passing the prefix down the call stack also removed branch misses,
but cost more instructions and had no clear effect on elapsed time.

For a source that reads positions 1 and 6, Kefir already visits all seven
entries to place the result in its evaluation table. Keep those seven
value IDs in de Bruijn order. Another request in the same environment
can use them immediately. A longer request continues at the saved parent.
The 32 bits of the source mask bound the list. A kernel needs 140 bytes
of inline storage including the owner, length and next parent.

A digest picks a bucket. [Exact comparisons](../../src/check/environment/kernel/eval.rs)
still check the bindings. Each cached read pays the original work charge
and a missing binder still fails. A change of environment invalidates
the previous prefix. Restoring a different value graph clears it.
Only evaluation can use this shortcut. Type inference also needs the
annotations on the environment entries.

### Does a list belong to each call or to the kernel?

[Reuse counts](evidence/memo-bindings-reuse.csv) on Init and Std with a
diagnostic build show how far the prefix reaches. On the recursive path, 7,484,085 of 22,544,409 projected
requests inherited a list from a caller. This covered 75.5% of bound
arguments and 64.8% of bound heads in short applications. The separate
per-kernel diagnostic counted all projected probes and both bound-read
sites. The prefix supplied 28,342,011 of 37,168,705 reads (76.3%).
Enable `cache-stats` and pass `--cache-stats` to count these as
`evaluation_binding_prefix` and `evaluation_bound_values`.

The [local screens](evidence/memo-bindings-screens.csv) used two
blocks in opposite orders for 24 native O2 candidates. The borrowed list led by
elapsed time. Rebuild that same algorithm with the production settings
before relying on the ranking. The additional [PGO trials](evidence/memo-bindings-local.csv)
used four blocks on Init and Std. The columns give paired changes
in percent with 95% intervals.

| Local variant | User instructions | Branch misses | Elapsed |
| --- | ---: | ---: | ---: |
| Borrow per call, O2 | -0.601 [-0.608, -0.593] | -6.58 [-6.82, -6.35] | -4.46 [-11.50, +3.14] |
| Same algorithm, PGO | +1.100 [+1.097, +1.104] | -6.72 [-6.98, -6.47] | -2.70 [-6.87, +1.65] |
| Enumerate slots, PGO | +2.137 [+2.132, +2.141] | -6.24 [-6.28, -6.20] | +1.82 [-1.68, +5.45] |
| Index slots, PGO | +1.193 [+1.190, +1.197] | -6.19 [-6.44, -5.93] | +1.39 [+0.31, +2.49] |
| Check last slot, PGO | +0.461 [+0.460, +0.463] | -6.84 [-7.19, -6.49] | +0.56 [-3.81, +5.13] |
| Per kernel, PGO | -0.132 [-0.135, -0.130] | -7.27 [-7.39, -7.15] | -0.11 [-2.69, +2.55] |
| Only keep inference out of line, PGO | +0.531 [+0.528, +0.535] | +0.43 [+0.18, +0.69] | +2.00 [-3.53, +7.84] |

The enumerated loop in `source_miss` loads and stores a stack counter
on each link. On Std, [instruction samples](evidence/memo-bindings-loops.csv)
at periods 600,011 and 777,817 put that loop at 1.61 and 1.64 billion
instructions. The indexed loop was at 1.16 and 1.26 billion. The early
per-kernel build was at 0.78 and 0.74 billion. These estimates multiply
the samples by their period. They exclude the later digest loop and
are sensitive to sampling bias. The compiler also changed how it
inlined inference. Keeping `infer_inner` out of line by itself
controls for one such change.

In [four Init blocks](evidence/memo-bindings-slots.csv), bad
speculation changed by -0.72 [-0.82, -0.62] percentage points with enumeration
and -0.66 [-0.73, -0.60] points with one prefix. Instruction-cache tag stall cycles
changed by +0.10 [+0.04, +0.15] and +0.03 [-0.01, +0.08] billion respectively. These are system
events, including other host work. Use four slots per physical cycle.
The any-thread clock and recovery counters count both SMT siblings.
Use issued minus retired plus twice the summed recovery cycles for
lost speculation slots. Pair by block with the control in the same
panel.

### Four pairs on all 278 exports

[Per kernel](evidence/memo-bindings-checked.csv) and
[per call](evidence/memo-bindings-window.csv) used separate
controls from `5f45ee9`. The table uses the per-kernel series.

| Fresh Arena | Control | Per kernel | Paired change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 129.656 ± 0.713 | 127.522 ± 0.435 | -1.646 [-2.193, -1.095] |
| Checker CPU (s) | 967.210 ± 3.927 | 951.714 ± 4.885 | -1.602 [-1.797, -1.407] |
| Peak RSS (GiB) | 8.945 ± 0.151 | 8.818 ± 0.225 | -1.433 [-4.407, +1.634] |
| Median RSS (GiB) | 6.043 ± 0.173 | 5.988 ± 0.186 | -0.913 [-3.528, +1.772] |
| User instructions (G) | 1548.533 ± 0.010 | 1534.507 ± 0.007 | -0.906 [-0.906, -0.905] |
| L2 line fills (G) | 53.838 ± 0.273 | 52.844 ± 0.263 | -1.845 [-2.646, -1.037] |
| Branch misses (G) | 12.813 ± 0.028 | 11.795 ± 0.013 | -7.941 [-8.179, -7.702] |

With a recursive list, elapsed time changed by +0.32 [-0.29, +0.94]%,
instructions by +1.828 [+1.828, +1.829]% and branch misses by
-6.10 [-6.26, -5.94]%. Its counter runs include a 148.46 s observation
with 103.75 CPU-seconds of other host activity. All runs are included.
The elapsed, CPU and memory estimates come from separate runs without
a counter wrapper.

The [counts for eight large exports](evidence/memo-bindings-exports.csv) show why
the local tests alone were insufficient. With one prefix the instruction
change on Init was +0.021 [+0.017, +0.025]% and on Mathlib it was
-1.186 [-1.187, -1.185]%.

[Proofiler](evidence/memo-bindings-trace.csv) recorded one separate
pass per build. In the per-kernel trace the four cores accumulated
244.9, 236.9, 243.8, 239.8 CPU-seconds, summing SMT siblings.
Before the first proof team, the shortage of runnable threads cost
36.0 CPU-seconds out of 55.0 over the run.
The trace bounds account for missing exits within a recording.
Even filling all eight logical CPUs would leave only 480 CPU-seconds
in a minute. At the measured service cost of 952 CPU-seconds, the next
step must cut the work per proof or raise throughput per CPU.

The Intel i5-10210U used all eight logical CPUs, mimalloc, native O3,
fat LTO and synthetic PGO. Each full pass reproduced 162 accepts
and 116 rejects with identical work and managed peak charges per export.
Summed checker RSS was sampled every 100 ms. Both full comparisons
used AB, BA, BA, AB for the counters and BA, AB, AB, BA for direct runs.
A denotes the control. The local tables pair by block in the recorded
order, sum Init and Std times and use the larger local peak. Means
use 95% Student intervals.
Percentage changes use paired log ratios.

## How to read the comparisons

All measurements here used an Intel Core i5-10210U with eight logical CPUs and automatic workers. The [image inventory](evidence/memo-images.json) identifies the compiler, allocator, corpus, source digests and checker builds. The parent is `3eaf914`. Its executable was built at `b2c1d93`, before a documentation change. Each candidate trained on the same synthetic workload, with no use of the measured exports. The measured images use native O3, fat LTO and PGO without training instrumentation. To rebuild a measured checkout, run

```sh
KEFIR_PGO_FEATURES=short-graph-hash,large-graph-cache \
  KEFIR_PGO_PROOF_THREADS=auto sh scripts/pgo/build.sh --synthetic
```

Use [the Arena runner](README.md) with accounting changes recorded and mimalloc preloaded into the checker using the settings in the inventory. Verify every verdict, all other public report fields and every input digest. Require identical work and managed capacity for each export across repeats of an image. Match runs by series, case, mode and block. Report arithmetic means and percent changes from geometric mean paired ratios. Brackets are two-sided 95% Student intervals on log ratios, using [variation.py](variation.py). Each interval describes one comparison on this host. Screening many designs increases the chance of a misleading interval.

The [exploratory runs](evidence/memo-screen.csv) use hardware counters. Two images alternate in four blocks. Three images use all six permutations, four use a four-block Williams design, five use five rotations. Each row records the actual order. The series names group controls.

| Series | Designs |
| --- | --- |
| `screen1`, `screen4`, `screenCtrl` | Split by key width (`narrow`), same split with full slots (`pad`), omit two zero binding words (`closed`) or one (`zero`), split only by binding tag (`arity`), first reset prototype (`trim`). |
| `screenSpill` | Keep one probe order with an extension array. |
| `screenCode`, `screenHold` | Share the lookup code, split the table, or combine both. Hold out Cedar for the combined comparison. |
| `screenPrefix`, `screenBorrow` | Compare the first key word separately (`gateonly`), put the value first (`frontonly`), or do both (`filter_slot`). Borrow the slot with no other edit (`borrowbase`), with the separate comparison (`borrowkey`), or with both edits (`borrowed`). |
| `screenFill`, `screenVec` | Reset by length (`trim`, then `vecmemo`), use a uniform fill (`allones`), or combine both (`fill`, then `vecfill`). |
| `screenSiblings`, `screenReplay`, `screenJudgment` | Leading argument and type reuse against `vecfill`. The preceding series compare to `base`. |

For the [Std](evidence/memo-std.csv) and [Arena](evidence/memo-arena.csv) confirmation runs, A is the parent, B is `vecfill` and C is `dual`. Use the four events `instructions:u`, `l2_lines_in.all:u`, `branch-misses:u` and `mem_load_retired.l3_miss:u`. The full runs also measured memory controller reads and writes across the socket. Minimum coverage was 95% or better. These runs used four blocks on Std and two on Arena. Measure elapsed time separately in four blocks without counters. During these direct Arena runs, sum checker RSS every 100 ms and take the peak and median within each run. This can miss brief spikes and count shared resident pages more than once. The four per-export high water marks use Linux `VmHWM` observed while the process was alive. Managed peaks are per export and deterministic.

The parent profile sampled a separate full run with periods of 1,700,021 user cycles and 50,021 precise user-mode retired loads missing L3. The diagnostic replays, job traces and sampled profiles do not supply timed observations.
## Do fewer cache accesses or fewer branch misses finish the check sooner?

Two independent series used the Rust sources at `6453259`. Each paired
the same control executable with one change. In both series A is the
control and B is the experiment. [Raw runs](evidence/node-groups.csv)
are in execution order within each series and workload. The i5-10210U
used all eight logical CPUs, automatic proof workers, synthetic PGO,
native O3, fat LTO and mimalloc. Four order-balanced blocks used fresh
checks on Init and Std separately and on all 278 Arena exports.
Sum each block's local time and counters and take the larger peak.
The tables give means ± 95% confidence intervals for wall time and
95% Student intervals on paired log ratios for percentage changes.
For Arena, sum checker RSS every 100 ms, then take the peak and median
of those samples per run. This can miss brief spikes and overcount
shared pages.

**Recompute.** On a miss in the first evaluation cache, bypass the second evaluation
table for a ready, constant-headed application of one atomic argument.
Rebuild from its operands. This still checks each proof. Across Arena,
charged work changed on 58 exports and peak managed capacity on 20.
All builds matched 162 accepts and 116 rejects.

**Groups.** Replace one-at-a-time probes of the exact node index with
one aligned cache line per group. Compare eight 32-bit tags using AVX2,
then check the full key in the owning arena for each match. Keep the
three-quarter load limit, eight bytes per slot and graph lifetime.
Reservation totals, work and every verdict matched on all 278 exports
and 2,044 generated checks. Storing the tags together leaves the IDs
in the other half of the line.

| Workload | Change | Wall seconds, A → B | Wall Δ (%) | CPU time Δ (%) | Peak RSS Δ (%) |
| --- | --- | ---: | ---: | ---: | ---: |
| Init + Std | Recompute | 9.44 ± 0.13 → 9.19 ± 0.23 | −2.55 [−5.16, +0.13] | −0.71 [−3.29, +1.94] | −0.68 [−7.00, +6.06] |
| Init + Std | Groups | 9.12 ± 0.41 → 9.04 ± 0.47 | −0.90 [−7.56, +6.24] | −0.86 [−3.38, +1.72] | −0.98 [−2.84, +0.92] |
| Arena | Recompute | 132.50 ± 2.76 → 131.00 ± 0.50 | −1.12 [−2.82, +0.61] | −0.51 [−0.95, −0.08] | +3.07 [−2.90, +9.40] |
| Arena | Groups | 133.22 ± 4.65 → 132.88 ± 3.06 | −0.25 [−3.35, +2.96] | −0.71 [−1.34, −0.07] | +0.35 [−6.79, +8.05] |

| Workload | Change | Instructions Δ (%) | L2 fills Δ (%) | Branch misses Δ (%) | DRAM traffic Δ (%) |
| --- | --- | ---: | ---: | ---: | ---: |
| Init + Std | Recompute | +0.077 [+0.074, +0.079] | −1.92 [−2.86, −0.97] | +0.83 [+0.52, +1.15] | — |
| Init + Std | Groups | +0.855 [+0.854, +0.856] | −1.74 [−2.63, −0.84] | −5.44 [−5.82, −5.06] | — |
| Arena | Recompute | +0.332 [+0.331, +0.334] | −1.25 [−1.54, −0.95] | +0.54 [+0.45, +0.63] | −2.06 [−3.78, −0.32] |
| Arena | Groups | +0.751 [+0.750, +0.751] | −1.31 [−1.75, −0.88] | −5.35 [−5.60, −5.09] | −4.27 [−7.85, −0.55] |

The [top-down measurements](evidence/node-groups-topdown.csv) use separate
Init runs and the [SMT slot formulas](PERFORMANCE-STUDIES.md#would-a-faster-instruction-cache-fix-a-frontend-bottleneck).
All events ran for the full measurement. With groups, bad speculation
fell from 15.17% to 14.48% of slots, a change of −0.70 percentage points
[−1.12, −0.27]. The frontend change was −0.09 points [−0.43, +0.24].
Slot intervals use paired differences. System counters cover all processes. Memory traffic sums controller reads
and writes. L2 fills and branch misses count user events on checker runs.

**Why keep recomputation experimental?** Median sampled RSS rose 7.15%
[5.15, 9.18]. Overlap alone cannot account for the increase. Sum each
process's RSS times the interval to the next sample, then divide by that
process's elapsed time. Mathlib's own mean rose 6.88% [2.16, 11.80] and
CSLib's rose 8.62% [5.90, 11.40]. In contrast, Std's managed peak fell
2.27% in every run. Its result would have predicted the wrong direction
for the largest exports.

**Did groups save time?** They reduced L2 fills, mispredictions and
checker CPU time. The processor also retired more instructions.
The wall interval includes a slowdown. Other processes used
52.041 ± 35.239 CPU seconds on control runs and
50.450 ± 19.099 on group runs. These intervals are too wide to
attribute the wall result to interference. Neither experiment changes
the production checker.

**How much can load balancing recover?** A separate Proofiler trace of
groups used 7.23 CPUs on average over 132.78 seconds. Individual logical
CPUs ran checker work for 86.2–94.1% of the trace. For about 60.3 of the
102.53 unoccupied CPU seconds there were too few runnable checker threads
to fill the machine. Varying the assumed exit times changes either total
by less than 0.005 CPU seconds. These are bounds within one trace.
Spreading the same 959.7 CPU seconds perfectly across eight logical CPUs
would still take about 120 seconds. A 60-second check has a budget of
480 CPU seconds. Eliminating repeated evaluator work matters more than
redistributing those probes. In this trace `source_miss` took 21.8% of
the direct cycle samples. Its callers include inference and application.
Measure how often they ask for the same value before changing its index
again.

## What can the checker reuse from a single expression lookup?

An applied argument already has a source row by the time Kefir tries to
reuse a successful argument check. A miss used to enter the general check,
fetch the same row, decode its kind and fetch it again for inference.
Applications, constants and sorts always take the inference path. Pass the
immutable row with its own ID through those calls. Keep the depth and work
guard, the checked-entry requirement, successful type comparison and the
rule that only a completed check can publish a receipt. Lambda, let and
variable rules still see their original scope.

**Which repeated work matters?** In a separate [diagnostic run](evidence/evaluation-demand.csv)
on Init and Std, the small evaluation cache resolved 31.6% of 44.53 million
source requests. Of 30.44 million requests reaching the second cache,
34.9% hit. Even on a miss the evaluator returned a previously allocated
value 24.4% of the time. That last number cannot tell us how much
construction we could skip. The evaluator may need to do work to find the
existing value.

The CSV groups thread-local observations by demand, nonzero universe
instance and binding mask. Subtract `recipe + hit + new` from `calls` to
count first-cache hits. `recipe` denotes a delayed hit. `old`, `empty` and
`one` count misses returning a prior ID, allocating no values and allocating
one value, respectively. The `nv` and `steps` columns include nested calls.
Both instrumented reports matched their controls. Timing excludes this run.

[Eight trials](evidence/inference-pilots.csv) used separate native O2 builds
without PGO or LTO. Each compares two opposite-order pairs, summing Init
and Std per block. The intervals below measure instruction counts. The
short runs leave every wall-time interval spanning zero.

| Trial | Change | Instructions Δ % [95% CI] |
| --- | --- | ---: |
| prefix | Cache one checked dependent application step | +0.59 [+0.59, +0.59] |
| row | Pass the argument row to checked inference | −0.56 [−0.56, −0.55] |
| carry | Also retain the argument value when used | −0.58 [−0.58, −0.57] |
| heads | Retry conversion memoization after unfolding | −0.02 [−0.03, −0.01] |
| range | Store consecutive arguments as one run | +1.98 [+1.83, +2.14] |
| field | Fuse constructor application and projection | +0.27 [+0.27, +0.27] |
| template | Cache short application templates | +1.03 [+1.03, +1.04] |
| bypass | Skip selected second-cache probes with at least three bindings | +1.72 [+1.70, +1.73] |

Carrying values changed the managed peak on Std. Passing the row alone
preserved charges. The template increased L2 fills by 10.76% [2.59, 19.58].
Bypassing the second cache increased instructions even for this subset
of wider keys.

**Full check.** Compare the original code at `4c91130` (A) with the row
handoff including direct checks (B). Use the synthetic PGO build above,
fat LTO, native O3, mimalloc and automatic proof teams on eight Intel
logical CPUs. [Raw observations](evidence/inference-borrow.csv) cover
four local pairs and six fresh Arena pairs. Run AB, BA, BA, AB and
extend Arena with AB, BA after observing unequal background CPU use.
Keep all observations. Sum local time and counters and take the larger
peak. Intervals use 95% Student limits for means and paired log ratios.

| Metric | Init + Std, A → B | Local Δ % [95% CI] | Arena, A → B | Arena Δ % [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Wall (s) | 10.11 ± 0.77 → 10.17 ± 0.87 | +0.63 [−4.95, +6.53] | 143.98 ± 17.64 → 143.55 ± 12.73 | −0.05 [−7.10, +7.54] |
| CPU (s) | 48.83 ± 1.48 → 48.92 ± 1.41 | +0.17 [−1.59, +1.97] | 990.83 ± 39.26 → 989.26 ± 30.86 | −0.14 [−2.24, +2.01] |
| Instructions (G) | 84.456 ± 0.001 → 83.988 ± 0.002 | −0.554 [−0.557, −0.552] | 1519.296 ± 0.002 → 1512.587 ± 0.147 | −0.442 [−0.451, −0.432] |
| L2 fills (G) | 2.784 ± 0.028 → 2.752 ± 0.026 | −1.14 [−1.58, −0.70] | 53.696 ± 0.763 → 53.307 ± 0.584 | −0.72 [−1.61, +0.18] |
| Branch misses (G) | 0.687 ± 0.002 → 0.683 ± 0.001 | −0.59 [−0.70, −0.47] | 11.784 ± 0.040 → 11.731 ± 0.029 | −0.45 [−0.62, −0.29] |
| Peak RSS (GiB) | 2.604 ± 0.053 → 2.606 ± 0.053 | +0.11 [−2.90, +3.21] | 8.634 ± 0.279 → 8.620 ± 0.226 | −0.15 [−3.69, +3.52] |

Across Arena, mean non-checker CPU time was 114.89 ± 109.61 s for A
and 109.99 ± 76.16 s for B. Memory-controller traffic for the whole
host changed by −0.26% [−10.77, +11.48]. Minimum event coverage was
98%. Median RSS changed by −1.19% [−4.17, +1.88]. Four separate
[Init top-down pairs](evidence/inference-borrow-topdown.csv) put the
change in frontend-bound slots at +0.70 percentage points [−0.07, +1.47].
These measurements establish fewer instructions and branch misses.
They leave elapsed time, memory and the frontend effect unresolved.

The row handoff at `dfb14df` matched verdicts, charged work and managed
peaks on all 278 exports and 2,044 differential cases. In a separate
129.36 s Proofiler capture of B, 9,904 of 45,775 cycle samples landed in
`source_miss` and 6,604 in `infer_inner`. Those are sample counts.
Perf reported 45,807 throttle events across the recording. Inlining and
sampling gaps limit attribution.

The scheduler trace recorded 966.34 CPU seconds of checker activity.
Each of the eight logical CPUs ran checker work for 118.81–122.79 s.
The one uncertain thread exit leaves the total unused capacity between
68.549 and 68.555 CPU seconds. Too few runnable checker threads account
for 52.669–52.675 CPU seconds. These are bounds in one recording.
Even perfect distribution of the recorded CPU work would take about
121 seconds, twice the one-minute target.

## Which parts of an evaluation key pay for themselves?

**Keep every binding the expression reads in the hash.** A probe can be
correct and still be expensive. Consider two applications that read the
same first and last variable and differ only in the middle. Hashing the
endpoints assigns both environments to the same group. A successful
lookup still has to check the variables in between.

On Init and Std, using the endpoints increased user instructions by
42.62% [42.62, 42.63] and L2 line fills by 139% [132, 146]. To test
the explanation, [count probes separately](evidence/memo-collisions.csv).
Use one diagnostic binary with worker-local counters. Switch only the
hash, run each input once per mode and compare each report to the
uninstrumented checker. The outcomes and charges matched.

| Export | Positions hashed | Hits | Candidate rows on misses | Failed binding comparisons | Most groups in one lookup |
| --- | --- | ---: | ---: | ---: | ---: |
| Init | All reads | 3,841,932 | 14,351 | 3 | 9 |
| Init | Endpoints | 3,841,932 | 111,826,938 | 125,589,581 | 713 |
| Std | All reads | 6,942,672 | 39,320 | 10 | 26 |
| Std | Endpoints | 6,942,672 | 169,590,030 | 190,610,654 | 2,056 |

These are counts in the general table after the small cache. Include
insertion retries when a nested call took the original slot. Candidate
rows passed the group filter. Failed comparisons include both hits and
misses where the source, universe and digest matched a candidate but
its bindings differed. Counting hits alone would miss this problem.

### Does another key format still help?

A request whose binding range fits in two positions already uses
a direct key. For ordinary short masks it can store one or two selected
values exactly. With more bindings it hashes every selected value and
verifies the bindings at a candidate. These paths run **before** the
older code for packing three or four bindings. Only a short mask with
metadata and no free locals could still reach the old packing code.

The `plain` change at `4bdee6b` removes that format. It keeps all 32 bits of the
source ID in the general evaluation table. The next word holds
a 30-bit universe instance and a two-bit tag. For a longer range with
metadata it starts with the whole environment, including when the old
fallback could select a suffix. The existing refinement checks
can still prove that fewer bindings suffice. Expression references still
occupy four bytes and expression rows occupy 16.
The table tests exercise IDs differing only in the high bit, deliberate
digest collisions and growth.

### Separate the cost of lookup from the work it saves

[Local observations](evidence/memo-routing.csv) use native O2, automatic
teams and mimalloc, with PGO and LTO off. Each block starts a fresh
process per input and build. Sum the instructions and CPU time on Init
and Std and take the larger resident peak. Intervals below are 95%
Student intervals on paired log ratios. The CSV records the control,
order, background CPU use and resource charges for each observation.
These screens guide the next experiment. Many comparisons and one
compiled image per option limit how well the intervals predict another
build. The first ten variants through `beta` use `4c91130` as
the control. `transfer` and `plain` use `dfb14df`. The remaining variants
start from `plain`. Each screen used three pairs, except `transfer`,
`plain` and `leaf` with four.

* `ends` and `three` use the two endpoints or include the second read too.
  `crc32s` hashes each selected binding with a scalar CRC instruction.
  `mask` folds groups of eight masked bindings with AVX2 before a CRC.
  `splice` slides the parent’s cached bindings when adding a child.
* `charge` probes before inspecting readiness while retaining the walk
  charge. `demand` reuses even a pending result on a non-strict hit.
  `suspend` also delays every non-strict miss on that path.
* `picker` selects a bound Pi result directly. `beta` selects a bound
  result or skips creating the bindings of a closed lambda body.
  `transfer` carries the checked source row into argument evaluation.
* `owner` gives the first expression in a slot exclusive use until the
  attempt ends. `tandem` keeps these entries behind a replaceable front
  cache. `spill` transfers the first entry to the general table on a
  conflict. An entry being computed cannot supply a hit.
  `persist` carries the first entries through graph restoration.
  `restore` instead preserves only the ordinary replaceable cache.
* `jump` evaluates a domain from an explicit Pi prefix without building
  each intermediate type during comparison. `slice` supplies only the
  suffix in scope. `term` tries ordinary term conversion in the second
  argument pass, leaving the first pass for visibly different values.
* `fuse` gives recursor, quotient and projection steps a common
  continuation. Inspired by [Lean’s evaluator](https://github.com/leanprover/lean4/blob/master/src/kernel/type_checker.cpp#L437-L523),
  `core` checks the next value’s completed weak-head result inside
  that loop. `carry` also checks after unfolding and arithmetic.
  `leaf` removes the separate ID limits on closed sorts and constants.

| Variant | Instructions Δ % [95% CI] | CPU time Δ % [95% CI] | Peak RSS Δ % [95% CI] |
| --- | ---: | ---: | ---: |
| ends | +42.624 [+42.620, +42.629] | +79.44 [+73.42, +85.68] | +4.16 [+1.83, +6.55] |
| three | +3.655 [+3.652, +3.657] | +3.64 [+0.52, +6.86] | −0.59 [−9.17, +8.79] |
| crc32s | −0.061 [−0.066, −0.057] | −2.29 [−8.93, +4.82] | +1.24 [−0.38, +2.89] |
| mask | −0.030 [−0.033, −0.027] | −0.22 [−4.25, +3.98] | −1.26 [−6.40, +4.16] |
| splice | +0.344 [+0.340, +0.347] | +0.17 [−1.38, +1.74] | +0.19 [−3.49, +4.02] |
| charge | +0.299 [+0.292, +0.305] | −0.74 [−7.13, +6.08] | −0.48 [−2.25, +1.33] |
| demand | −0.282 [−0.284, −0.281] | −0.03 [−2.61, +2.62] | −1.35 [−6.18, +3.73] |
| suspend | +9.887 [+9.882, +9.893] | +12.73 [+10.92, +14.57] | +27.41 [+19.90, +35.39] |
| picker | +0.070 [+0.065, +0.074] | +0.85 [−1.64, +3.41] | +0.76 [−2.18, +3.79] |
| beta | +0.209 [+0.209, +0.210] | +0.69 [+0.56, +0.82] | −0.81 [−10.77, +10.26] |
| transfer | +0.079 [+0.077, +0.081] | −0.63 [−2.00, +0.75] | +0.75 [−1.79, +3.37] |
| plain | −0.314 [−0.316, −0.312] | +0.37 [−1.22, +1.97] | +1.43 [−0.60, +3.50] |
| owner | +7.489 [+7.485, +7.493] | +8.55 [+6.86, +10.28] | +8.34 [+0.05, +17.31] |
| tandem | +7.869 [+7.868, +7.870] | +9.72 [+9.59, +9.85] | +8.52 [+3.04, +14.28] |
| spill | +7.345 [+7.345, +7.345] | +9.14 [+8.51, +9.76] | +6.11 [+1.89, +10.50] |
| jump | −0.107 [−0.113, −0.102] | +0.58 [−1.96, +3.18] | +0.02 [−3.86, +4.06] |
| slice | −0.221 [−0.225, −0.216] | +0.35 [−1.64, +2.38] | +1.15 [−2.09, +4.51] |
| term | +5.821 [+5.818, +5.825] | +6.76 [+6.46, +7.06] | +4.30 [−2.21, +11.24] |
| fuse | −0.130 [−0.134, −0.126] | +0.98 [−3.57, +5.74] | +0.82 [−5.16, +7.18] |
| core | −0.129 [−0.131, −0.127] | −0.25 [−1.18, +0.70] | +1.17 [−1.54, +3.95] |
| carry | −0.140 [−0.143, −0.138] | −0.45 [−0.65, −0.24] | +0.86 [−0.38, +2.11] |
| leaf | −0.004 [−0.005, −0.003] | +0.24 [−1.56, +2.07] | −0.22 [−1.99, +1.58] |
| persist | +1.580 [+1.576, +1.584] | +0.72 [−1.89, +3.40] | −0.16 [−6.34, +6.43] |
| restore | +0.043 [+0.040, +0.045] | −0.07 [−0.33, +0.19] | −1.81 [−6.70, +3.34] |

**Why did skipping an insert cost so much?** The general table survives
some graph restorations. Both `owner` and `tandem` left the first entry
behind when that happened. Saving it with the graph reduced the
instruction penalty from 7.87% (`tandem`) to 1.58% (`persist`) against the common control.
The `restore` control adds the same 2 KiB to the graph header and keeps
the usual nearby cache. Its instruction change was +0.043% [0.040, 0.045].
The data support retaining successful evaluations over this boundary.

Each variant matched the reference on 665 accepts, 1,299 rejects and
80 declines in 2,044 differential cases. Matching verdicts did not imply
the same resource costs. For instance, switching to term conversion in
the second pass changed charged work on 1,359 cases. Delaying all
non-strict misses on this path changed it on 1,281.

### What did the optimized checker do?

Compare `dfb14df` (A) with `plain` (B) on eight Intel logical CPUs.
Both use synthetic PGO, fat LTO, native O3, mimalloc and automatic proof
teams. [Four paired blocks](evidence/memo-width.csv) in order BA, AB,
AB, BA cover Init and Std, then all 278 fresh exports. Sum local times
and counters and take the larger peak. The full run samples combined
checker RSS every 100 ms. Intervals use 95% Student limits for means
and paired log ratios. Each build matched the reference verdicts on
162 accepts and 116 rejects. The work charges and managed peaks also
matched each other on every export and on all 2,044 differential cases.

| Metric | Init + Std, A → B | Local Δ % [95% CI] | Arena, A → B | Arena Δ % [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Wall (s) | 9.28 ± 0.77 → 9.31 ± 0.39 | +0.39 [−7.22, +8.63] | 133.28 ± 6.31 → 132.12 ± 2.74 | −0.84 [−5.54, +4.09] |
| CPU (s) | 47.97 ± 0.59 → 48.18 ± 0.78 | +0.43 [−1.05, +1.93] | 965.39 ± 5.43 → 969.00 ± 11.82 | +0.37 [−1.17, +1.94] |
| Instructions (G) | 83.988 ± 0.002 → 83.860 ± 0.002 | −0.153 [−0.154, −0.152] | 1512.639 ± 0.014 → 1510.381 ± 0.009 | −0.149 [−0.150, −0.148] |
| L2 fills (G) | 2.746 ± 0.014 → 2.818 ± 0.008 | +2.63 [+2.04, +3.22] | 52.769 ± 0.472 → 53.868 ± 0.377 | +2.08 [+0.55, +3.64] |
| Branch misses (G) | 0.683 ± 0.001 → 0.689 ± <0.001 | +0.86 [+0.69, +1.03] | 11.697 ± 0.019 → 11.780 ± 0.021 | +0.71 [+0.49, +0.93] |
| Peak RSS (GiB) | 2.602 ± 0.039 → 2.572 ± 0.064 | −1.17 [−4.27, +2.04] | 8.865 ± 0.179 → 8.705 ± 0.256 | −1.81 [−6.14, +2.71] |

The simpler representation retains more source IDs and saves 95 lines.
L2 fills and branch misses rose. All Arena counters had 100% coverage.
Measured memory traffic on the whole host changed by −0.71%
[−6.79, +5.75]. Median RSS changed by −1.08% [−5.04, +3.04].
Other processes consumed 51.14 ± 50.41 CPU seconds on A and
39.28 ± 15.12 on B. That difference alone is large enough to account
for the apparent wall time gain. [Four separate Init pairs](evidence/memo-width-topdown.csv)
put the frontend-bound change at +0.07 percentage points [−0.16, +0.31].

A separate 135.12 s Proofiler capture of B recorded 968.21 CPU seconds
of checker work, 116.16–128.20 s on each logical CPU. Of 112.74 unused
CPU seconds, 54.45 had another checker thread ready. Too few runnable
threads account for 58.29. The largest such gap was 35.58 CPU seconds
between 4.71 and 11.39 s, with the Mathlib and CSLib readers active.

For that trace, run `proofiler.py budget` with `--target 60 --factor 4
--under source_miss infer_inner`. Evenly distributing the observed
work still takes 121.03 s. If all sampled work under either function
became four times faster, the projection falls to 50.44 s with perfect
occupancy or 64.53 s with the same gaps. The two regions overlap in
11,230 of 45,697 samples. Count the overlap once. This projection
depends on the captured call stacks, sample coverage and fixed work
assumption. It is a sizing estimate for changing the evaluator.
## Which load did the cycle sampler point at?

A cycle sample can land on the consumer of a load. In the separate
Proofiler capture of `plain`, 2,104 of 9,827 samples in `source_miss`
landed on four vector XORs immediately following the directory loads.
Count only the sampled instruction, with caller output disabled.
The binary includes inlined code, and perf reported 45,751 throttles
during this capture. It would be a mistake to charge that fraction of
runtime to the XORs.

[Sample load instructions directly](evidence/memo-loads.csv) with Intel
PEBS on Init and Std, A then B on Init and the reverse on Std. Use the
same binaries as the preceding full comparison and require identical
reports. Request `cpu/mem-loads,ldlat=32/Pu`, a period of 1,009 and
data source and weight recording. Map the offsets in each executable
separately. Count the four directory loads, two stack reads after the
probe, the rest of `source_miss` and everything outside that symbol.
The weight columns describe only the sampled loads. The counts are
from one pass per input and image and cannot estimate average access
time or the fraction of execution stalled.

* On B, 357 of 430 directory samples were attributed to RAM.
* The two 16-byte loads copying part of the probe result on the stack
  also appeared 667 times. Every one was attributed to L1 or a line
  fill buffer. Their high weights could include waiting on prior stores.

### Is a smaller return value enough?

[Compare three changes](evidence/memo-handoff.csv) against `plain`.
`slot` uses two 32-bit fields for the directory length and vacancy
index, since the length cannot exceed 2³¹. `mark` combines them in
one word. A nonempty directory has a power-of-two length above every
index, so its top set bit can encode the length. `direct` leaves the
representation alone, dispatching the successful lookup in place of
extracting it with Rust’s `?` operator. All three keep the exact key
and check for intervening growth or reuse before publishing.

Use four fresh native O2 blocks per input. Each build occupies each
position once. In four separate Init blocks, count
`ld_blocks.store_forward`, the event for loads blocked by a preceding
overlapping store that could not forward to them. This counts events
throughout the process. It cannot attribute a block to a particular
stack address.

| Change | Init blocked loads Δ % | Init + Std instructions Δ % | Init + Std CPU time Δ % |
| --- | ---: | ---: | ---: |
| Two narrower fields | +0.70 [+0.48, +0.93] | −0.097 [−0.098, −0.095] | −0.31 [−1.00, +0.39] |
| One combined word | −25.92 [−26.07, −25.77] | −0.045 [−0.046, −0.044] | −0.12 [−0.95, +0.71] |
| Direct dispatch | −17.98 [−18.64, −17.31] | −0.283 [−0.285, −0.281] | −0.15 [−0.70, +0.40] |

The one-word variant cut the most blocked loads. Direct dispatch
saved more instructions with a smaller code change. Neither established
a CPU time improvement. Intervals use paired log ratios and 95% Student
limits. All three matched verdicts and charges on the differential
suite and on both local exports.

### What if the evaluator finishes the reduction earlier?

Another use of a completed result is to stop inside a reduction. The
[Lean kernel](https://github.com/leanprover/lean4/blob/master/src/kernel/type_checker.cpp#L437-L523)
distinguishes a reduction without ordinary definition unfolding from a
full weak head. Kefir already kept a separate answer for each. The outer
caller checked its cache on entry. A loop could still pass through a
value that another request had already reduced.

Change all three continuing cases in `whnf_core` to force their successor
at one point and query its exact core answer. In `whnf`, look for a
completed full answer after unfolding, arithmetic or projection. A hit
can end that loop. No result crosses workers or checks. The two kinds of
answer still have different meanings and neither supplies a typing
judgment. Call this version `carry`.

[Run the full comparison](evidence/memo-reductions.csv) in three
blocks, ABC, BCA and CAB. A is the 32-bit source key at `4bdee6b`, B
is `carry` and C is `direct` on A. Use native O3, synthetic PGO, fat LTO,
one code generation unit, mimalloc, both graph features, automatic
proof teams and two concurrent exports. Time fresh checker processes
on the Intel i5-10210U. Each version runs first, second and third once.
Keep other host work in the intervals. The local comparisons use four
separate pairs per candidate on Init and Std. Add the two times and
instruction counts within a pair and take the larger RSS peak. Intervals
show 95% Student limits on means and on paired log ratios for changes.
Treat three blocks as a small sample.

| Variant | Input | Instructions Δ % | CPU Δ % | Wall Δ % | Peak RSS Δ % |
| --- | --- | ---: | ---: | ---: | ---: |
| carry | Init + Std | −0.247 [−0.248, −0.245] | −0.27 [−0.67, +0.14] | −0.12 [−1.07, +0.84] | −0.36 [−2.34, +1.65] |
| carry | Arena | −0.201 [−0.203, −0.200] | −0.35 [−1.45, +0.75] | −0.31 [−5.71, +5.39] | +0.73 [−12.30, +15.70] |
| direct | Init + Std | −0.122 [−0.124, −0.120] | −0.09 [−0.33, +0.15] | +0.46 [−0.43, +1.37] | +0.56 [−1.93, +3.11] |
| direct | Arena | −0.121 [−0.123, −0.119] | −0.36 [−1.55, +0.85] | +0.72 [−6.47, +8.46] | +1.55 [−6.42, +10.20] |

With PGO, direct dispatch reduced blocked loads on Init by 34.42%
[34.00%, 34.84%] in four pairs. On Arena it reduced L2 fills by
1.42% [0.38%, 2.45%] and branch misses by 1.13% [0.95%, 1.31%].
It retired fewer instructions than A, but the extra match in this
particular compiler build did little for overall cost. Leave the
ordinary Rust error propagation in place.

On all 278 exports, A took 134.79 ± 7.69 s, B took 134.34 ± 1.80 s
and C took 135.73 ± 3.79 s. Host memory traffic changed by −0.71%
[−6.51%, +5.45%] on B and +0.56% [−6.84%, +8.55%] on C. Those
counters include other processes. Neither comparison establishes a
wall time or bandwidth improvement. Counter coverage was 100%.

All three produced the same 162 accepts and 116 rejects on every run
and agreed on 2,044 additional differential cases. C matched A's charges.
B reduced charged work on 39 exports and increased it on none. Five
managed peaks rose, four fell and the rest matched. Arena's Euler
export rose by 17.7 MiB, CSLib fell by 10.4 MiB and Mathlib, the largest,
fell by 152,903 bytes. All counts repeated across the three blocks.
The second lookup in B is useful only if somebody has already requested
the successor. Test both request orders before choosing the algorithm.

## What if the longest reduction is requested first?

[Generate a chain](alias_chain.py) with `T₀ := A → A` and
`Tᵢ := Tᵢ₋₁`. Give each `fᵢ` the type `Tᵢ`. One definition consumes all
the calls `fᵢ a` in a balanced tree. Reversing their order preserves the
definitions, uses and tree depth. A flat control gives each alias a
direct function body. A second version of every export passes
`other : B` to the last function. All 12 valid cases must pass, all 12
mutations must fail, and the reports must agree apart from build
identity, work and managed capacity.

```sh
python3 scripts/bench/alias_chain.py 4096 target/reverse.ndjson --order reverse
IN=target/reverse.ndjson target/pgo/kefir --proof-threads=1 --axiom-policy=allow-all-declared-axioms
```

Caching only the requested head saves work when a shorter chain has
already finished. In reverse order, the first request follows every
edge and publishes only its own result. Each later request starts
below the last published result. Even a cached single unfold still
takes a step. For n aliases this visits n(n + 1)/2 edges.

### Use the edges already in the graph

The [single unfold](../../src/check/environment/kernel/defeq/delta.rs)
records its exact successor including core reduction. Count consecutive
unfolds and remember where that run began. Restart the count on a
projection or arithmetic step, since those transitions use different
edges. On success, follow the saved links to fill the intermediate
weak heads. Every extra write corresponds to a metered unfold on
that walk. This requires no path allocation or recursion. When the
chain is purely aliases, a new request can only traverse unseen edges
until reaching a finished suffix. All requests together take linear
work in either order.

[Compare all three images](evidence/memo-chain.csv) with one proof
thread and a fresh process each time. Every permutation occurs once
per input. Count retired user instructions, with 95% Student intervals
on means and on paired log ratios for changes. Work charges are
deterministic and measure different units.

A is the original `plain` build at `4bdee6b`. B is the same `carry`
experiment as above. Here C is the compression prototype. All use
the optimized build recipe from the Arena comparison.

| Aliases | Order | Original (M) | Carry (M) | Compress (M) |
| ---: | --- | ---: | ---: | ---: |
| 64 | Reverse | 3.211 ± 0.002 | 3.224 ± 0.001 | 3.013 ± 0.002 |
| 256 | Reverse | 12.642 ± 0.002 | 12.868 ± <0.001 | 9.551 ± 0.002 |
| 1,024 | Reverse | 84.588 ± 0.002 | 88.234 ± 0.001 | 35.686 ± 0.002 |
| 4,096 | Reverse | 921.272 ± 0.002 | 979.912 ± 0.001 | 140.500 ± 0.003 |
| 4,096 | Forward | 921.032 ± 0.002 | 140.571 ± 0.002 | 140.502 ± 0.003 |
| 4,096 | Flat | 169.498 ± 0.003 | 169.403 ± 0.002 | 169.284 ± 0.002 |

The table covers the valid cases. At depth 4,096, compression saved
84.749% [84.749%, 84.750%] of instructions in reverse order. The flat
control saved 0.126% [0.123%, 0.129%]. The narrow intervals describe
repeatability on these generated files. They cannot tell us how often
a real checker encounters long aliases.

All 432 runs matched the expected verdict and the original managed
peak. At depth 4,096 the original charged 16,123,877 units of work in
both orders. The savings under compression are 8,386,560 units in
forward order and 8,390,655 in reverse. The first difference is
exactly 4,096 × 4,095 / 2. The second also saves entering the normalizer
on 4,095 cached requests.

A separate regression test starts with individual unfold links already
known. It interrupts a 16-link reduction, checks that no final answers
escaped, restores the allowance and retries. After a successful retry,
requesting every intermediate result took 150 more steps on the original
and zero under compression.

### How many words does a value need?

Compare the [local trials](evidence/memo-rows.csv) on Init and Std
using native O2, 24 code generation units, mimalloc, automatic proof
teams and the same graph features as above. The original graph stores
a 20-byte value and two 4-byte weak head IDs in separate arrays.
A third array allocates intrinsic types by page. A proof of type and
a reduction answer are distinct facts.

* `beside` combines the value and both heads into a 28-byte row.
  `dense` removes the pages and puts all three IDs into a 32-byte row.
  Use all six orders with the original.
* `compact` keeps a separate 4-byte column. It shares a payload field
  between ordinary unfolding and recursor reduction. These require
  different kinds of constants. `joint` combines the column and payload.
* `heads` takes advantage of idempotence. If the core head of v is c,
  another core reduction of c gives c. Its full answer is also the
  answer for v. `hot` keeps this one word beside the value. Each of
  the four 24-byte designs gets four paired blocks with the original.
* `mask` groups the proof status of the first eight argument positions
  and the instantiated domain by type ID. It stores two bits per
  position. `lane` also keeps the word for later arguments of the
  same head. Both require the existing explicit binder checks before
  publishing facts. Use three rotations with the original.

Each line gives the paired percentage change and 95% interval for
the combined inputs. These trials select a layout for full testing.

| Change | Instructions | CPU time | L2 fills | Peak RSS |
| --- | ---: | ---: | ---: | ---: |
| beside | +0.615 [+0.614, +0.616] | −0.16 [−1.56, +1.25] | +2.13 [+1.27, +2.99] | −1.68 [−4.00, +0.70] |
| dense | −0.176 [−0.177, −0.174] | −0.66 [−1.84, +0.53] | −2.66 [−3.42, −1.88] | +2.56 [+1.16, +3.98] |
| compact | +0.197 [+0.197, +0.198] | +0.83 [−0.56, +2.25] | +4.20 [+2.61, +5.82] | −4.72 [−7.35, −2.01] |
| joint | −0.119 [−0.121, −0.118] | −0.43 [−2.53, +1.72] | +0.19 [−2.19, +2.64] | −5.06 [−8.54, −1.45] |
| heads | +0.133 [+0.132, +0.135] | +0.21 [−0.42, +0.85] | +3.87 [+2.24, +5.53] | −3.68 [−7.23, +0.01] |
| hot | −0.194 [−0.195, −0.194] | −0.42 [−0.81, −0.04] | −0.87 [−2.32, +0.60] | −5.61 [−7.14, −4.05] |
| mask | −0.022 [−0.025, −0.018] | +0.33 [−4.29, +5.18] | +0.18 [−3.15, +3.62] | +2.09 [+1.47, +2.71] |
| lane | −0.048 [−0.049, −0.046] | −0.10 [−4.27, +4.26] | +1.22 [−0.96, +3.45] | +0.22 [−3.48, +4.07] |

Keeping both heads beside the value increased L2 fills. Storing
all three answers in every row reduced fills but increased resident
memory. The two one-word reduction caches tell us why size alone is
a poor guide. The separate column (`heads`) and combined row (`hot`)
charge the same payload, yet the former increased instructions and L2
fills. Select the combined row for full testing. The argument
masks saved less than 0.05% of instructions in these local tests.

### Keep one reduction answer per value

The prototype uses one 24-byte row and keeps the paged types.
A tagged word names a completed core head.
An untagged word holds a completed full head and implies that the
row itself is a core fixed point. For v with a different core head c,
read the full head from c in one more access. Core reduction leaves
c alone. No alias list or recursive lookup is necessary.

The first version lost the benefit of compression on the interrupted
chain test. The single unfold had already established a core fixed
point, but the intermediate row had never been queried on its own.
Requiring a previous hit before writing there led to 150 extra steps.
The revised version fills those rows directly after the walk succeeds.
On all 24 alias inputs it matched the work charges of compression and
used less managed memory.

Why is the high bit available? The empty environment owns a charged
root before any graph value is allocated.
[Growth](../../src/check/environment/kernel/table.rs) charges each
power of two even on retained storage. Subtract the root from the byte
budget, divide by 24 and round down to a power of two, all before
narrowing. The largest possible row counts are 2²⁹ at 16 GiB and
2³¹ at 96 GiB. Dividing 96 GiB by 24 alone gives 2³², which would
wrap to zero in a 32-bit count. The highest tagged ID coincides with
the empty marker. That case gives a miss and recomputes the answer.
A full answer can still use that ID. The same bound keeps the checked
bit of an inference result separate from its value ID.

### What transferred to all 278 exports?

Compare A (`plain` at `4bdee6b`), B (compression at `169fd70`) and C
(compression with the combined row) in four blocks, BAC, CAB, ABC
and CBA. Each pair runs twice in each order. Use the same native O3,
synthetic PGO, fat LTO, mimalloc and two concurrent exports as above.
The [local runs](evidence/memo-chain-local.csv) combine Init and Std.
The [Arena runs](evidence/memo-chain-arena.csv) start fresh processes
on all 278 exports. Show means ± 95% Student intervals and paired
percentage changes with 95% Student intervals on log ratios. The
intervals include the competing work on this Intel host. The timed
B binary predates its test-only addition. C remained experimental.

| Build | Elapsed (s) | CPU (s) | Instructions (G) | Peak RSS (GiB) | Median RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 133.42 ± 6.28 | 969.31 ± 18.78 | 1510.384 ± 0.011 | 8.584 ± 0.477 | 5.825 ± 0.159 |
| B | 134.77 ± 3.50 | 971.48 ± 7.76 | 1508.367 ± 0.009 | 8.784 ± 0.277 | 5.893 ± 0.254 |
| C | 132.32 ± 6.82 | 972.46 ± 19.24 | 1508.527 ± 0.004 | 8.933 ± 0.430 | 6.175 ± 0.101 |

| Comparison | Input | Wall | Instructions | L2 fills | Peak RSS |
| --- | --- | ---: | ---: | ---: | ---: |
| A → B | Init + Std | −2.09 [−4.54, +0.43] | −0.194 [−0.196, −0.193] | −1.11 [−2.28, +0.08] | −1.07 [−3.00, +0.90] |
| A → B | Arena | +1.03 [−3.59, +5.88] | −0.134 [−0.134, −0.133] | −0.62 [−1.63, +0.41] | +2.36 [−0.26, +5.05] |
| B → C | Init + Std | −0.22 [−1.58, +1.15] | −0.044 [−0.048, −0.040] | −0.78 [−1.23, −0.33] | −4.94 [−7.89, −1.91] |
| B → C | Arena | −1.84 [−4.71, +1.11] | +0.011 [+0.010, +0.011] | −0.57 [−1.76, +0.63] | +1.68 [−5.25, +9.12] |
| A → C | Init + Std | −2.31 [−5.46, +0.96] | −0.238 [−0.242, −0.234] | −1.88 [−3.08, −0.67] | −5.96 [−7.81, −4.08] |
| A → C | Arena | −0.83 [−5.58, +4.16] | −0.123 [−0.123, −0.122] | −1.18 [−2.57, +0.23] | +4.08 [−4.56, +13.49] |

Every run gave 162 accepts and 116 rejects. All three images also
agreed on the outcomes of 2,044 differential cases. In those cases B
matched A's work and storage charges. C used less managed memory on 108 and
matched every work charge. The interrupted-chain, head-tag and
checked-inference tests also passed in a separate 96 GiB build.

**Keep B.** It removes the quadratic case and saves about two billion
instructions over Arena. The effect on time is unresolved. CPU time
changed by +0.23% [−1.11%, +1.59%] and host memory traffic by +0.46%
[−4.31%, +5.47%]. Other processes consumed 14.9 to 68.9 CPU-seconds
per run across the 12 runs. Counter coverage was 100%.

[Compare the charges that changed](evidence/memo-chain-charges.csv).
Relative to A, B charged less work on 39 exports and more on one
(Cedar, +121,140). Five managed peaks fell and five rose. The largest
increase was 17.7 MiB on the Euler export. Relative to B, C lowered
53 managed peaks and raised none. It saved 141.8 MiB on Mathlib and
125.9 MiB on CSLib. The amount of work also changed. Mathlib alone
used 14,653,989 more charged steps in C than in B.

### Why did a smaller row use more RAM?

[Sample the RSS of each active checker](evidence/memo-chain-resident.csv)
every 100 ms. Keep separate observations for each export with at least
1 GiB of managed capacity. At the [combined peak](evidence/memo-chain-peaks.csv)
Mathlib overlapped Cedar six times, Con Leche four times and Euler
twice. Which files overlap matters for that peak. It cannot explain
every per-process change.

Compared with A, C lowered peak RSS on Init by 8.94% [2.82%, 14.68%]
but raised it on Mathlib by 5.63% [0.57%, 10.96%]. Median combined
RSS rose 6.01% [3.26%, 8.83%]. Comparing just C to B isolates packing.
CSLib's sampled peak rose from 3.799 ± 0.015 to 4.278 ± 0.031 GiB,
a change of +12.59% [+11.40%, +13.80%].

The benchmark sets `MIMALLOC_PURGE_DELAY=-1`. To test whether keeping
freed pages contributed to the increase, [run CSLib alone](evidence/memo-cslib.csv)
with both builds and change only the delay to zero for immediate purging.
Use four balanced blocks with every combination in each position once.
Use the process high-water mark from `wait4` and the same confidence
intervals as above.

| Build | Purge delay | Peak RSS (GiB) | Minor faults (M) | CPU (s) | Wall (s) |
| --- | ---: | ---: | ---: | ---: | ---: |
| B | −1 | 3.940 ± 0.284 | 0.005 ± <0.001 | 154.65 ± 2.00 | 26.56 ± 1.41 |
| C | −1 | 4.283 ± 0.084 | 0.005 ± <0.001 | 154.15 ± 2.40 | 26.69 ± 1.79 |
| B | 0 | 3.017 ± 0.011 | 1.394 ± 0.018 | 168.43 ± 2.27 | 28.51 ± 1.49 |
| C | 0 | 2.957 ± 0.033 | 1.405 ± 0.014 | 166.46 ± 2.14 | 28.29 ± 2.18 |

The effect of packing on peak RSS reversed. With purging disabled,
C used 8.78% more [+0.70%, +17.50%] than B. With immediate purging,
it used 1.97% less [0.86%, 3.08%]. In each block subtract the C−B
difference at zero delay from that at −1. The average difference is
412 MiB [88, 736]. Changing allocator retention altered the cost of
the layout. This experiment cannot identify which freed pages or
allocation sizes caused it.

Immediate purging increased CPU time by 8.91% [8.67%, 9.15%] in B
and 7.98% [6.21%, 9.78%] in C. Minor faults went from about five
thousand to 1.4 million per run. No major faults occurred. Keep the
existing layout and allocator settings. The 24-byte prototype saved
managed capacity but raised resident memory on large files with the
benchmark allocator. It also added 0.011% [0.010%, 0.011%] to Arena
instructions relative to compression alone. For the remaining time
gap see the [worker traces](PERFORMANCE-TIMELINE.md#is-head-reduction-large-enough-to-reach-a-minute).

## Does a single use in the source mean a single evaluation?

**Keep the evaluation memo for repeated substitutions.** In
`perf/grind-field-kernel-cancel`, bypassing it on arguments with just one
observed source use more than doubled elapsed time. Even a large regression
here can hide behind a drop in total Arena instructions.

Start with `97ba25c` (A). In
[source_miss](../../src/check/environment/kernel/eval.rs) try B (the `broad`
series) after a miss in the nearby cache. On a non-strict request ready for
eager evaluation, substitute `MemoProbe::Miss(None)` for the exact lookup if
[private_scope_skip](../../src/syntax/expressions.rs) succeeds. This selects
an open application with one observed argument edge and no free locals or
metadata. Preserve strict lookups, suspension owners, the nearby cache and
structural interning. C (the `typed` series) also requires the innermost
binding to carry a type.

### When does bypassing the table cost more?

[Count lookups in one diagnostic build](evidence/memo-private-counters.csv)
with each bypass selected separately. On the same field proof, applying B only
to untyped bindings reproduces almost all the extra work. Applying it only to
typed bindings removes that increase.

| Bypass on the field proof | Bypasses | Graph index misses | Charged work | Managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| None | 0 | 877,045 | 31,376,158 | 255.3 |
| All eligible | 848,360 | 3,586,213 | 60,567,060 | 536.8 |
| Typed only | 1,528 | 876,146 | 31,338,988 | 255.3 |
| Untyped only | 833,006 | 3,575,201 | 60,033,866 | 536.8 |
| One argument only | 11,074 | 877,045 | 31,394,089 | 255.3 |
| Several arguments only | 740,100 | 3,573,700 | 60,579,458 | 482.8 |

The `eligible` column in the CSV counts actual bypasses. Each row is a new
run. Bypassing a lookup can change which requests occur later, so the counts
do not add. Splitting by application arity also isolates the increase. These
two tests cannot identify a unique cause. In particular, the same source edge
can be traversed repeatedly when instantiating a function. Counting incoming
edges alone misses that reuse.

### What does the checker pay?

[Paired changes, % with 95% intervals](evidence/memo-private-edges.csv) on the
Intel i5-10210U. Each row compares with its own A runs. Use the [native
synthetic PGO recipe](#how-to-read-the-comparisons), fat LTO, mimalloc and
automatic workers. Hardware counters ran on the optimized images without
diagnostic instrumentation. Sum Init and Std within each of six blocks and
take the larger peak. Use four blocks for each other row. Sample aggregate RSS
every 100 ms on Arena. All 278 outcomes matched in every pass (162 accepts and
116 rejects). Compute Student intervals on paired log ratios. The field export
was selected after its charges rose.

| Bypass vs A | Wall time | User instructions | Peak RSS |
| --- | ---: | ---: | ---: |
| B, Init + Std | +1.07 [-2.89, +5.20] | -0.376 [-0.378, -0.375] | -0.68 [-2.84, +1.53] |
| B, Field proof | +153.01 [+141.24, +165.35] | +148.031 [+147.993, +148.070] | +84.75 [+83.80, +85.70] |
| B, Reachability | -1.09 [-9.32, +7.88] | +0.759 [+0.749, +0.770] | -2.40 [-8.99, +4.66] |
| B, Arena | +7.55 [-6.60, +23.85] | -0.689 [-0.690, -0.688] | +11.46 [+5.91, +17.29] |
| C, Init + Std | +0.26 [-4.46, +5.21] | -0.187 [-0.189, -0.186] | +0.90 [-1.51, +3.37] |
| C, Field proof | -2.73 [-14.18, +10.26] | +0.005 [-0.005, +0.015] | +0.01 [-0.02, +0.04] |
| C, Reachability | +7.62 [-13.78, +34.35] | +0.075 [+0.063, +0.086] | -2.50 [-6.17, +1.31] |
| C, Arena | +0.09 [-5.15, +5.62] | -0.049 [-0.050, -0.048] | +0.82 [-3.43, +5.26] |

Negative changes indicate a smaller cost. The two Arena comparisons use
different blocks, so their elapsed times do not directly compare B with C.

Other processes used 269.8 CPU-seconds in the slowest B run and 45.5–68.5 in
the four A runs paired with B. Keep all four pairs. B raised peak RSS in all
four Arena pairs. The time interval for Arena includes zero. The field proof
alone was slower in all four pairs.

C avoided the extra work on the field proof. It raised branch mispredictions
on Arena by 1.13% [0.82, 1.44]. Its wall and RSS intervals include zero. Keep
the exact memo in both kinds of scope. A future bypass needs evidence about
reuse under substitution, including when a caller reenters the same expression
with the same arguments.

## Does a parent entry make its child redundant?

**A parent can capture all the same bindings as an argument and still
fail to replace its cache entry.** When another parent uses that child,
the evaluator may build it again. Test this separately from the
[graph inference experiments](PERFORMANCE-APPLICATIONS.md#can-the-graph-itself-carry-the-argument-check).

* A is `ff19e6a`. B skips the exact evaluation table for an argument of
  a short application when it is ready for neutral evaluation, the
  nonempty binding masks match and the normalized instance stays the
  same. Preserve the nearby cache, strict lookups, suspension owners
  and structural interning.
* C targets a different repeat. A lambda can have the same literal
  domain as its expected product. When both use the same environment
  at instance zero in an ordinary proof, check that the annotation
  really has a sort and evaluate it once. Reuse that value as the
  expected domain and proceed to the codomain. Repeat for aligned
  binders. Matching syntax alone cannot justify skipping the sort
  check. Reduction can discard an ill-typed argument.

[Four blocks on Intel](evidence/memo-parent.csv) used the
[native PGO build](#how-to-read-the-comparisons), fat LTO, mimalloc and
automatic workers. A took 130.39 ± 3.77 s and peaked at 8.32 ± 0.36 GiB
(means with 95% intervals). All twelve fresh passes matched the 162 accepts and
116 rejects. Both images also matched 2,044 generated outcomes.

| Change from A (%) | Wall time | User instructions | Peak RSS |
| --- | ---: | ---: | ---: |
| B · CSLib | +0.91 [-3.59, +5.63] | -0.586 [-0.589, -0.583] | +13.85 [+11.69, +16.05] |
| C · CSLib | +5.24 [-0.91, +11.78] | +0.471 [+0.469, +0.472] | -1.95 [-6.33, +2.63] |
| B · Arena | -0.41 [-3.92, +3.23] | -0.179 [-0.180, -0.178] | +10.76 [+3.94, +18.03] |
| C · Arena | +0.10 [-5.76, +6.32] | +0.485 [+0.485, +0.485] | -1.75 [-8.16, +5.11] |

CSLib ran alongside other files. Sample each process's high-water mark
and the sum of current RSS every 100 ms. The longest sampling gap was 121 ms rounded up. Use paired
log ratios with
95% Student intervals. These intervals cover four repetitions of the
same images. Keep all blocks, including those with competing processes.

B increased the managed peak on CSLib by 362,366,060 bytes. C reduced
charged work on 128 of 278 exports but increased total instructions.
Keep the original checks.

### Why did CSLib need more memory?

In a separate diagnostic, record the caller of each reservation that
sets a new worker high above 96 MiB. Associate the last high with the
job that set it. In [both runs](evidence/memo-parent-workers.csv), the
eight worker highs plus 992,717,984 bytes reproduce the corresponding
PGO build’s public peak exactly. The highs need not coincide in time.

A 50 MiB reservation to double the evaluation directory and extend its
rows set four of the eight highs in A and **all eight** in B. This
identifies the allocation at the peak. The rest of the live graph also
changed, so removing one reservation would not explain the entire
difference. Test the same growth change under both admission policies.

## Does reserving fewer rows save physical memory?

**A smaller budget charge and a smaller resident set are different results.**
In A (`ff19e6a`), doubling the first dense directory keeps 1,572,864 rows
and immediately reserves as many more. B packs four displaced row IDs
into a spare key during migration. Reserve 393,216 additional rows, enough
even if every old key moves. Only replace this overflow vector when it fills.
This defers 22.5 MiB per table. The growth limit adds eight bytes per saved graph.

Keep the retention allowance for the deferred rows. This matters because
the checker uses projected space to decide which graphs to save.
[Six CSLib checks](evidence/memo-overflow-cslib.csv) varied admission
(usual or skip covered children) and growth (normal, staged, staged with
allowance). Under usual admission, staging alone **raised** the managed
peak from 4,126,502,764 to 4,143,179,180 bytes. Including the allowance
lowered it to 3,959,297,356. Only that version restored the original
work count under both policies. These are deterministic charges from
separate diagnostic builds.

[Four fresh pairs](evidence/memo-overflow-arena.csv) ran AB, BA, BA, AB
on Intel with native O3, synthetic PGO, fat LTO, automatic workers and
mimalloc. Every pass matched 162 accepts, 116 rejects and all 278 work
counts. [Managed peaks](evidence/memo-overflow-charges.csv) fell on ten
exports, including 180 MiB rounded on Mathlib. They rose by 8 or 64 bytes
on 35. Peak RSS samples the sum of processes every 100 ms on Arena and
uses the process high-water mark on each local check. Sum the local times
and counts and take the larger peak. Changes use 95% Student intervals
on paired log ratios.

| Change from A (%) | Wall time | User instructions | Peak RSS |
| --- | ---: | ---: | ---: |
| Init + Std | +0.02 [−8.90, +9.81] | +0.133 [+0.130, +0.136] | −2.26 [−5.39, +0.97] |
| Arena | −1.25 [−7.95, +5.93] | +0.158 [+0.157, +0.159] | −0.62 [−6.51, +5.65] |

Mean Arena times were 130.74 ± 6.02 and 129.09 ± 5.24 seconds.
The reduction in managed capacity is repeatable. The observed elapsed
and resident changes could still be noise. The extra 2.29 billion
instructions motivate testing the SIMD scan on a full pass.

[Proofiler](evidence/memo-overflow-waves.csv) recorded 66.45 and
67.13 CPU-seconds with too few running or ready threads. The largest
worker symbol, `source_miss`, still accounted for about 205 sampled
CPU-seconds in each capture. These are two single traces. [Std counters](evidence/memo-overflow-slots.csv)
also give little evidence that growth altered instruction delivery.
The front end left 33.54 ± 0.45% and 33.71 ± 0.33% of slots unused.
Divide undelivered micro-ops by twice the sum of thread-any cycles on
this four-wide SMT2 processor. The 95% intervals are for the mean of four runs
per build, using host-wide counters that include other processes.

### Which code belongs in the lookup loop?

[Local comparisons](evidence/memo-overflow-local.csv) use four blocks
each. `local` and `release` use the production recipe. Other series use
native O2 with 24 codegen units, without PGO or LTO. Each candidate
matched 2,044 generated controls. The intervals describe repeat runs of
each image and do not correct for selecting among variants.

* `prefetch` hints operand rows during flattening, before a miss, both,
  or the next short lookup. Also try delaying neutral theorem applications
  and packing three or four bindings into exact keys.
* `rows` compares B with a length check instead of a saved limit,
  packing only on the first dense split and borrowing a theorem's
  judgment to check the preceding proposition. The last option required
  a completed original judgment. **None** of 1,173,071 probes on Init
  met all the conditions in a counter build. Retain the guard.
* `stores` avoids initializing the upper directory twice by appending
  complete groups or writing directly into spare capacity.
* `lookup` tests AVX2 sign masks to find displaced entries, then sharing
  probe code between exact and environment keys. Try the short cases,
  then all initial probes, with and without testing full equality first.
  `cold_wide` moves only the large or irregular inputs out of line.

The screening build favored moving the wide cases out of line on Init
by 0.074% [0.070%, 0.077%] in user instructions. With PGO it **added**
0.336% [0.331%, 0.341%] on the same input. Keep them together.
With B and the AVX2 mask, Init + Std instructions changed by
−0.041% [−0.043%, −0.040%] and elapsed time by +2.44% [−7.00%, +12.83%].
This does not establish a shorter check.

## How much space does a cached reduction need?

A worker used to append a 20-byte value and two four-byte answers to
separate vectors. One answer is the full weak head or an exact equality
witness. The other is the result before unfolding definitions. If this
second result is the owner, we only need a flag. A different result comes
from a projection, recursor or quotient eliminator. A projection has a
spare word. Recursors and quotient eliminators cannot also unfold ordinary
definitions, so they can use that cache word with a separate tag. The
interner still compares only the original term.

At 16 GiB, even spending the entire managed budget on 24-byte rows cannot
produce a value ID of 2³⁰ − 1. This leaves two status bits and an empty
sentinel. Select the layout at compile time. At **24 GiB** that sentinel
could be an ID, so use a separate word there and at 96 GiB. These profiles
use a single 28-byte row. No saving in GRH row width follows from this
change. Keep the old per-row allowance when deciding how much graph to
retain. Charge the actual layout to the resource budget.

### What else changes when a worker gets smaller?

Dropping the unused binding table and spare vectors removes **184 bytes**
from the worker snapshot. The binding index in use still checks every key
against the graph. The smaller header shifts the decision at the 512 MiB
handoff limit. On CSLib, compute the old and new decisions on the same
sequence of original graphs. [At 38 handoffs](evidence/value-handoffs.csv)
the new estimate would keep an index instead of discarding it. At one more,
both would discard an index but choose different ones. These are alternative
decisions on one trajectory. Later graphs can change after the first choice.

[Run a separate control](evidence/value-header.csv) with the smaller worker
and change only the estimate back. The extra 2,234 work units on CSLib
disappear. The peak charge stays 1,472 bytes below the original. This
isolates a cause on CSLib. It does not explain the change on Mathlib.

### What changed on all 278 checks?

Two independent comparisons use the Intel i5-10210U, automatic proof
workers, native O3, synthetic PGO, fat LTO and mimalloc. Each has four
order-balanced blocks. Each run checks all 278 exports in fresh processes.
The control in each is `ff19e6a`. Sum the Init and Std times and counters
in each block and take the larger peak. For Arena sample aggregate RSS
every 100 ms. The peak can miss short spikes. Use the paired log ratios
within each comparison for the 95% Student intervals, without adjustment
for screening multiple designs.

[Table experiment](evidence/value-staging.csv) B removes unused tables.
C adds staged overflow and AVX2 migration to B. [Value experiment](evidence/value-rows.csv)
B includes the same removal and lint cleanup. C adds the compact value
row to that B. The B images differ. Compare the C and B in the same
block for the incremental change. In a [direct repeat](evidence/value-repeat.csv)
A is the cleaned worker and B has compact rows. Use all four additional
pairs when reporting the eight-pair change. All 32 runs matched 162
accepts and 116 rejects each. [Resource charges by export](evidence/value-charges.csv)
are independent of the sampled working sets.

| Change | Workload | Wall % | User instructions % | Peak RSS % |
| --- | --- | ---: | ---: | ---: |
| Remove tables, B/A | Init + Std | +2.44 [+0.18, +4.75] | -0.0471 [-0.0500, -0.0443] | +0.77 [-1.50, +3.09] |
| Remove tables, B/A | Fresh Arena (278) | -0.43 [-6.35, +5.87] | -0.0253 [-0.0262, -0.0244] | -1.11 [-4.56, +2.46] |
| Add staging, C/B | Init + Std | -2.38 [-9.84, +5.70] | -0.0410 [-0.0454, -0.0366] | -0.52 [-2.24, +1.24] |
| Add staging, C/B | Fresh Arena (278) | +0.79 [-7.83, +10.23] | -0.0595 [-0.0605, -0.0585] | -0.11 [-0.84, +0.62] |
| Cleanup, B/A | Init + Std | -2.06 [-7.84, +4.08] | -0.0457 [-0.0485, -0.0429] | +0.04 [-1.63, +1.73] |
| Cleanup, B/A | Fresh Arena (278) | -4.10 [-13.57, +6.40] | -0.0251 [-0.0256, -0.0246] | -0.22 [-3.01, +2.66] |
| Compact rows, C/B | Init + Std | +2.09 [-1.26, +5.56] | -0.2888 [-0.2913, -0.2863] | -3.88 [-6.12, -1.59] |
| Compact rows, C/B | Fresh Arena (278) | +0.70 [-3.58, +5.17] | -0.3198 [-0.3203, -0.3193] | -1.37 [-5.39, +2.82] |
| Both changes, C/A | Init + Std | -0.01 [-8.35, +9.08] | -0.3344 [-0.3356, -0.3331] | -3.85 [-4.92, -2.77] |
| Both changes, C/A | Fresh Arena (278) | -3.43 [-9.94, +3.55] | -0.3448 [-0.3449, -0.3447] | -1.58 [-5.52, +2.52] |
| Direct repeat, B/A | Fresh Arena (278) | +1.22 [-4.23, +6.98] | -0.320 [-0.320, -0.319] | -0.02 [-3.48, +3.58] |
| All eight layout pairs | Fresh Arena (278) | +0.96 [-1.46, +3.44] | -0.320 [-0.320, -0.319] | -0.69 [-2.63, +1.28] |

**Keep the compact row for the smaller footprint.** In eight pairs
median RSS fell from 5.516 ± 0.039 to 5.386 ± 0.081 GiB, a change of
−2.36% [−3.85%, −0.85%]. L2 fills fell 1.35% [0.80%, 1.89%]. Managed
peak capacity fell for 52 exports, by up to 128 MiB. Only CSLib's work
charge changed, by +726. Peak RSS and wall time remain uncertain.

Specifically, the mean times were 125.17 ± 2.71 and 126.36 ± 2.53 s.
The [eight paired differences](evidence/value-pressure.csv) include
−5.51 [−11.32, +0.29] CPU-seconds in the checker processes, +16.22
[−5.29, +37.73] in other host activity and −1.17 [−4.88, +2.54] in
idle or I/O wait. The residual between the surrounding system samples
and eight times the elapsed interval averaged 0.03 CPU-seconds.
These quantities account for elapsed time. They cannot tell us how
fast the checker would have been on an otherwise idle machine.

The complete change, including the header cleanup, took
126.83 ± 5.68 s against 131.37 ± 8.16 s in the four shared blocks.
These measurements still allow a wall-time regression. Leave staged
overflow and the SIMD split out. Their incremental wall-time
effect is unresolved and they add another growth policy.

### Where was there time to save?

[Two Proofiler traces](evidence/value-timeline.csv) compare the original
control with the compact worker. Each covers all 278 exports once. Between
the two, sampled time in `source_miss` went from 205 to 202 worker CPU-seconds.
On the compact build the checker lacked runnable threads for 66.99 CPU-seconds.
Of these, 39.75 preceded the first proof team and 14.81 fell in the next gap
between teams. During the main Mathlib worker interval only 1.56 of 346.20
physical core-seconds had neither lane checking an export. The trace
bounds missing exit times. It does not measure run-to-run variation.

[Top-down counters on Init](evidence/value-slots.csv) give no clear shift
between stages. In four paired blocks the fraction of undelivered slots
changed by +0.76 percentage points [−1.10, +2.62]. The backend share by
subtraction changed by −0.54 [−1.27, +0.18]. Use [the two event groups and
SMT correction](README.md#top-down-cpu-analysis) with all CPUs included, so other host
work can contribute to these numbers.

### Can the checker avoid constructing the values instead?

[Local screens](evidence/value-local.csv) use four blocks on Init, Std
or both. Only `worker` and `release` use the production recipe. The other
screens use native O2 with 24 codegen units and no PGO or LTO. Each candidate
matched 2,044 generated controls. The `values` series uses the first layout
at 16 GiB. Its width calculation would have selected the wrong layout at
24 GiB. The corrected build above has a boundary test and passed the Rust
unit suite at 16, 24 and 96 GiB.

[Separate counters](evidence/value-probes.csv) report one diagnostic
execution per design on Init. A hit here counts the event named in each
row. These schedules still check every argument, even a discarded proof.

* `paths/meet` follows different transparent definitions until two heads,
  universe instances and operand lists match exactly. Only 2,944 of
  90,588 probes met. Instructions rose 0.600% [0.597%, 0.603%].
* `paths/spine` keeps an application suspended across comparisons. It
  answered 373,275 of 959,140 comparisons but increased L2 fills by
  8.67% [6.15%, 11.26%] and wall time by 4.94% [4.05%, 5.83%].
* `learning/scan` inspects the signature to delay neutral proofs. Of
  2,745,242 ready misses it delayed 35,482. The run recorded only 1,795
  subsequent successful forces of these recipes. Even so, instructions
  rose 5.227% [5.224%, 5.229%]. Keeping the scan and suppressing the delay
  (`detect`) cost 5.236% [5.232%, 5.240%].
* `learning/learn` reuses completed proof classifications during argument
  checking. The Init time changed by −1.89% [−2.55%, −1.23%]. On Std the
  change was −0.67% [−2.05%, +0.73%] while CPU time rose 0.50%
  [0.11%, 0.89%]. Only 86 of 2,728,459 ready misses were
  delayed on Init. The timing alone is weak evidence for saved evaluation.

The remaining series vary table headers (`cost`), source bucket locality
(`placement`), direct arguments and return substitutions (`calls`), value
width and retention weight (`fields`), colocation (`values`), pending
substitutions and adjacent graph rows (`check`). The `memo` series tests a
[quotient-based key](https://link.springer.com/article/10.1007/s00453-022-00996-y)
that recovers bits from the home bucket against a fixed-width key. Both
retain exact overflow records. Both add over 1% instructions on Init.

The `split` series grows the linear-probe node index in place. Start after
an empty slot and visit wrapped clusters in probe order. After removing
a row, both halves have a vacancy at its old position, so reinsertion
cannot reach the next unvisited row. Try leaving stationary home rows
alone (`keep_home`), then reinserting everything (`move_all`). Both lower
the peak charge on Init by about 8 MiB but add 0.28–0.30% instructions
and neither shows a clear RSS saving there or on Std.

## Which part of an inference key needs storage?

A checked term depends on its source, its typed scope and its universe
instance. The prototype gives instance zero its own map, so the key
can omit that word. Other instances use all three. Both tables store the
actual result and its checked flag. Together they own one proof history.
No eviction or extra query is required. Each map pays its own growth and
overlap charge, so a split can cost space when both are near a resize.

**Measure the resulting high-water marks on every input.** With the
16 GiB profile a zero-instance entry needs 12 payload bytes instead of
16. On [52 of 278 exports](evidence/inference-split-charges.csv) the
managed peak fell. The others stayed level. Cedar saved 127 MiB,
con-leche 113 MiB and Mathlib 41 MiB. This is capacity charged during
checking. The concurrent resident set is a separate measurement.

**Why did the work charge change on CSLib?** For graph retention
the prototype estimates the cost of a single full-key table, as before.
The snapshot itself grew by 32 bytes. At CSLib declaration
368,886 the estimate went from 536,870,908 to 536,870,940 bytes, crossing
the 512 MiB threshold. The worker discarded the 128-byte cell index.
We subtracted 32 bytes from the estimate alone in a replay. This
restored the original work charge of 7,237,663,255 instead of 7,237,662,529.
Both replays still charged the new peak of 3,928,412,172 bytes. All
other exports had identical work.

### Does it help the full check?

Use the i5-10210U, eight logical CPUs, automatic workers, native O3,
synthetic PGO, fat LTO and mimalloc. Start a new checker for each
export. Use external perf counters. Sum Init and Std, taking the
larger RSS. On Arena sample the sum of resident sizes every 100 ms.
Every full pass matched 162 accepts and 116 rejects. Times below
are arithmetic means ± 95% Student intervals over four blocks per
comparison. Changes use paired 95% Student intervals on log ratios,
converted back to percentages. The intervals describe repeat runs of these
binaries on a shared host.

[Local runs](evidence/inference-split-local.csv) ·
[Full Arena runs](evidence/inference-split-arena.csv) ·
[Thread samples](evidence/inference-split-teams.csv)

Compare each variant with A (`2753175`). In the first full experiment
B reads one record ahead and C splits the keys. In the confirmation B
splits the keys with combined cache statistics and simplified retention
accounting. The two implementations have identical work and managed
peaks on all 278 exports. They are different optimized binaries. In
the local file each variant has its own control.

| Variant | Arena time (s) | Time Δ % | CPU Δ % | Instructions Δ % | Peak RSS Δ % | Median RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Reader | 127.015 ± 4.195 → 131.023 ± 9.022 | +3.10 [-5.42, +12.38] | +0.26 [-1.03, +1.57] | +0.414 [+0.413, +0.415] | -0.61 [-3.04, +1.89] | -1.25 [-2.46, -0.02] |
| Keys | 127.015 ± 4.195 → 132.069 ± 3.756 | +3.98 [-1.92, +10.24] | +0.94 [-0.65, +2.56] | -0.038 [-0.039, -0.036] | -1.15 [-4.69, +2.51] | -2.59 [-8.31, +3.49] |
| Clean keys | 122.855 ± 3.623 → 127.844 ± 1.199 | +4.07 [+1.25, +6.98] | +0.82 [+0.30, +1.34] | -0.043 [-0.044, -0.042] | -1.70 [-6.83, +3.72] | -1.55 [-4.69, +1.69] |

The clean version added 4.99 s [1.57, 8.40] per Arena run with perf.
Divide the change in CPU-seconds by eight. Checker service increased
0.92 s [0.34, 1.50], other host activity increased 4.22 s [1.63, 6.81]
and idle time changed by −0.16 s [−1.12, +0.80]. The terms use slightly
different time boundaries. Longer runs also expose the checker to more
outside activity. Subtracting the difference would not identify the
cause. Compare [four additional full pairs](evidence/inference-split-direct.csv)
in the reverse order without perf. Use the same two binaries, allocator
and memory sampling. Keep these pairs consecutive, with no overlapping
local builds.

Without perf, Arena took 127.035 ± 6.478 s on A and
125.070 ± 4.546 s with the split. The time change was
−1.53% [−7.67%, +5.02%] and the CPU change was −0.15% [−1.38%, +1.08%].
Peak RSS changed by −1.88% [−7.95%, +4.59%] and median RSS by
−1.44% [−5.11%, +2.38%]. These runs leave both a speedup and
a slowdown plausible. Keep the single table. The managed savings
are real, but there is no clear drop in peak RSS to offset the timing risk.

**How far can scheduling take us?** A used 895.795 ± 12.034 CPU-s.
At that service cost, dividing by eight gives 111.97 s [110.47, 113.48] even
with perfect occupancy. The minute allows 480 CPU-s, so checking needs
at least 46.4% [45.7%, 47.1%] less CPU time. This bound assumes the measured
cost per operation stays fixed. Changes to instruction count, cache
behavior or frequency can change that cost.

### Can overlapping reads start the proof team sooner?

During application decoding, parse the next application early, then
prefetch only its already stored children. Validate it in input order.
Test the mechanism on two streams of 2²⁰ applications after a sort.
Generate two 32-bit words per row with the recurrence
`x = 1664525 * x + 1013904223` modulo 2³², starting at 231.
For row i, wide uses the upper 32 bits of each x × i. Near uses row zero
when i modulo 256 is at most 32 and otherwise uses
`i - 1 - x % 32`. Both streams have zero declarations. Across eight
blocks the wide stream took 37.00% less time [35.25%, 38.71%] with
lookahead and prefetch. On near the change was −0.08% [−1.79%, +1.65%].

On Arena the reader saved 1.53% of L2 fills [0.43%, 2.61%], while
instructions rose 0.414% [0.413%, 0.415%]. Mathlib first reached eight
threads at 36.53 ± 2.00 s in A and 37.18 ± 3.24 s in B, a paired
change of +1.71% [−9.28%, +14.02%]. Use the midpoint of the interval
between the last observation below eight threads and the first at or
above eight. This approximates team creation. It cannot say which
threads were running. Leave the reader unchanged.

Use [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/44f6c1e)
to check actual dispatches. In one separate trace each of A, the reader
and the cleaned keys, [gaps with too few runnable threads](evidence/inference-split-service.csv)
were 66.99, 66.92 and 67.52 CPU-s. The intervals in the file bound
missing exits. They do not measure repeatability. The gap with work
ready varied more, from 21.24 to 50.33 CPU-s. With the cleaned keys
the [first 10.97 s](evidence/inference-split-waves.csv) accounted for
38.71 CPU-s of shortfall. While the Mathlib team was alive, the checker
used 90.2–95.9% of both siblings' combined time on each
[physical core](evidence/inference-split-cores.csv). Even perfect
occupancy at the measured CPU cost would miss the target. The worker
samples still assign about 200 CPU-s to `source_miss`, including
inlined lookups and application construction.

### What happened inside the evaluator?

Use the [pilot runs](evidence/inference-split-pilots.csv) to assess the
mechanisms separately. These use native O2 with 24 codegen units and no
PGO or LTO. A is the same source in every trial. Four blocks per
comparison cover Init and Std, five for the pipeline. Each image passed
2,044 differential checks. [Event counts](evidence/inference-split-events.csv)
come from separate builds with thread-local counters on the same inputs.

* **Frames** B flattens nested application misses into a loop. It handled
  12,274,963 of 30,679,569 misses in the nearby cache but added 2.23%
  CPU time [1.10%, 3.38%]. C carries pending domains through chains of
  private argument checks. It inlined 848,297 of 2,513,414 transitions,
  while L2 fills rose 5.29% [4.11%, 6.48%]. D retains the original
  suspension in a forwarding row and compares substitutions before
  forcing its peer. The original suspension resolved 16,873 of 286,356
  probes. Wall time rose 3.97% [0.42%, 7.65%].
* **Pipeline** B prepares exact short keys and prefetches independent
  sibling lookups. C removes only the hint, D looks ahead one operand
  and E issues direct probes before the readiness test. Following
  [asynchronous memory access chaining](https://www.vldb.org/pvldb/vol9/p252-kocberber.pdf),
  B keeps just the immutable key between stages. Processing a sibling
  can invalidate a pointer or fill a vacancy. Here prefetching
  alone (B versus C) saved 1.76% of L2 fills [0.73%, 2.77%]. Including
  preparation (B versus A), instructions rose 5.238% [5.237%, 5.239%]
  and CPU time rose 3.61% [2.62%, 4.60%].
* **Operand** B gathers bare arguments directly from the binding mask,
  C reuses a previous call's structure with fresh bindings and D
  dispatches through the constant slot. **Coverage** B recognizes the
  direct gather and C performs it with the full memo. **Binding** B
  scans the telescope first, C selects a returned argument by index
  and D skips unread substitutions.
* **Reader** B parses one row early, C adds prefetch and D batches four
  rows. **Keys** B splits on instance zero, C also requires empty
  scope and D gives those closed terms a third table.

### Can one call pass its checked arguments to the next?

The [prefix and forward screens](evidence/application-transfers.csv) use
the same Init + Std protocol as the other pilots. Each compares three
changes with A (`2753175`) in four blocks. The release row repeats the
shape test in a new set of four blocks with native O3, synthetic PGO,
fat LTO and mimalloc on both sides.

Each prototype passed 2,044 differential cases,
38 forced and unused argument cases, 246 substitution cases and 672 new
checks of shared prefixes and forwarding functions. The new cases include
invalid arguments under ignored binders, swapped arguments, changed
domains and distinct proofs of the same proposition. Require identical
outcomes including declines. Work and storage charges can change.

| Screen | Elapsed Δ % | CPU Δ % | Instructions Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: |
| Prefix B · Resume checked prefix | +3.54 [-5.45, +13.39] | +1.93 [+0.22, +3.67] | +1.135 [+1.134, +1.137] | +1.81 [-0.46, +4.13] |
| Prefix C · Forward checked functions | -0.28 [-2.79, +2.29] | -0.03 [-0.38, +0.32] | +0.223 [+0.221, +0.226] | +0.77 [-3.82, +5.57] |
| Prefix D · Reuse completed operands | +0.87 [-1.19, +2.98] | -0.26 [-1.76, +1.26] | +0.548 [+0.546, +0.550] | -0.80 [-2.37, +0.79] |
| Forward B · Test shape first | -3.63 [-10.32, +3.55] | -1.47 [-3.80, +0.92] | +0.199 [+0.196, +0.203] | +0.33 [-2.59, +3.35] |
| Forward C · Reuse the current check | +2.54 [-10.78, +17.86] | +0.55 [-3.98, +5.29] | +0.241 [+0.241, +0.242] | -1.27 [-3.12, +0.61] |
| Forward D · Repeat prefix C | +3.51 [-7.29, +15.57] | +0.08 [-2.38, +2.61] | +0.224 [+0.223, +0.224] | +0.26 [-1.80, +2.36] |
| Release B · Test shape first | +0.95 [-6.59, +9.11] | +0.67 [-1.57, +2.97] | +0.291 [+0.286, +0.295] | -0.27 [-6.06, +5.88] |

[Separate counters](evidence/application-transfer-events.csv) help
distinguish a successful lookup from work removed downstream. These are
counts from one diagnostic run per input. Both panels share the diagnostic
runs for the control and the original forwarding experiment.

* **Prefix B** resumes at the next dependent binder of a checked shared
  prefix. The source and typed environment must match. Every argument
  must have a real binding in the saved chain. Evaluation can also read
  the original values from this chain. The checker reused 148,424 of
  3,728,611 prefixes and evaluation reused 564,046 of 8,752,603.
  Admissions to the evaluation table fell by just 7,170 out of 20,194,296.
* **Prefix D** follows completed suspensions when constructing a new
  application or binding its next parameter. It preserves the original
  identities in typed scopes and let bindings. It replaced 1,800,344 of
  60,888,596 operands and 555,783 of 12,266,859 substitutions. L2 fills
  fell 1.48% [0.29%, 2.65%], but admissions to the evaluation
  table rose by 19,507.
* **Prefix C and forward D** replace a checked function like
  `fun x y => f x y` with an existing value for `f`. Each binder must
  be forwarded in order and absent from the captured head. **Forward B**
  tests this shape before consulting the typing table. The number of
  probes fell from 3,360,496 to 517,283. The two executions contracted
  29,693 and 29,896 functions respectively. **Forward C** attempts this
  only after checking an argument on a cache miss. That path contracted
  20,850 of 992,097 candidates without a separate typing lookup.

The fastest mean in the second screen came from testing the shape first.
Repeating that comparison with the release recipe increased L2 fills
2.01% [0.56%, 3.48%] and branch misses 1.79% [1.66%, 1.92%]. Each
candidate added instructions and the timing intervals include zero.
Keep the existing evaluator. These local screens cannot establish
an effect on full Arena time.

## When does removing a binding grow the graph?

An untyped extension of the empty environment has just one input, a
value ID. In B, encode it in the low 31 bits of the environment ID and
set the high bit. The 16 GiB budget rules out that many physical rows
of 12 bytes. Larger profiles that can reach the tag, including 96 GiB,
use ordinary nodes. Typed extensions always keep their annotations.
A singleton has no writable first-child slot, so its children use the
ordinary graph index. Read an in-range physical row first. Testing the
high bit on every read instead cost 2.15% [2.148%, 2.152%] more
instructions than A on Init and Std.

[One counter run per input](evidence/lookup-events.csv) counted 7,061,306
inline bindings among 40,677,867 requests. Graph index probes fell from
32,109,422 to 27,230,882. Downstream reuse changed too. On
`perf/magma-list-deep-n36`, 725 fewer hits and 678 additional admissions
pushed peak evaluation entries from 130,495 to 131,173. That exceeded
the 131,072-entry growth threshold by 101 rows. The directory doubled
from 262,144 to 524,288 slots. The 10 MiB replacement was charged while
the 5 MiB table was still live.

The [four-way check](evidence/lookup-pilots.csv) repeats this case and
`reachability` with the large-table growth rule applied at every size.
Allow six entries per eight slots on average. Four repeats gave the
same managed byte counts in each configuration.

| Managed peak (MiB) | A · Original | B · Denser table | C · Both | D · Compact bindings |
| --- | ---: | ---: | ---: | ---: |
| Magma, depth 36 | 30.32 | 30.32 | 30.32 | 40.31 |
| Reachability | 767.46 | 769.28 | 792.31 | 790.29 |

The denser evaluation table avoided the first spike. On the second
input the index of interned graph nodes grew from 16 to 32 MiB.
Changing the evaluation table's growth rule could not prevent it.

### Did compact bindings improve the complete check?

Compare A (`2753175`) with compact bindings alone on the i5-10210U.
[Local](evidence/lookup-pilots.csv) and [Arena](evidence/binding-arena.csv)
use native O3, synthetic PGO, fat LTO, tuned mimalloc and automatic
workers. Each full pass checked all 278 original exports in fresh
processes, with 162 accepts and 116 rejects. Report means ± 95% Student
intervals and paired changes with 95% Student intervals on log ratios.
Each block includes both builds. Sum Init and Std and take the higher
of the two process peaks. For Arena, sample combined checker RSS.

**Init and Std, four pairs**

| Metric | A | B | Change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 9.152 ± 0.687 | 9.299 ± 0.364 | +1.666 [-9.193, +13.825] |
| CPU (s) | 45.138 ± 0.781 | 45.707 ± 0.407 | +1.264 [-1.239, +3.830] |
| Instructions (G) | 80.167 ± 0.001 | 79.996 ± 0.003 | -0.212 [-0.217, -0.208] |
| L2 fills (G) | 2.618 ± 0.028 | 2.574 ± 0.020 | -1.668 [-2.939, -0.381] |
| Mispredictions (G) | 0.697 ± 0.001 | 0.716 ± 0.002 | +2.640 [+2.314, +2.968] |
| Peak RSS (GiB) | 2.231 ± 0.064 | 2.242 ± 0.065 | +0.473 [-5.088, +6.359] |

**Full Arena, four pairs**

| Metric | A | B | Change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 127.449 ± 3.666 | 127.085 ± 1.463 | -0.275 [-2.848, +2.366] |
| CPU (s) | 907.385 ± 5.987 | 909.343 ± 7.068 | +0.216 [-0.748, +1.188] |
| Instructions (G) | 1443.059 ± 0.009 | 1442.717 ± 0.006 | -0.024 [-0.025, -0.023] |
| L2 fills (G) | 49.603 ± 0.114 | 49.545 ± 0.135 | -0.116 [-0.449, +0.219] |
| Mispredictions (G) | 11.738 ± 0.009 | 12.031 ± 0.017 | +2.493 [+2.371, +2.615] |
| Peak RSS (GiB) | 8.241 ± 0.339 | 8.102 ± 0.259 | -1.681 [-4.839, +1.581] |
| Median RSS (GiB) | 5.439 ± 0.142 | 5.486 ± 0.190 | +0.858 [-4.409, +6.415] |

[Managed peak](evidence/binding-charges.csv) fell on 27 exports,
rose on eight and was unchanged on 243. Charged work fell on 37
and rose on 20. These are per-export accounting changes. The RSS
measurements include physical pages in use by simultaneous processes.
Host memory controllers recorded 1325.066 ± 44.986 → 1307.868 ± 21.700 GiB including other processes,
a change of −1.29% [−4.17%, +1.69%].

Keep the physical node. The compact encoding retired 0.024% fewer
instructions but added 2.49% [2.37%, 2.62%] branch misses. The complete
checks did not resolve a gain in elapsed time, CPU time or peak RSS.

To identify the controls in the pilot file, `bindings` tests compact
IDs, an explicit tag test and bypassing only the first child of the
empty environment. `density` and `boundary` use the four configurations
in the memory table. `production_binding` compares the original and
compact encoding in release builds. Read each group's arms alphabetically,
starting with the original in A.

### Could a different evaluator avoid the lookup?

The [control trace](evidence/inference-split-service.csv) attributed
202.46 of 815.86 worker CPU-seconds to `source_miss`, including inlined
code. These prototypes targeted work on either side of that call.
They ran the ordinary checker with the following changes.

* **Compare** checks a substituted result against an existing type
  before building the result. **Edge** gives an argument a one-byte
  link to a nearby application and verifies the full application on reuse.
* **Substitute** transfers a checked argument from a function applied to
  fresh assumptions in order. Require a matching operator and subject
  after capture-avoiding substitution, with every preceding argument
  independently checked. The shortcut applied to 1,682 of 7,369,682
  requests. In 120 generated cases the control and prototype both
  accepted 27, rejected 63 and returned 30 semantic declines. Six
  accepted cases used the shortcut. A check at two identical arguments
  never licensed a proof for two arbitrary arguments.
* **Tree** executes ready applications on an explicit stack, reusing
  the parent's proof of readiness. It handled 3,403,386 nested application
  misses this way, preserving publication order and the measured charges
  on both inputs. **Closed** places an evaluation and an independent
  inference result in a shared, directly addressed cell. Full source
  identity is required and collisions use the ordinary tables.
* **Operators** compares the types and values of two partially applied
  functions before checking repeated calls with equal argument tails.
  The two diagnostics recorded 3,381 hits on previously proved pairs.

| Compared with A | Elapsed Δ % | CPU Δ % | Instructions Δ % | L2 fills Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: |
| Compare | +8.65 [+2.84, +14.78] | +7.65 [+4.36, +11.04] | +8.885 [+8.882, +8.888] | +2.67 [+1.35, +4.01] | -1.92 [-5.80, +2.12] |
| Edge | -1.63 [-6.14, +3.09] | -0.36 [-1.93, +1.24] | -0.015 [-0.017, -0.012] | +0.48 [-1.01, +1.99] | -0.27 [-3.07, +2.62] |
| Substitute | +0.55 [-2.66, +3.85] | +2.35 [+1.49, +3.22] | +2.273 [+2.271, +2.275] | +4.22 [+2.81, +5.66] | +1.12 [-1.37, +3.68] |
| Tree | +1.05 [-1.21, +3.37] | +2.88 [+2.03, +3.74] | +0.628 [+0.627, +0.630] | +4.50 [+3.83, +5.18] | +0.76 [-4.44, +6.25] |
| Closed | +0.56 [-3.56, +4.86] | +1.19 [+0.35, +2.03] | +0.837 [+0.836, +0.837] | -0.55 [-1.09, +0.00] | +1.62 [-0.69, +3.98] |
| Operators | +1.16 [+0.02, +2.30] | +1.31 [+0.81, +1.81] | +0.914 [+0.913, +0.915] | +4.16 [+1.89, +6.48] | +1.70 [-0.61, +4.07] |

For [these local screens](evidence/lookup-pilots.csv), A is the
same source built with native O2, 24 codegen units and no LTO or PGO.
Each row compares against its own A. The `consumers` group tests
compare and edge in order, `substitution` starts with substitute,
`evaluation` tests tree and closed, and `operators` tests operators.
Use four paired blocks for groups with two to four builds and five
blocks for groups of five. Measurements cover complete Init and Std
checks. The [event counts](evidence/lookup-events.csv) come from
separate diagnostic binaries. Each prototype also passed 2,044
differential cases. These screens do not establish full-suite timing.

### What did the optimizer change?

Both direct caches test an expression slot and a universe instance.
Store these next to each other and compare them as a two-word array.
In the release build, one hot leaf lookup used a 64-bit comparison in
place of two loads and two XORs. It also gained a separate branch
for an empty slot. Keep both validity checks.

| Compared with A | Elapsed Δ % | CPU Δ % | Instructions Δ % | L2 fills Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: |
| Leaf | -0.28 [-2.20, +1.67] | +0.00 [-0.58, +0.59] | -0.590 [-0.591, -0.588] | -0.99 [-2.10, +0.14] | -0.62 [-1.35, +0.10] |
| Backing | +0.86 [-3.41, +5.31] | -0.38 [-1.11, +0.36] | -0.030 [-0.032, -0.029] | -2.61 [-3.95, -1.25] | +0.33 [-1.01, +1.69] |
| Both | +2.26 [-3.22, +8.05] | +0.24 [-0.39, +0.86] | -0.620 [-0.623, -0.618] | +1.33 [-0.15, +2.83] | +0.50 [-0.58, +1.59] |
| Leaf · release | +2.44 [-3.42, +8.65] | +0.42 [-0.49, +1.33] | +0.116 [+0.111, +0.121] | +2.64 [+1.54, +3.75] | +1.09 [-0.57, +2.78] |
| Joint · release | -0.75 [-6.66, +5.53] | -0.10 [-2.57, +2.43] | +0.128 [+0.127, +0.130] | -1.47 [-2.74, -0.19] | +1.49 [-3.73, +6.99] |

The last three arms of `substitution` change the direct leaf cache, its
backing table, then both. `production_keys` B repeats the direct leaf
change under O3, PGO and fat LTO. `production_joint` changes the two
direct caches, leaving their backing tables unchanged. The pilot instruction saving
for direct leaf lookups did not carry over to the release build.

## How many recent application results should a worker keep?

On the [original lookup stream](evidence/lookup-events.csv), keep a
separate direct table for each power of two from 32 to 16,384 entries.
Probe them all before the real lookup returns. Replay each actual
publication in each table, matching source, level instance and all
bindings read by the source. Use a separate generation per attempt.
Check the 128-entry answer on every request. Both inputs reproduced
every hit and miss. Larger tables can change the future request stream,
so use this replay only to choose experiments.

| Direct entries | 32 | 64 | 128 | 256 | 512 | 1,024 | 2,048 | 4,096 | 8,192 | 16,384 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Init hit rate (%) | 17.4 | 24.1 | 31.3 | 34.7 | 37.0 | 38.7 | 39.6 | 40.2 | 40.5 | 40.6 |
| Std hit rate (%) | 17.8 | 24.4 | 31.9 | 35.4 | 37.9 | 39.5 | 40.5 | 41.1 | 41.4 | 41.5 |

In real checks, doubling from 128 to 256 cut misses from 30,679,569 to
29,005,613. Splitting the same 4 KiB between a primary table and a
second hash for displaced entries cut misses to 27,947,018 but increased
CPU time. That design needs another probe and moves entries on displacement. Doubling the single table again raised L2 fills.

| Compared with A | Elapsed Δ % | CPU Δ % | Instructions Δ % | L2 fills Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: |
| 256 | -0.08 [-2.70, +2.62] | -0.92 [-1.55, -0.29] | -0.554 [-0.555, -0.553] | -1.12 [-2.73, +0.52] | -0.60 [-1.77, +0.59] |
| 2 × 64 | +0.84 [-2.17, +3.94] | +1.65 [+0.81, +2.48] | +1.580 [+1.580, +1.581] | +1.92 [+0.52, +3.34] | +1.11 [-1.12, +3.39] |
| 2 × 128 | +4.15 [-2.86, +11.67] | +3.07 [+1.27, +4.90] | +1.607 [+1.606, +1.607] | +5.40 [+2.90, +7.97] | +1.19 [-0.59, +3.01] |
| 2 × 128 · second hash | +4.17 [-1.09, +9.70] | +2.79 [+1.26, +4.34] | +1.305 [+1.304, +1.306] | +3.10 [+1.68, +4.53] | -0.31 [-2.51, +1.93] |
| 512 | -1.51 [-4.29, +1.35] | -0.22 [-0.71, +0.27] | -0.645 [-0.647, -0.644] | +5.27 [+3.41, +7.18] | +1.88 [-2.93, +6.91] |
| 1,024 | +3.79 [-2.81, +10.84] | +1.18 [+0.31, +2.05] | -0.715 [-0.716, -0.715] | +8.15 [+5.89, +10.46] | +0.64 [-4.30, +5.84] |
| 1,024 · paired key | +1.28 [-6.46, +9.66] | +1.20 [-0.24, +2.66] | -1.439 [-1.439, -1.438] | +10.96 [+9.00, +12.95] | +1.07 [-0.71, +2.88] |
| 256 · release | +0.45 [-0.74, +1.65] | -0.44 [-0.97, +0.10] | -0.532 [-0.537, -0.527] | -0.31 [-1.44, +0.83] | -0.76 [-2.56, +1.08] |

Use five balanced blocks for the first four rows, then four per
comparison. The releases use native O3, synthetic PGO and fat LTO.
The other local trials use native O2. Intervals are paired 95%
Student limits on log ratios.

The [local trials](evidence/lookup-pilots.csv) compare with 128 entries.
`associativity` B uses a single bank, C uses two banks of 64, D uses
two of 128 and E uses a different hash in the second bank. Both banks
use the source for placement. A hit still requires the same universe
instance and binding values. `capacity` B and C double the table again
in successive steps. D also compares the key words together.
`production_keys` C repeats 256 entries with synthetic PGO and fat LTO.

### Does the extra 2 KiB help the whole proof?

Keep 128 entries. The extra space saved instructions in all four
pairs. The CPU-time estimate changed sign when omitting one pair at
a time (−0.51% to +0.04%). We could not establish a time saving.

Repeat the local test as a [four-way comparison](evidence/application-cache-training.csv)
on Init and Std. A and B use the original synthetic training mix.
C and D also train on binary trees of dependent arguments. A and C
use 128 entries, B and D use 256. With the broader training mix, D
versus C saved 0.62% of instructions [0.62%, 0.63%] but added 1.99%
L2 fills [0.97%, 3.02%]. CPU time changed by +0.13% [−2.78%, +3.13%].

A uses 128 entries at `2753175`. B uses 256 entries with exactly the
same key and lookup policy. Use native O3 with synthetic PGO, fat LTO,
tuned mimalloc and automatic workers on all eight logical CPUs of
the i5-10210U. Each pass starts a new process for each of the original
278 inputs. Order the pairs BA, AB, AB, BA. Check 162 accepts and
116 rejects, including diagnostics and the first failing declaration.
The image and input hashes must agree on repeat. Errors on means and
paired log ratios use 95% Student intervals across the four blocks.

Charged work fell on 31 exports and rose on five. Managed peak fell
on four and rose on nine. The largest increase was 16,928,488 bytes
on CSLib (+0.424%). Total host traffic changed by −2.03% [−11.49%,
+8.43%], including other processes. In the first block the host spent
70.07 fewer CPU-seconds outside the checker during B. In the last it
spent 42.54 more. Keep all four blocks.

| Metric | A | B | Change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 132.470 ± 7.197 | 129.795 ± 6.304 | -2.010 [-9.457, +6.051] |
| CPU (s) | 909.686 ± 8.460 | 908.187 ± 5.130 | -0.164 [-1.316, +1.001] |
| Instructions (G) | 1443.063 ± 0.012 | 1438.387 ± 0.014 | -0.324 [-0.325, -0.323] |
| L2 fills (G) | 49.707 ± 0.244 | 49.938 ± 0.408 | +0.464 [-0.767, +1.712] |
| Mispredictions (G) | 11.745 ± 0.019 | 11.775 ± 0.025 | +0.257 [-0.059, +0.574] |
| Peak RSS (GiB) | 8.228 ± 0.173 | 8.256 ± 0.436 | +0.298 [-3.901, +4.680] |
| Median RSS (GiB) | 5.402 ± 0.087 | 5.524 ± 0.229 | +2.237 [-2.351, +7.041] |

[Full passes](evidence/application-cache-arena.csv) · [Managed charges](evidence/application-cache-charges.csv) · [CPU timelines](evidence/application-cache-cpu.csv)

### Where did the cores go idle?

Use a separate [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler)
run per image. Check its resource charges against that image's timed
pass. Each capture used context switches and user cycle samples with
branch histories. Distribute each worker's CPU time across its samples
and count only the sampled instruction, including inlined code. The
per-core range below covers both hardware threads of each physical core
while Mathlib's proof workers ran. Count every checker process in that
window. These are single observations. Bounds for missing exits in the
CSV describe incomplete scheduling records, without measuring run-to-run
variation.

| Image | Worker CPU (s) | In `source_miss` (s) | Shortfall before first team (CPU-s) | Whole-run shortfall (CPU-s) | Gap with ready work (CPU-s) | Busy per core |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 815.9 | 202.5 | 39.75 | 67.0 | 28.5 | 94.9–98.0% |
| Compact bindings | 821.3 | 204.8 | 40.4 | 72.6 | 87.2 | 88.8–93.0% |
| B | 825.9 | 200.9 | 40.5 | 66.7 | 56.7 | 92.7–95.4% |

In B the first 11.46 seconds accounted for 61% of time lost to a shortage
of runnable work. The extra cache did little to move that boundary.
Even with all eight logical CPUs busy, B would need to give up about
428 of its 908 CPU-seconds in the timing runs to fit in a minute.

## Which parts of a proof can stay unevaluated?

Test three changes in isolation on Init and Std. Each prototype checks
the original input and calls the ordinary evaluator on unsupported
cases. A is `2753175`. The [paired measurements](evidence/worker-pilots.csv)
use native O2 with 24 codegen units for screening and native O3 with
synthetic PGO and fat LTO for release. Sum wall and CPU time, instructions
and L2 fills within each block. Take the higher of the two process peaks.
Intervals use four blocks and paired 95% Student limits on log
ratios. The [counters](evidence/worker-events.csv) come from separate
diagnostic checks. In `first_use`, B delays arguments and C reuses
sorts in products. The `product_pgo` and `stacks` series compare B
with A. The `binary` counters describe the separate training trial.

| Compared with A | Elapsed Δ % | CPU Δ % | Instructions Δ % | L2 fills Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: |
| Delay | +4.80 [-2.86, +13.06] | +3.86 [+2.24, +5.50] | +2.809 [+2.805, +2.813] | +2.37 [-1.28, +6.15] | +2.27 [-1.53, +6.22] |
| Products | +1.38 [-1.70, +4.55] | +0.16 [-0.98, +1.31] | -0.568 [-0.570, -0.567] | -1.93 [-3.25, -0.59] | +0.53 [-5.02, +6.40] |
| Products · release | -0.60 [-8.58, +8.07] | +0.48 [-0.39, +1.36] | -0.345 [-0.347, -0.342] | +4.98 [+3.00, +7.00] | +0.38 [-1.63, +2.43] |
| Stacks | +3.16 [-4.28, +11.19] | +7.32 [+5.69, +8.97] | +7.379 [+7.376, +7.381] | +10.48 [+7.15, +13.91] | -1.24 [-6.74, +4.57] |

* **Delay** defers a private argument even when its parent is ready.
  On demand the argument checks the exact evaluation table again to
  recover a result published in the meantime. Of 1,393,576 deferrals,
  the two inputs made 1,172,347 attempts to retrieve the argument.
  Only 3,787 found another publication. Evaluation misses fell by
  142,138, but graph construction misses rose by 111,198. On
  `perf/magma-list-deep-n36` the peak went from 130,495 to 131,205
  evaluation entries, crossing the [same growth threshold](#when-does-removing-a-binding-grow-the-graph)
  by 133 entries. Managed peak grew from 31,793,044 to 42,270,644 bytes.
* **Products** reuses a checked sort across dependent function types,
  while still checking each domain and each body. A body whose complete
  read mask excludes the new binder can keep its position without
  constructing a local for it. The two inputs skipped 266,950 locals.
  The L2 saving in the pilot reversed in the release build.
* **Stacks** carries two computations through conversion with separate
  stacks of pending eliminations. When a substitution computes a value
  for the first time, it excludes applications introduced by the caller.
  Only a complete positive comparison can return early. This trial starts
  on a definition that needs unfolding and has no cached result.
  On the two inputs 93,315 of 520,301 completed attempts succeeded.
  Of the source applications visited inside those attempts, 1,080,647
  belonged to successes and 12,651,282 to failures. The existing evaluator
  received the original operands after a failure. CPU time rose by 7.32% [5.69%, 8.97%].

The stack trial draws on Rocq’s [shared updates](https://github.com/rocq-prover/rocq/blob/5455910027ac039f3f3d90a413da37a8a27aa576/kernel/cClosure.ml#L661-L683)
and [paired comparison](https://github.com/rocq-prover/rocq/blob/5455910027ac039f3f3d90a413da37a8a27aa576/kernel/conversion.ml#L432-L444).
All three passed their focused unit tests, 2,044 differential checks and
the additional tests for forced arguments, beta reduction, dependent
prefixes and eta expansion. Keep the existing evaluator. None of these local
changes reached the full Arena comparison.

## Does training on larger proofs transfer to a fresh check?

The generated inputs caused 310,592 misses in 313,020 evaluation table
lookups. In the diagnostic builds on Init and Std, 20,770,788 of
31,706,831 lookups missed. With the same checker source, train the
compiler on a broader range of dependent arguments and look for a
change in code generation. No Arena input took part in training.

For each generated round, take pairs of related variables. Apply one
binary operation to the two left endpoints, and to the two right
endpoints. Construct the proof that the two results are related.
Pass both endpoints and the proof to the parent. Vary the tree depth
from one to eight and the number of starting pairs from one to sixteen.
Use the same synthetic training procedure on the enlarged input.
In the separate counter build, 365,449 of 406,374 lookups missed.

### What happened inside the CPU?

[Four local pairs](evidence/training-local.csv) compare `2753175` with
the same 228 build inputs trained on the new generator. Sum time and
counts for Init and Std, and take the larger resident peak. Both
images use native O3, synthetic PGO, fat LTO, tuned mimalloc and
automatic workers on the eight logical CPUs of the i5-10210U. Error
bars on means and paired log ratios use 95% Student intervals across
blocks. The intervals describe variation for these particular binaries.

| Metric | Control | Experiment | Change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 8.579 ± 0.126 | 8.452 ± 0.140 | -1.474 [-3.621, +0.722] |
| CPU (s) | 44.457 ± 0.284 | 43.821 ± 0.206 | -1.432 [-2.455, -0.398] |
| Instructions (G) | 80.167 ± 0.001 | 80.293 ± 0.002 | +0.158 [+0.155, +0.161] |
| L2 fills (G) | 2.597 ± 0.013 | 2.442 ± 0.024 | -5.966 [-7.241, -4.674] |
| Mispredictions (G) | 0.698 ± 0.002 | 0.688 ± <0.001 | -1.360 [-1.583, -1.136] |
| Peak RSS (GiB) | 2.249 ± 0.057 | 2.226 ± 0.041 | -1.032 [-3.049, +1.027] |

In a [second local comparison](evidence/application-cache-training.csv)
the same binaries ran as A and C alongside the cache variants. L2
fills fell again by 5.15% [4.71%, 5.60%]. CPU time changed by −0.70%
[−2.71%, +1.34%] and elapsed time by +1.42% [−6.87%, +10.44%].

Use the [two groups of top-down counters](evidence/training-topdown.csv)
with the [same SMT calculation](PERFORMANCE-STUDIES.md#would-a-faster-instruction-cache-fix-a-frontend-bottleneck).
On Init the share of slots lost at the front end fell by 1.09 percentage
points [0.93, 1.24]. Bad speculation rose by 0.55 points [0.10, 1.00].
The absolute number of undelivered micro-ops changed by −6.68%
[−16.17%, +3.89%]. The measurements cover the entire host. Other work
also differed between arms. Neither the slot shares nor the absolute
counts isolate the cause of a change in checker time.

### What happened on the whole suite?

Use the larger synthetic workload for PGO. It put less pressure on L2
in both local trials and across the suite. Branch mispredictions fell
in all three comparisons. It cost 0.15% more instructions on Arena.
CPU time fell in all four pairs. Leaving out one pair at a time gave
estimates from −1.15% to −0.30%. **The raw timings do not establish
an elapsed-time improvement.** B took longer in three pairs. Its
16.64 s advantage in the other pair coincided with 111.29 fewer
CPU-seconds of other host activity.

A uses the original generator and B uses the additional trees. Run
AB, BA, BA, AB. Each pass starts a fresh process for each of 278
original exports. Verify hashes, diagnostics and the first failing
declaration. Every pass returned 162 accepts and 116 rejects with
identical work and managed peak charges on every export. Measure
user events with perf and sample aggregate RSS about every 100 ms.
Host memory traffic, including other processes, changed from
1,371.37 ± 72.93 to 1,363.23 ± 108.84 GiB (−0.65% [−13.07%, +13.54%]).
Use the same interval calculation as in the local pairs.

| Metric | A | B | Change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 130.943 ± 6.880 | 128.810 ± 8.650 | -1.657 [-12.761, +10.860] |
| CPU (s) | 906.617 ± 6.701 | 898.642 ± 10.646 | -0.881 [-2.731, +1.004] |
| Instructions (G) | 1443.062 ± 0.016 | 1445.245 ± 0.009 | +0.151 [+0.150, +0.153] |
| L2 fills (G) | 49.864 ± 0.448 | 47.475 ± 0.517 | -4.792 [-6.609, -2.939] |
| Mispredictions (G) | 11.737 ± 0.018 | 11.553 ± 0.017 | -1.573 [-1.866, -1.280] |
| Peak RSS (GiB) | 8.100 ± 0.124 | 8.198 ± 0.189 | +1.204 [-1.030, +3.488] |
| Median RSS (GiB) | 5.410 ± 0.102 | 5.398 ± 0.147 | -0.234 [-3.276, +2.904] |

[Paired passes](evidence/training-arena.csv) · [CPU samples](evidence/training-cpu.csv)

### How much could competing processes change the estimate?

Use 28 earlier passes with the identical control executable, the same
schedule and the same 278 exports. Group by [value
storage](evidence/value-rows.csv), [its repeat](evidence/value-repeat.csv),
[ordinary reader A](evidence/idle-reader.csv), the two
[inference trials](evidence/inference-split-arena.csv) separately,
[bindings](evidence/binding-arena.csv) and [cache size](evidence/application-cache-arena.csv).
Keep only the four rows in each group with A's full binary digest from
the training comparison.

For each run take `x = other_cpu_s / (8 × wall_s)` and `y = ln(metric)`.
Subtract each group's own mean from each variable. Fit
`b = sum(x × y) / sum(x²)` on those centered observations. For each held-out
group, fit on the other six and measure the scatter of centered
`y − b × x` on that group. Across the 28 held-out observations, root
mean square deviations in log wall time fell from 2.33% to 0.30%.
CPU time went from 0.53% to 0.32%.

With all seven calibration groups the slopes are 1.1748 for wall
time and 0.2271 for CPU time. In the four new pairs take each log
ratio minus its slope times the difference in x. The resulting
estimates are −1.10% [−1.57%, −0.63%] for wall and −0.77% [−1.38%,
−0.17%] for CPU. Dropping any calibration group puts the elapsed
estimate between −1.11% and −1.09%. At the largest CPU slope
(0.2746), the CPU interval extends to +0.26%.

This is a sensitivity check. Host activity and elapsed time share a
measurement window, and the checker can itself displace other work.
The intervals condition on the fitted slopes. Keep the observed
timings as the primary result.

### Where did the training change leave the gaps?

Take one separate [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler)
recording per image. The control is the same recording used in the cache
comparison. Apportion worker CPU time by sampled instruction, counting
inlined code at its caller. Compute the range of checker utilization
across four physical cores during Mathlib's proof team, including both
hardware threads per core. These are single observations. The CSV
bounds the impact of missing thread exits.

| Image | Worker CPU (s) | In `source_miss` (s) | First team (s) | Opening shortfall (CPU-s) | Total shortfall (CPU-s) | Gap with ready work (CPU-s) | Busy per core |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 815.9 | 202.5 | 11.33 | 39.7 | 67.0 | 28.5 | 94.9–98.0% |
| B | 804.4 | 201.7 | 11.61 | 37.9 | 68.0 | 77.8 | 88.0–93.7% |

Other host activity rose from 38.18 to 87.25 CPU-seconds between
recordings. That difference is similar in size to the increase in
the ready gap. The trace alone cannot attribute the change to PGO.
Likewise, samples in `infer_miss` fell from 73.0 to 24.7 CPU-seconds,
but those in `infer_application` rose from 68.4 to 110.2. Compare both
together before attributing a saving to either function.

The first team still starts more than 11 seconds into the run.
Even eliminating all scheduling gaps at unchanged CPU cost would
leave about 112 seconds on eight logical CPUs. Reaching one minute
requires saving at least 419 of B's 899 CPU-seconds at the observed
mean, or finding equivalent throughput elsewhere.

## Can the CPU prepare the lookup before it knows the bindings?

In the [new training trace](evidence/training-cpu.csv) a quarter of
worker samples by CPU time still fall in `source_miss`. The
[evaluation table](../../src/check/environment/kernel/table.rs) mixes
the expression ID with a salt from its universe and binding key, then
multiplies by an odd number and folds the upper half into the lower
half. The salt can depend on several loads.

Try doing the multiply and fold on the source ID independently of the
salt, then combine the two with xor (B). Also try rotating the product
by 16 bits in place of the fold (C). For a fixed tail all three
encodings are reversible. The collision test uses each inverse to
put 100 unequal keys at the same full hash through repeated resizes.
The 110 kernel tests and 2,044 differential cases passed per change.
Init, Std and the generated cases retained identical work and managed
peak charges.

[Paired trials](evidence/lookup-mix.csv) sum Init and Std in each block
and take the higher RSS peak. Compare with the existing order (A).
Use four blocks with native O2 and six blocks with native O3, the
new synthetic training set and fat LTO. Each of the six orders ran
once in the release test. Intervals are 95% Student limits on paired
log ratios.

| Compared with A | Elapsed Δ % | CPU Δ % | Instructions Δ % | L2 fills Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: |
| pilot B | -1.40 [-9.05, +6.89] | +0.24 [-3.35, +3.96] | 0.000 [-0.004, +0.003] | +0.34 [-2.15, +2.90] | +1.54 [-0.40, +3.52] |
| pilot C | +0.14 [-6.93, +7.76] | +0.84 [-2.48, +4.27] | -0.061 [-0.063, -0.059] | -0.39 [-2.76, +2.04] | +0.51 [-5.85, +7.29] |
| release B | +0.70 [-3.45, +5.02] | +0.26 [-1.06, +1.61] | -0.012 [-0.014, -0.010] | +0.48 [-0.61, +1.58] | -0.13 [-2.11, +1.89] |
| release C | +2.40 [-4.62, +9.93] | +0.23 [-1.02, +1.49] | -0.014 [-0.017, -0.011] | +0.51 [-0.34, +1.37] | -0.17 [-2.72, +2.44] |

Keep the current encoding. Even the larger instruction saving in the
release test was only 0.014% [0.011%, 0.017%]. Neither change established
a CPU saving. C also raised branch mispredictions by 0.43% [0.29%, 0.57%].
These local comparisons cannot establish a full-suite effect.

## How much traffic comes from the lookup itself?

In the [full training trace](evidence/training-cpu.csv), five cycle
samples landed on the vector load at `source_miss+0x26d` and 1,679
on the following xor. The xor consumes the loaded data. Optimizing
the xor on that evidence would be premature.

On the same Intel release image, sample retired loads with
`perf record -e mem_load_retired.l3_miss:upp` on Init and Std. Repeat
with `l2_miss`. Use two periods per event, reversing input order.
Check the complete report each time. In the [eight recordings](evidence/lookup-loads.csv),
divide samples at each set of instruction addresses by all user
samples of that event. Ranges span the two periods, with no timing
inference from these runs.

| Load inside `source_miss` | Init L2 miss share | Std L2 miss share | Init L3 miss share | Std L3 miss share |
| --- | ---: | ---: | ---: | ---: |
| Exact memo directory | 9.06–9.09% | 8.60–8.82% | 19.79–19.87% | 18.24–18.27% |
| Argument sequence stamp | 2.66–2.99% | 2.33% | 6.04–6.35% | 5.24–5.32% |

Match the five 32-byte loads followed by xor and the tag and vacancy
tests in [Exact::masks](../../src/check/environment/kernel/table.rs).
The projected binding path at `+0x26d` accounts for 52.6–55.0% of
the directory's sampled L3 misses. The scalar load at `+0xdfb` tests
the first word of an eight-byte slot against a key packed with a
21-bit rotation, as in the sequence index. Offsets are specific to the
recorded image. Some misses overlap, and removing a lookup can change
how much evaluation must be repeated.

### Can we skip just the first directory access?

**Keep admitting the first result.** Limiting skipped lookups to one
per source still allows many more allocations later in the proof.

In [source_miss](../../src/check/environment/kernel/eval.rs) at `8b69f5c`
(A), mark one of 4,096 bits per attempt before descending. Use
the same multiplicative index as the inference admission filter, with
a separate bitset. Mark strict and suspended requests too. Collisions
enable ordinary caching. On a previously clear bit only, try
`MemoProbe::Miss(None)` for a ready, non-strict argument. Keep the
nearby cache and graph index. B allows any open argument, C requires
a plain mask with at least three selected bindings.

On Std, [B reduced memo insertions](evidence/first-source-counts.csv)
from 12.40 million to 10.45 million. The [four paired blocks](evidence/first-source.csv)
showed more instructions and branch misses. Use native O2, tuned
mimalloc and automatic workers. Sum Init and Std in each block and
take the higher peak RSS. Intervals are 95% Student limits on paired
log ratios.

| Change | Wall Δ % | CPU Δ % | Instructions Δ % | L2 fills Δ % | Branch misses Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| B | -4.27 [-15.52, +8.48] | -0.20 [-1.89, +1.53] | +0.424 [+0.421, +0.426] | +1.63 [-1.79, +5.17] | +3.01 [+2.46, +3.57] | +0.56 [-2.30, +3.50] |
| C | +0.58 [-10.66, +13.23] | +1.31 [+0.38, +2.24] | +0.268 [+0.265, +0.270] | +7.36 [+5.81, +8.94] | +2.17 [+1.98, +2.37] | +3.66 [+0.64, +6.76] |

Both passed 110 kernel tests and 2,044 differential cases. Check
all 271 Arena exports smaller than 100 MB independently. All answers
matched. The [40 inputs with changed charges](evidence/first-source-costs.csv)
include two different [growth events](evidence/first-source-growth.csv).

* On `perf/grind-field-kernel-cancel`, B skipped 8,720 lookups.
  Graph index misses increased by 572,073, and peak memo entries
  rose from 1,389,615 to 1,691,827. This crosses the 1,572,864
  threshold at three-quarter load. Managed peak grew from 239.3
  to 314.8 MiB. C stayed at 239.3 MiB.
* On `perf/magma-list-deep-n36`, C skipped only 675 lookups.
  The table went from 130,495 to 132,163 peak entries. At this
  size it grows at half load, here 131,072 entries. Managed peak
  increased by 10.0 MiB.

The diagnostic counts describe a single run per image. They show
which growth thresholds were crossed. Other structures also changed,
so the full peak difference cannot be assigned to the memo alone.

## Which application results survive long enough to reuse?

[Lean.jl](https://github.com/tani/Lean.jl/tree/3b04e6eb00129ae84e9868561b979ae11b3081d8/src)
combines several ways to avoid evaluating a term twice. Test the
ideas separately on Kefir at `8b69f5c` (A). Count what each avoids in
[separate diagnostic builds](evidence/application-reads.csv).

* **B caches the domain of a dependent function type (Pi).** Instead of
  [evaluating every domain at construction](https://github.com/tani/Lean.jl/blob/3b04e6eb00129ae84e9868561b979ae11b3081d8/src/evaluate.jl#L288-L292),
  store the first successful result next to the tag of a materialized Pi
  in its existing 20-byte value. Store ID + 1 in three bytes when it
  fits. Keep the original closure for identity and force a cached
  binding on strict use. Pending binders have no row. On Std, only
  33.1% of checked application domains had a row. Across all domain
  requests with a row, 77.2% hit.
* **C remembers a [second use](https://github.com/tani/Lean.jl/blob/3b04e6eb00129ae84e9868561b979ae11b3081d8/src/infer.jl#L83-L151).**
  Use a 128-slot direct table per attempt keyed by the full Pi and
  argument IDs. Walk the remaining binders together on a cold edge.
  On a repeat, materialize the next Pi so later applications can
  start from that result. Always check the source argument first,
  including when reduction erases an ill-typed argument. On Std,
  27.0% of inference probes and 26.0% of value probes hit.
* **D embeds [operand instructions](https://github.com/tani/Lean.jl/blob/3b04e6eb00129ae84e9868561b979ae11b3081d8/src/evaluate.jl#L483-L536).**
  Children precede parents. Encode the exact argument ID and a
  six-bit instruction only when the word exceeds the parent ID and
  fits in 32 bits. Otherwise keep the ordinary edge. Preserve source
  order, recover the original edge during compaction and keep each
  expression at 16 bytes. Bound variables, cached leaves and
  applications in the same scope saved 15,077,625 of 22,942,892
  operand reads on Init and 24,852,091 of 37,745,791 on Std.

[Native O2 trials](evidence/application-pilots.csv) sum Init and Std
per block, taking the higher peak RSS. Run BDCA, CADB, ABCD and DCBA with
automatic workers and tuned mimalloc. All trials below use 95%
Student intervals on paired log ratios. Each build passed its kernel
tests, 2,044 differential cases and additional forced, dependent,
beta and eta checks.

| Change | Wall Δ % | CPU Δ % | Instructions Δ % | L2 fills Δ % | Branch misses Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| B | -1.63 [-7.70, +4.84] | -0.31 [-2.11, +1.53] | +0.149 [+0.149, +0.150] | +0.67 [+0.19, +1.14] | -1.33 [-1.44, -1.22] | -0.10 [-2.57, +2.42] |
| C | +0.96 [-6.80, +9.37] | +0.94 [-1.68, +3.63] | +0.879 [+0.877, +0.880] | +1.50 [+0.42, +2.59] | +1.43 [+1.32, +1.55] | 0.00 [-2.59, +2.65] |
| D | +5.43 [-1.76, +13.14] | +2.02 [+0.42, +3.63] | +1.768 [+1.766, +1.771] | +2.37 [+1.40, +3.35] | +0.09 [-0.33, +0.52] | +0.77 [-1.39, +2.97] |

D left work and managed peak unchanged on both proofs but increased
CPU cost. Skipping an expression read did not eliminate the work of
encoding, decoding and dispatch. C reduced graph index misses on Std
by 58,667, yet raised both instructions and branch misses. B reduced
branch misses on both inputs combined, with higher L2 traffic. Test
B again with the production optimizer.

### Did the branch saving survive PGO?

On [the same 271 small exports](evidence/application-costs.csv),
A through D agreed on every verdict. Resource charges changed on
109 distinct inputs. D matched both charges throughout. The largest
managed increases were [on different proofs](evidence/application-growth.csv).
B used another 25.49 MiB on `perf/grind-field-kernel-cancel`. C
crossed two index growth thresholds on `perf/loop-unfolded-once-bad`.

Rebuild B with native O3, synthetic PGO and fat LTO. Compare with
the release control from [the training run](evidence/training-cpu.csv).
Across [four new Init and Std pairs](evidence/application-release.csv),
branch misses **rose** 0.96% [0.62%, 1.30%]. Instructions changed by
−0.012% [−0.015%, −0.009%], elapsed by −0.73% [−9.74%, +9.19%],
CPU by +1.35% [−1.45%, +4.23%] and peak RSS by +1.06% [−3.39%, +5.71%].
L2 fills rose by 8.38% [6.38%, 10.42%].

Repeat in [reverse order](evidence/application-l2.csv) with separate
counters for L2 misses on code, demand data and requests for ownership.
All counters had full coverage. Treat these events independently.
Requests and fills need not correspond one to one.

| Event, millions | A | B | Change, % [95% CI] |
| --- | ---: | ---: | ---: |
| L2 fills | 2454.86 ± 34.15 | 2652.28 ± 22.16 | +8.04 [6.25, 9.87] |
| Code reads missing L2 | 797.43 ± 14.59 | 941.00 ± 22.39 | +18.00 [15.40, 20.66] |
| Demand data reads missing L2 | 412.80 ± 4.51 | 426.17 ± 2.46 | +3.24 [1.62, 4.88] |
| Ownership requests missing L2 | 113.28 ± 1.18 | 117.18 ± 1.10 | +3.45 [1.65, 5.27] |

The larger change was on the code side. The release binary's
`check_private` grew from 812 to 66,212 bytes, losing its direct call to
`infer_application`. The shared miss handler `infer_miss` grew from
59,904 to 112,145 bytes. This gives a specific way to test whether
duplicated code explains the extra reads.

### How did the domain cache perform across all 278 checks?

**Leave it out.** The unadjusted elapsed interval is too wide to
resolve a small change. The cache increased CPU time, L2 fills and
branch misses in every pair. It also raised managed peak by 10.65%
on the field proof.

[Four paired blocks](evidence/pi-domain-arena.csv) compared A and B
in AB, BA, BA, AB order on the Intel i5-10210U. Rebuilds for the next
experiment ran between blocks two and three and between three and
four. All eight passes freshly checked all 278 exports, returning 162
accepts and 116 rejections each. Use the stock worker count and
tuned mimalloc, native O3, synthetic PGO and fat LTO. No cache
diagnostics were compiled into the measured releases. Limits on
means use 95% Student intervals. Limits on changes use paired log
ratios. Memory controller traffic covers the host.

| Metric | A | B | Change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 126.59 ± 6.51 | 128.47 ± 6.91 | +1.49 [−5.19, +8.63] |
| CPU (s) | 894.86 ± 9.46 | 905.22 ± 9.17 | +1.16 [−0.51, +2.85] |
| User instructions (G) | 1445.247 ± 0.013 | 1445.207 ± 0.012 | −0.00279 [−0.00290, −0.00268] |
| L2 fills (G) | 47.406 ± 0.263 | 50.629 ± 0.370 | +6.80 [+5.95, +7.65] |
| Branch misses (G) | 11.538 ± 0.007 | 11.721 ± 0.012 | +1.58 [+1.45, +1.71] |
| DRAM (GiB) | 1333.82 ± 77.64 | 1356.13 ± 82.85 | +1.67 [−5.28, +9.12] |
| Peak RSS (GiB) | 8.24 ± 0.34 | 8.20 ± 0.21 | −0.41 [−3.57, +2.86] |
| Median RSS (GiB) | 5.47 ± 0.11 | 5.50 ± 0.14 | +0.64 [−0.14, +1.43] |

The [work charge](evidence/pi-domain-charges.csv) decreased on 103
inputs and increased on five. Instruction changes varied by proof. Mathlib
added 0.498 billion instructions (+0.069% [0.068%, 0.070%]), while
Con-Leche saved 0.578 billion (−0.669% [−0.672%, −0.666%]). Among
inputs over 100 million instructions, the field proof had the largest
relative increase (+2.43% [2.42%, 2.45%]).

Using the [previously fitted host load adjustment](#how-much-could-competing-processes-change-the-estimate)
without refitting gives +1.02% [0.43%, 1.60%] elapsed and +1.07%
[0.56%, 1.58%] CPU. This sensitivity estimate assumes the earlier
relationship still holds, with no allowance for slope uncertainty.

## Why did the domain cache increase code traffic?

Keep the two inputs from the [domain test](#did-the-branch-saving-survive-pgo)
and change only whether the compiler may inline
[infer_application](../../src/check/environment/kernel/infer.rs).
Apply `#[inline(never)]` to A to get E and to B to get F. This
controls for the effect of the attribute on the original implementation.
Each release passed the kernel tests and matched all 2,044 differential
cases, including charges, against its own parent.

[Compare symbol sizes and calls](evidence/inference-text.csv) with
`nm -SC` and `objdump -dC` on the measured executables. Count direct calls
to `infer_application` in the first two functions. These are static
counts. An absent symbol can mean its code is in a caller.

| Image | check_private (bytes) | infer_miss (bytes) | infer_application (bytes) | Calls |
| --- | ---: | ---: | ---: | ---: |
| A · control | 812 | 59,904 | 17,786 | 4 |
| B · cache | 66,212 | 112,145 | 21,237 | 1 |
| E · separate call | 812 | 59,904 | 17,786 | 4 |
| F · both | 816 | 59,950 | 84,818 | 4 |

The two callers nearly returned to their original sizes. Much of the
code moved into the callee. In a [new four-block release test](evidence/inference-calls.csv),
the effect of adding the cache on code-read misses fell from +18.57%
to +7.11%. Within each block divide F/E by B/A. The paired change
in this ratio was −9.67% [−11.77%, −7.51%]. The change in the
instruction ratio was +0.261% [0.258%, 0.264%]. The intervention
explains part of the traffic and gives no clear CPU saving.

Each row below compares Init and Std together. Use the higher RSS
peak. Code reads count `l2_rqsts.code_rd_miss`. Report percent changes
and 95% Student limits on paired log ratios.

| Change | Wall | CPU | Instructions | L2 fills | Code reads missing L2 | Branch misses | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A → B | +3.05 [-7.49, +14.80] | +1.52 [-0.97, +4.07] | -0.011 [-0.015, -0.006] | +8.20 [+6.70, +9.72] | +18.57 [+15.53, +21.69] | +0.85 [+0.62, +1.08] | +1.81 [-2.32, +6.12] |
| A → E | -0.82 [-3.45, +1.88] | -0.22 [-0.82, +0.38] | +0.002 [+0.000, +0.003] | +0.58 [-0.16, +1.33] | +2.46 [+0.52, +4.44] | +0.04 [-0.03, +0.11] | +0.65 [-1.12, +2.46] |
| B → F | -1.29 [-11.91, +10.60] | -0.95 [-3.32, +1.47] | +0.263 [+0.260, +0.265] | -2.41 [-3.11, -1.70] | -7.44 [-9.38, -5.47] | -1.91 [-2.21, -1.61] | -1.59 [-7.08, +4.23] |
| E → F | +2.56 [-3.86, +9.41] | +0.77 [-1.29, +2.88] | +0.250 [+0.246, +0.255] | +4.98 [+4.46, +5.50] | +7.11 [+6.20, +8.02] | -1.11 [-1.32, -0.91] | -0.46 [-3.44, +2.62] |

### Can all three kinds of inference miss use one call?

G chooses which judgment to stage before inference. Open checks
retain the original depth, closed checks retain the parameter slice,
and all other checks skip publication. Call `infer_miss_body` once.
On success, use the original work thresholds and check that the open
scope is still active before publication. H adds E's restriction on
inlining application inference to G. I starts from A and keeps only
`infer_miss_body` out of line. All three matched A on the 2,044
differential cases, including charges.

In [four initial pairs](evidence/inference-shared.csv) G cut
instructions by 0.257% [0.254%, 0.260%] and increased CPU time by
1.08% [0.36%, 1.81%]. In its machine code, application inference
had moved into the callers. Although the source now had one common
call, `check_private` occupied 13,356 bytes and `infer_miss` 74,428.
H restored a separate application routine and reduced the two
callers to 812 and 57,259 bytes.

[Repeat with all three alternatives](evidence/inference-scopes.csv),
running each once in each position. H gave up the instruction saving.
I added both instructions and misses. Keep the current implementation.

| Change | Wall | CPU | Instructions | L2 fills | Code reads missing L2 | Branch misses | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A → G | +2.26 [-8.76, +14.61] | +0.67 [-2.27, +3.70] | -0.255 [-0.259, -0.250] | +2.05 [+0.28, +3.85] | +4.93 [+1.37, +8.61] | +1.41 [+1.16, +1.67] | -1.71 [-3.38, -0.01] |
| A → H | +1.20 [-5.07, +7.89] | +0.77 [-2.62, +4.27] | +0.130 [+0.126, +0.134] | +0.68 [-0.17, +1.55] | -0.34 [-2.73, +2.11] | +0.72 [+0.64, +0.80] | -0.64 [-3.99, +2.82] |
| A → I | +2.12 [-1.65, +6.03] | +1.75 [+0.53, +2.99] | +0.089 [+0.086, +0.093] | +6.85 [+5.24, +8.48] | +17.82 [+15.42, +20.28] | +1.75 [+1.62, +1.88] | -1.13 [-3.24, +1.02] |
| G → H | -1.03 [-11.68, +10.90] | +0.10 [-2.85, +3.13] | +0.386 [+0.381, +0.391] | -1.34 [-2.37, -0.29] | -5.02 [-7.61, -2.36] | -0.68 [-0.99, -0.37] | +1.08 [-1.75, +4.00] |

### Where did the work move in the full checker?

Compare [one Proofiler recording per build](evidence/inference-workers.csv)
using the [same attribution and exit bounds](#where-did-the-training-change-leave-the-gaps).
Use A's earlier recording. B's is a fresh run of the release image
with the same 278 answers and charges as its timing runs.

| Worker CPU attributed to | A (s) | B (s) |
| --- | ---: | ---: |
| `infer_application` | 110.2 | 26.0 |
| `infer_miss` | 24.7 | 78.8 |
| `check_private` | 1.4 | 39.9 |
| **Three functions together** | **136.3** | **144.7** |
| `source_miss` | 201.7 | 202.9 |
| All worker code | 804.4 | 811.4 |

Reading the callee alone would suggest an 84-second CPU saving.
Inline copies are charged to the caller. The three functions together
accounted for more worker CPU time in B.

Across the four physical cores, checker utilization during Mathlib's
worker phase ranged from 88.0–93.7% in A and 96.1–98.2% in B. The gap
with work ready fell from 77.8 to 45.3 CPU-seconds, while other
activity on the host fell from 87.2 to 54.3 CPU-seconds. The traces
cannot isolate a scheduling gain. The opening shortfall before the
first worker team remained 37.9 and 37.1 CPU-seconds respectively.

At A's measured mean of 894.86 CPU-seconds, eliminating all idle time
on eight logical CPUs would still take 111.86 seconds. A minute leaves
480 CPU-seconds. Even making the three inference functions free at
their sampled cost would cover only about a third of that gap.

## Where does a skipped graph insertion move the work?

A private substitution skipped 7.36 million binding insertions on Std.
The checker then made 986,467 extra probes into its large evaluation
table. It retired **1.42% more instructions** on Init plus Std.
Check demand at both sides of a shortcut.

Start from the checker at `ad57628` (A). Keep the same worker count and
allocator, use native O2 for these [screening runs](evidence/graph-requests.csv)
and run [cache counters](evidence/graph-request-counts.csv) separately.
In each block add Init and Std, taking the larger RSS peak. Use ABDC,
BCAD, CDBA and DACB on each export. Intervals below are 95% Student
limits on the four paired log ratios.

| Prototype vs A | Elapsed Δ % | CPU Δ % | Instructions Δ % | L2 fills Δ % | Branch misses Δ % | Peak RSS Δ % |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| B | +0.54 [-9.33, +11.48] | +1.28 [-1.29, +3.91] | +1.97 [+1.97, +1.97] | +5.38 [+2.47, +8.37] | +1.50 [+0.88, +2.12] | -1.73 [-4.68, +1.31] |
| C | -1.68 [-5.16, +1.93] | -0.58 [-1.33, +0.18] | -0.15 [-0.15, -0.14] | -1.73 [-2.93, -0.52] | -0.78 [-1.07, -0.49] | -2.94 [-5.49, -0.32] |
| D | +0.90 [-8.81, +11.64] | +1.61 [-0.96, +4.24] | +1.42 [+1.42, +1.42] | +1.66 [+0.23, +3.12] | +1.65 [+1.14, +2.17] | -2.33 [-5.79, +1.25] |

* **B tries to match the expected result.** Walk an existing application
  backwards against the original expression. Require the same operator,
  universes, prefix and every argument, using exact bindings or evaluated
  leaves. A missing premise returns to ordinary evaluation. The original
  typing obligation still runs. On Std, 190,388 of 931,854 attempted
  matches succeeded, including 25,042 nested matches. The number of
  evaluation insertions fell from 12,404,693 to 12,350,135.
* **C keeps a resolved constant as an operator.** In the two leaf caches
  and a short call, store the constant and substituted instance together
  when the profile leaves a tag bit and both IDs fit. Construct a bare
  value on demand. Large IDs and the wide profile follow the ordinary
  path. On Std this represented 9,404,723 of 11,739,127 calls. Only
  296,903 new operators were packed. Most calls already had a cache hit.
  Peak RSS fell in this screen. The CPU and elapsed intervals cross zero.
* **D borrows up to eight bindings.** Hold an untyped substitution in
  the call frame, following the approach of
  [Rocq's explicit substitutions](https://github.com/rocq-prover/rocq/blob/master/kernel/esubst.ml).
  Publish a real scope before an escaping closure, suspended term or
  stored key can use it. On Std, graph index misses fell from 8,025,646
  to 7,111,457. The direct thunk cache served 945,437 fewer requests.
  Almost all extra evaluation probes hit, but they still cost work.

Each prototype passed its unit tests, 2,044 differential checks, 956
additional forced, beta, dependent and eta cases, and the 271 exports
under 100 MB. The [small-export ledger](evidence/graph-request-charges.csv)
shows every change to work or managed peak for B, C or D. These are
development results. They do not establish an Arena speedup.
