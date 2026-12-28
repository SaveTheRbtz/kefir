# Temporary expression lifetimes

**Keep reclamation during checking. Skip the trace when the caller needs at most one simple row.** On the 8,192-cast fixed-domain control, peak RSS fell from 449.77 to 62.98 MiB, −86.00% [−86.10, −85.89] (95% CI). The main saving came from checking sooner. Neither mid-check collector ran on the full Arena baseline.

A comparison returns a decision. Inference can still need the expected type it supplied to that comparison. Reusing a whole region is safe only once every owner has released its rows. A reduction can be in the middle of building a new term when it runs out of space. Its current expression, arguments and continuation can still point into that region. Waiting until the reduction returns can be too late.

The [earlier GRH diagnostic](PERFORMANCE-LIFETIMES.md#did-the-declaration-fit) counted 18,930,117,862 **cumulative** row removals in one declaration before its deadline. Reused slots can contribute repeatedly. That total tells us how often space was reused. It cannot tell us how many rows had to coexist. Turning collection off changes cache retention, recomputation and the point at which a resource limit can stop checking.

## Where should the scope end?

The [driver’s comparison region](../../src/decode/primitive_decode/ordinary_session/inference/driver/region.rs) starts before inference can publish a result. A nested comparison borrows from that region. On the 32,768-cast [dependent-binder control](binding_controls.py), direct comparison children accounted for 6,290,304 rows plus 1,152 rows from 11 calls crossing a relocation. Completed inference calls grew by 11,632,800 rows including reclaims. On the [substitution control](cast_controls.py), comparisons accounted for 2,092,034 plus 1,022 of 8,396,800 rows. A rewind at those child exits alone misses the other 5,341,344 and 6,303,744 rows respectively.

We tested the following implementations from `212eb66`. The labels identify benchmark images. We selected `reply`.

| Name | When may memory be reused? |
| --- | --- |
| `base` | Normal comparison and uninterrupted reduction checkpoints, plus existing ownership boundaries. |
| `off` | Compile out both mid-driver collection guards. Keep rule probes, type-check, declaration and worker cleanup. |
| `scoped` | As in `off`, but snapshot expression and side arrays, levels, names and locals before constructing a direct comparison child of inference. On return retire any affected shared caches and inactive locals before rewinding. Keep issued local identities unique. |
| `prefix` | Disable tracing. Drop the suffix above the greatest directly held slot. Apply that rule to delayed environments and levels too. Earlier children are safe, but one recent root can pin an entire dead prefix. Check direct comparison requests including identities. |
| `identity` | Keep tracing. Also check the threshold on an immediate identical-operand reply, while the inference parent owns both operands and before it resumes. |
| `rewind` | As in `identity`. If every term root predates the region, restore its entry watermark without a term bitmap. |
| `leaf` | As in `rewind`. Also preserve a single escaping bound variable, free variable or sort in the first reclaimed slot and forward all aliases. Trace in every other case. |
| `reply` | As in `leaf`, but reuse the driver’s existing threshold check after inference takes a comparison reply. Visit the expected type that a suspended let will read. |

The new checkpoint matters because a comparison of identical handles creates **no child job**. A succession of these replies could bypass the old check entirely. Previously the first pass on the substitution control saw 6,303,744 rows. In [the earlier-checkpoint diagnostic](evidence/nogc-passes.csv), six earlier checks each retained just one of about 1.05 million rows. For the two accepted controls, a second probe recorded the owners in the `generated_roots` column for `rewind`. Each number is a slot relative to region entry. A suspended lexical environment held one free variable. On the dependent-binder control, the inference request, pending result and comparison all pointed to one sort in each of the first five passes. Three root positions represented **one identity**.

The [one-row path](../../src/syntax/expressions/compact.rs) requires a row with no expression dependencies or side payload. A sort keeps its level ID, which the separate level pass can still relocate. Two identical rows at different indices must remain different. Before reuse the driver retires caches containing old IDs and enumerates local entries, bindings, requests, replies and frame fields. The fallback pays for an extra root visit if the cheap paths cannot handle the set. The selected change preserves the head, level and binding collectors. All variants keep the allocator and managed storage budgets fixed.

## Can we turn collection off?

| Experiment vs parent | Peak RSS (MiB) | Change [95% CI] | Wall (s) | Change [95% CI] | User instructions, change [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| Off, 32,768 dependent casts | 41.55 → 299.82 | +621.75% [+594.77, +649.78] | 2.397 → 2.378 | −0.79% [−5.11, +3.73] | −0.921% [−0.921, −0.920] |
| Off, 4,096 substitutions | 232.51 → 264.37 | +13.70% [+12.23, +15.19] | 1.221 → 1.207 | −1.16% [−3.98, +1.75] | −1.755% [−1.755, −1.755] |
| Off, reduction limit | 89.28 → 1,008.54 | +1029.67% [+1026.25, +1033.10] | 11.958 → 12.018 | +0.48% [−3.31, +4.42] | −1.369% [−1.369, −1.369] |
| Scoped, 2,048 dependent casts | 26.48 → 14.81 | −44.10% [−47.59, −40.38] | 0.154 → 0.149 | −3.32% [−6.10, −0.46] | −0.162% [−0.162, −0.162] |
| Scoped, 32,768 dependent casts | 41.74 → 160.48 | +284.48% [+277.29, +291.81] | 2.405 → 2.345 | −2.49% [−4.42, −0.53] | −0.710% [−0.710, −0.710] |
| Prefix, 32,768 dependent casts | 41.74 → 240.54 | +476.27% [+463.48, +489.34] | 2.405 → 2.401 | −0.17% [−3.37, +3.14] | −0.324% [−0.324, −0.324] |

Four paired blocks for each metric. The reduction limit is a decline on both builds. Positive values mean more memory, time or instructions. The [raw control observations](evidence/nogc-controls.csv) include CPU time, cache events, work and managed peak bytes. A managed capacity charge is distinct from physical residency.

Rewinding at comparison exits lowered the peak at 2,048 casts and raised it at 32,768. With 32,768 casts it can discard the child's work, but the parent keeps accumulating rows while it checks the remaining arguments. Keeping every slot below the newest survivor also performs poorly. Even a single recent binding can keep older dead rows in the prefix. A head reduction can grow for a long time before any of those scopes ends. On the reduction-limit control the baseline made 56 private passes, with 675,786 row survivals across 57,681,069 rows in the covered intervals. The same slot can count more than once.

## What changed with the reply checkpoint?

The selected code is `b2c1d93`. The [fixed-domain probe](evidence/nogc-fixed.csv) measured 12,607,488 new rows in completed baseline inference calls and no collection attempts. Each of the 12 new checkpoints kept just one free variable. On 4,096 substitutions the driver kept one variable six times and reset twice. Neither control needed a term bitmap. On 32,768 dependent casts, five passes kept a sort and six used the fallback. The reduction-limit case needed a full pass with 25,324 surviving rows. The [per-pass data](evidence/nogc-passes.csv) give an upper bound on root slots and exact before and after lengths.

| Experiment vs parent | Peak RSS (MiB) | Change [95% CI] | Wall (s) | Change [95% CI] | User instructions, change [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| 4,096 substitutions | 232.55 → 62.96 | −72.93% [−73.20, −72.65] | 1.226 → 1.187 | −3.14% [−3.95, −2.32] | −0.363% [−0.363, −0.363] |
| 8,192 fixed-domain casts | 449.77 → 62.98 | −86.00% [−86.10, −85.89] | 1.835 → 1.819 | −0.98% [−3.14, +1.22] | −0.432% [−0.432, −0.432] |
| 32,768 dependent casts | 41.58 → 41.55 | −0.08% [−1.90, +1.77] | 2.385 → 2.386 | +0.06% [−0.69, +0.82] | +0.146% [+0.146, +0.146] |
| 4,096 substitutions, reject | 232.46 → 63.29 | −72.77% [−73.14, −72.40] | 1.221 → 1.197 | −1.93% [−3.56, −0.27] | −0.363% [−0.363, −0.363] |
| 16,384 dependent casts, reject | 40.76 → 40.08 | −1.68% [−6.38, +3.26] | 1.192 → 1.187 | −0.43% [−1.42, +0.58] | +0.151% [+0.151, +0.151] |
| Reduction limit | 89.28 → 89.24 | −0.04% [−0.17, +0.09] | 11.760 → 11.807 | +0.40% [−0.81, +1.62] | +0.047% [+0.047, +0.047] |

For the three accepted cases, the table uses a fresh confirmation of 12 time and RSS pairs per case, rotating the cases within each block. Four separate pairs measure instructions. For rejections and the decline, each metric uses four pairs. The earlier four-arm timing series is also in the raw data. Instruction bounds can coincide at the displayed precision. Instructions increased by 0.146% on the deepest dependent casts, where timing was inconclusive.

**When to check and how to reclaim are separate choices.** In the four-arm `reply` series, the `identity` variant alone took fixed-domain RSS from 450.23 to 63.10 MiB, −85.99% [−86.41, −85.55]. In the `promotion` series, adding the empty and one-row paths to `identity` changed substitution RSS by +0.26% [−3.74, +4.42] and instructions by −0.090% [−0.090, −0.090]. Omitting the bitmap saved little additional space.

**Does the extra check hurt small inputs?** On 2,048 fixed-domain casts at depth 128, 792,576 rows were generated and neither version collected. The first variant (`leaf`) checked separately on each identical comparison. Across [32 paired runs per build and page setting](evidence/nogc-small.csv), its wall time rose 1.23% [+0.21, +2.26] and RSS changed +0.43% [−1.52, +2.41]. Reusing the driver's threshold check (`reply`) gave −0.41% [−3.21, +2.47] time and −0.59% [−2.43, +1.29] RSS. With transparent huge pages disabled for just these children, the latter changes were +1.95% [−2.52, +6.63] and +0.13% [+0.02, +0.23] respectively. A small cost remains possible. Instructions rose 0.093% [+0.092, +0.093] on this case.

## Which work could disappear on Arena?

On the parent revision, the [ordinary driver](../../src/decode/primitive_decode/ordinary_session/inference/driver.rs) can collect during a comparison or an uninterrupted head reduction. Both paths require at least one new chunk of 1,048,576 rows. The [parallel kernel](../../src/check/environment/kernel/retention.rs) owns a separate graph and can transfer or retire it as a unit.

A separate diagnostic counted comparison attempts, eligible passes and head calls, including calls in failed checks. **All three totals were zero** over the [278 fresh exports](evidence/nogc-gates.csv) using automatic workers. The same binary observed 11 eligible comparison passes on the dependent-binder control and 56 head calls on the reduction-limit control. Removing the guards may change code layout. The measured Arena runs spent no time inside either collector.

The [boundary observations](evidence/nogc-scopes.csv) answer a different question. In a successfully completed ordinary driver, which new rows can the caller reach from the returned term? Follow only edges into the new interval and count each reached slot once. Count a slot as shared when at least two reachable edges point to it. For a scalar decision the returned set is empty.

| Successful Arena boundary | Completions | With new rows | New rows | Reachable from replies | Shared within replies | Largest growth in one call |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Inference | 1,875 | 1,865 | 1,134,163 | 287,364 | 2,079 | 3,791 |
| Head | 203,899 | 7,885 | 294,640 | 84,830 | 4,317 | 2,659 |
| Comparison | 1,741 | 25 | 1,610 | 0 | 0 | 291 |
| Direct comparison child | 134,652 | 1,534 | 15,661 | 0 | 0 | 1,158 |

Direct child rows are nested in driver totals. The probe skips inline shortcuts that have no child job and lists children that straddle a relocation separately. A reply measurement excludes other owners such as cached keys and values. It measures growth between boundaries and can miss an intermediate peak. Expression rows use 16 bytes. Their child handles use four bytes. Even the sum of all direct comparison growth on Arena is just 244.7 KiB of payload.

| Measurement | Baseline | Off | Change vs baseline [95% CI] | Reply | Change vs baseline [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| Elapsed (s) | 146.52 | 146.22 | −0.21% [−0.72, +0.30] | 146.67 | +0.10% [−1.33, +1.55] |
| Checker CPU (s) | 1093.1 | 1,091.0 | −0.19% [−0.96, +0.59] | 1,091.9 | −0.10% [−0.83, +0.63] |
| Peak RSS (GiB) | 13.597 | 13.304 | −2.15% [−8.44, +4.56] | 13.456 | −1.02% [−5.77, +3.97] |
| Median RSS (GiB) | 9.027 | 8.947 | −0.90% [−6.11, +4.60] | 8.971 | −0.62% [−4.32, +3.21] |
| User instructions (T) | 1.652714 | 1.652698 | −0.0009% [−0.0123, +0.0104] | 1.652723 | +0.0006% [−0.0062, +0.0073] |
| L2 fills (G) | 60.993 | 60.698 | −0.48% [−2.46, +1.53] | 60.777 | −0.35% [−2.18, +1.50] |
| System reads (GiB) | 1391.4 | 1,387.8 | −0.26% [−0.97, +0.46] | 1,391.2 | −0.01% [−1.24, +1.24] |
| System writes (GiB) | 421.9 | 421.8 | −0.02% [−1.78, +1.78] | 422.0 | +0.03% [−1.14, +1.22] |

The [full 278-export runs](evidence/nogc-arena.csv) and [individual exports](evidence/nogc-local.csv) use A for the parent `212eb66`, B for `off`, L for `leaf` and R for `reply`. All 24 full runs gave 162 accepts and 116 rejects, with identical work and peak managed charges per export. Four balanced direct blocks measure time and sampled RSS. Two separate blocks in opposite orders measure hardware counters. The table measures only the Intel host. Windows GRH and Navier–Stokes validation is separate.

The checker used 7.45 [7.38, 7.51] of eight CPU equivalents on average. Keeping its CPU demand fixed and eliminating every idle interval would still require 136.5 [136.2, 136.8] seconds. A minute on eight logical CPUs provides at most 480 CPU-seconds. The [service budget](PERFORMANCE.md) therefore points toward reducing work in the active parallel kernel. These absolute intervals use the four direct runs of `reply` and assume unchanged throughput per busy CPU.

## Which lifetimes can Rust express?

A [scoped allocator](https://docs.rs/bump-scope/latest/bump_scope/) can prevent a borrowed result from outliving its scope. Kefir’s [handles](../../src/syntax/expressions.rs) are copyable indices. A borrow of the store alone cannot stop a cache from keeping one of those numbers after a rewind. The test for safe reuse has to cover **every holder**, including optional memo entries, local types, delayed substitutions and the continuations of suspended callers. An [invariant lifetime brand](https://docs.rs/generativity/latest/generativity/) would have to propagate through those holders or isolate them behind a scoped API.

[RCU](https://docs.kernel.org/RCU/whatisRCU.html) separates removal from the time readers finish. In this driver the hard part is determining which handles a suspended owner will read again, even with one worker. [Weak references](https://doc.rust-lang.org/std/rc/struct.Weak.html) allow the value to die but retain the allocation while weak handles exist. Adding an intrusive `u32` count to each row would cost four extra bytes per row, compared with [eight temporary bytes per 32 rows](../../src/syntax/compact.rs) plus vector slack during tracing. [Borrowed references and reuse of uniquely owned values](https://arxiv.org/abs/1908.05647) could reduce count updates. We did not benchmark a reference-counted checker. [Go’s Green Tea](https://go.dev/blog/greenteagc) groups work by spatial locality in its [marking loop](https://go.dev/src/runtime/mgcmark_greenteagc.go). Here child slots are older than parents, so even the fallback can trace a flat bitmap in descending order without a pointer worklist.

## How to repeat the measurements

The machine was an Intel i5-10210U with all eight logical CPUs available. Use the parent and selected revisions for the before and after comparison. Build each timed image separately with Rust 1.95, O3, native CPU, one codegen unit, fat LTO, checked overflow and synthetic PGO. Time only the optimized image, with no training hooks, custom counters or proof-specific precomputation. The diagnostic probes run separately. The images and generators are identified in the [build record](evidence/nogc-builds.json).

```sh
KEFIR_PGO_FEATURES=short-graph-hash,large-graph-cache KEFIR_PGO_PROOF_THREADS=auto \
  sh scripts/pgo/build.sh --synthetic
python3 scripts/bench/binding_controls.py 32 32768 target/binders.ndjson
python3 scripts/bench/cast_controls.py 512 4096 target/casts.ndjson
python3 scripts/bench/cast_controls.py 512 8192 target/fixed.ndjson --independent
python3 scripts/bench/head_controls.py target/arena-corpus/exports/perf/ite-taken-branch.ndjson \
  reduction-limit target/limit.ndjson
IN=target/casts.ndjson target/pgo/kefir --single-pass --proof-threads=1 \
  --axiom-policy=allow-all-declared-axioms
```

Use `--reject` on the binder and cast generators to change the claimed result. The fixed-domain case keeps the argument checks but removes the need to substitute the first argument into the second domain. Use depth 128 and 2,048 casts with `--independent` for the negative control below the trigger. Measure one worker with the system allocator, a 6 GiB per-process virtual address limit and a 90 CPU-second limit. A small launcher times fork through exit and reads the child's `wait4` peak. In separate blocks, `perf stat` includes the launcher in user instructions and L2 events. Reverse order for timing. The four-image series rotate positions across blocks.

[Fresh Arena](README.md) uses automatic workers, mimalloc, 100 ms samples of summed checker RSS, and a separate set of runs for user instructions, L2 events and system memory traffic. Sampled RSS can miss short peaks and count shared pages multiple times. Cache traffic and memory-controller counts describe different boundaries. System totals include other processes. Check every report, exit code, resource profile and input digest. Verify repeatability of the work and peak charges separately.

Times and resident sizes are arithmetic means. Changes are geometric mean ratios with paired [95% Student intervals](variation.py) on log ratios. Direct and counter observations are separate. The intervals describe repeat variation on these images, without adjustment for multiple comparisons. A new training run, code layout or workload can change the result. Counts from a single diagnostic are observations, without timing intervals.

In the raw controls, group by series, case, mode and block. Order lists the images as run. `controls` compares `off` to the parent. `regions` compares scope boundaries. `promotion` isolates the bitmap shortcuts. `fixed` and `head` test `leaf` separately. `reply` and `reply-head` test the final change. `confirm` repeats the accepted inputs. The historical variants are described here to explain the decision and are absent from the production checker.

Every timed image passed 354 differential, 310 policy and six CLI checks. A separate build lowered the threshold to **32 rows** and kept relocation assertions on. It exercised 12 empty, 73 single-row and 321 fallback passes over 354 differential and four generated checks. On nine additional inputs, native and Wasm verdicts and non-accounting fields matched. Six inputs had different work and managed memory charges across targets. The Wasm minus native difference in both fields was identical on the parent and the new build for all nine inputs. The [unit tests](../../src/syntax/expressions/compact.rs) check zero bitmap headroom, aliases, distinct IDs with identical contents, children, extra operands and reuse at block boundaries.
