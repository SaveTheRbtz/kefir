# Sharing a proof's original input

**Workers can borrow the original tables for the lifetime of a proof batch.** Keep the decoder as the single owner. Give [each proof](../../src/check/environment/frozen.rs) a [bounded view](../../src/syntax/column.rs) of names, expressions, declarations, computation rules and universe rows. Preserve the versions of its certificates and parameter registry. That lets a worker check the proof at its place in the stream, even if another worker is already checking a later proof.

The selected changes also borrow these tables during repair and put computation metadata into the declarations that own it. Generated terms, graph-local values and mutable memos stay private. The workers join before any reader’s storage can be reused.

Median resident memory fell measurably on the full Intel suite. The wall-time interval includes both a small gain and a small regression. Publishing batches while decoding improved Std in isolation but made the full suite slower and raised its peak resident memory. Sharing a mutable optimization cache also made resource accounting depend on scheduling.

| Full Arena | Before → after | Paired change [95% CI] |
| --- | ---: | ---: |
| Elapsed (s) | 147.58 → 147.45 | −0.09% [−1.34, +1.17] |
| Checker CPU (s) | 1096.3 → 1093.5 | −0.25% [−0.80, +0.30] |
| Instructions (trillions) | 1.655683 → 1.652727 | −0.1785% [−0.1870, −0.1700] |
| System reads (GiB) | 1407.0 → 1390.7 | −1.16% [−2.10, −0.21] |
| System writes (GiB) | 424.3 → 421.6 | −0.63% [−1.76, +0.52] |
| Peak aggregate RSS (GiB) | 13.857 → 13.435 | −3.07% [−6.50, +0.50] |
| Median aggregate RSS (GiB) | 9.283 → 9.025 | −2.77% [−4.13, −1.40] |
| Mathlib high-water mark (GiB) | 8.971 → 8.537 | −4.86% [−8.66, −0.91] |
| CSLib high-water mark (GiB) | 6.876 → 6.599 | −3.99% [−9.64, +2.01] |

The table uses the [same paired 278-export runs](evidence/facets-arena.csv) for the pre-sharing implementation (A, `8194979`) and the final combination (I, `d77c4b5`). Four direct blocks measure time and memory. Two other blocks measure hardware counters. A process works on one export at a time. The total resident set sums all processes checking exports at the same instant. No full Windows GRH or Navier–Stokes measurement appears here. Arena includes the separate Euler export.

## What was duplicated?

A proof needs the declarations and syntax visible at its admission point. Most of those rows already belong to one decoder, whose lifetime covers all the proof checks. Originally each worker copied a growing prefix and rebuilt a dense canonical-name index. Test three ways to remove that work before changing when the first proof can start.

| Arm | Worker declaration tables | Worker universe rows |
| --- | --- | --- |
| A | Private growing copies | Private growing copies |
| B | Borrow eight bounded slices | Private growing copies |
| C | Private growing copies | Borrow original rows and the parameter registry |
| D | Borrow eight bounded slices | Borrow original rows and the parameter registry |

All four already share original expressions and names. A is build N of the [lifetime study](PERFORMANCE-LIFETIMES.md). Each process starts with an empty checker. The decoder still records the exact declaration, name, syntax, level and authority frontiers for each job.

## Where is the reader lifetime enforced?

[RCU](https://docs.kernel.org/RCU/whatisRCU.html) separates publishing a version from reclaiming storage used by its readers. Here all the workers can use **one frozen version**. The producer finishes the stream before publishing the version. [Scoped Rust threads](https://doc.rust-lang.org/std/thread/fn.scope.html) join before the decoder can rewind anything. There is no simultaneous writer, old generation awaiting reclamation, read lock, reference count increment or additional atomic operation per lookup.

The eight declaration tables hold templates, the name index, name lists, hints, constructors, recursors, families and computation rules. Cap each slice at the job's frontier. A name slot inside the prefix can have acquired a binding later. Check the declaration number too. This applies to ordinary lookup, kernel parameter spans, nullary computation, predicates and annotations. The worker refreshes a small private copy of scalar certificates only when the authority version changes.

Universe handles below the tag bit read the original prefix. Generated levels use a distinct private store. The decoded parameter registry must come from the job's version because a later duplicate can change whether a name is unique. Mutable graph caches and the optional negative-rule bits remain private. Publishing negative results as they happen could change which reductions other workers attempt and hence the public work charge.

## How much copying does this remove?

A separate diagnostic counted [worker bounds](evidence/sharing-workers.csv) on all 11 exports reaching the 8 MiB parallel threshold. A and D assigned identical ranges to all 88 workers and completed the same 1,444,142 jobs. Neither needed repair or serial replay on those exports. The columns ending in `_B` describe the visible payload at each worker's final frontier. Because its two ranges advance monotonically, the original algorithm copied these rows once per worker. The shared algorithm exposes the same rows without copying them. Each original level vector already starts with zero, so exclude that row.

| Across all worker ranges | Bytes |
| --- | ---: |
| 9,849,272 template rows at 48 bytes | 472,765,056 |
| Declaration names and hints | 93,329,848 |
| Constructors, recursors, families and rules | 12,800,336 |
| Original universe rows | 11,031,408 |
| **Payload copied by A** | **589,926,648** |
| Additional name-index space zero-initialized by A | 242,399,664 |

These byte counts exclude growth copies, capacity slack, name-index writes after initialization and certificate refreshes. They measure logical work across separate processes. Neither the number of DRAM transactions nor the largest simultaneous live footprint can be inferred from them.

For example, CSLib queued 365,385 jobs. Including declarations between jobs, its eight rows of bounds total 2,491,310 templates. They account for 114.04 MiB of the 141.43 MiB copied payload. The index covers another 55.53 MiB. [Worker and process totals](evidence/sharing-diagnostics.csv) distinguish the workers' private high-water marks from the full managed peak, which includes the producer.

The diagnostic also recorded monotonic worker start and finish times in microseconds relative to dispatch. Linux thread scheduler statistics give accumulated running time and runnable delay in nanoseconds at completion. In one A run on Mathlib, worker CPU service ranged from 67.56 to 74.85 seconds and the last finisher followed the preceding one by 1.49 seconds. Across the 88 workers the D pass used 1,174 CPU seconds versus 1,075 in A and saw 820 seconds of runnable delay versus 662. Each arm ran once in fixed order with diagnostic builds. Use the paired optimized builds for timing conclusions.

## Can memory pressure change an answer?

A [storage-limit experiment](evidence/sharing-boundaries.csv) changed the checker budget in diagnostic builds only. It used 4,096 dependent theorems, a variant with 262,144 original successor levels and a forward reference whose name slot lies inside the earlier index. The first theorem binds the largest name. The invalid proof tries to use the next binding halfway through the chain.

Measure the serial peak, the producer's live charge at worker dispatch and that charge plus eight times the largest private worker peak. Test one byte below, at and above each distinct boundary from either version on valid input. On the forward reference use the serial peak boundary. Include the standard 16 GiB limit. Run one serial and three eight-worker checks per build and limit. These points test the integer division of remaining capacity among workers. They do not assume that every higher limit makes the same optional cache decisions.

All 240 checks agreed on the terminal outcome for a given input and limit. Repeated parallel ledgers agreed within an arm. A replay reproduced its serial result and charges. At 24,554,847, 24,554,848 and 74,598,418 bytes on the level-heavy control, A restarted serially and D finished the parallel check. Both accepted. At the standard limit the managed peak fell from 73,235,859 to 24,554,847 bytes. On the simpler chain it stayed at 27,200,799 because another phase set the peak.

## How was resource use compared?

Use the Intel Core i5-10210U with all eight logical CPUs available. Train separate native release images with the synthetic PGO workload, `short-graph-hash` and `large-graph-cache`, fat LTO and O3. The timed images have no trace or cache counters. Use mimalloc with `MIMALLOC_PURGE_DELAY=-1`, `MIMALLOC_ARENA_EAGER_COMMIT=1` and `MIMALLOC_ALLOW_THP=2`. Each case gets a new checker. Run the [Arena harness](arena.py) with its normal file scheduling, automatic proof threads and the allow-all-declared-axioms policy. Keep the standard managed limit. No object or proof result survives a process.

Compare each result with the reference, including full public report fields apart from build and specification identifiers, the separately validated profile, work and peak charges. Require 162 accepts and 116 rejects in each completed 278-export pass. Verify input hashes at the end. Check both resource charges for repeatability within each arm. The managed limit governs requested live capacities. It excludes unused virtual address space and cannot predict allocator retention or the overlap between processes.

For the four-way comparison run [Init](evidence/sharing-init.csv) and [Std](evidence/sharing-std.csv) in four counter blocks, rotating each image through every position. On the [full suite](evidence/sharing-arena.csv), run two counter blocks in opposite orders. Collect instructions, cycles, reference cycles, L2 fills and branch misses in user mode, plus system-wide memory-controller reads and writes. Require at least 95% event coverage. Use four additional direct blocks for time and [resident memory](evidence/sharing-rss.csv). Each checker contributes its current RSS to the batch total every 100 ms. Report the maximum and median of those sums. Capture each large process's highest observed `VmHWM` separately. The kernel may account shared pages in more than one process and sampling can miss short peaks.

Use [paired 95% Student intervals](variation.py) on log ratios. Each block supplies one ratio. In the tables, absolute time and RSS are arithmetic means and percentages are geometric changes. Managed peaks repeat exactly unless stated. Intervals cover variation between runs of the measured binaries. Two counter blocks give just one degree of freedom. The intervals do not cover every possible compiler layout or future workload. The [build and input record](evidence/sharing-builds.json) ties each comparison to its source and executable.

The measured images precede integration of test, comment and documentation changes. The build record gives the measured manifest, binary digest and corresponding production commit separately. Each of the nine images passed 354 differential checks, 310 policy checks and six CLI cases. The four retained changes B, D, R and I each passed six native versus WebAssembly comparisons.

Generate a control with [sharing_controls.py](sharing_controls.py). Run `python3 scripts/bench/sharing_controls.py frontier chain.ndjson` in the repository root. Use `levels` or `future` in place of `frontier` for the other inputs. The generator creates a new file and refuses to replace one.

## Do smaller private tables improve throughput?

| Export and change | Elapsed | Checker CPU | Instructions | Managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Init A → B | −7.38% [−21.67, +9.52] | −5.60% [−16.65, +6.93] | −0.0995% [−0.1018, −0.0971] | 2373.73 → 2328.30 |
| Std A → B | −2.66% [−5.07, −0.19] | −0.88% [−1.72, −0.03] | −0.0984% [−0.1017, −0.0950] | 3602.25 → 3525.65 |
| Init A → C | −4.06% [−10.75, +3.13] | −1.65% [−4.90, +1.71] | −0.0572% [−0.0610, −0.0535] | 2373.73 → 2373.59 |
| Std A → C | −1.19% [−5.20, +2.99] | +0.33% [−2.61, +3.37] | −0.0462% [−0.0540, −0.0384] | 3602.25 → 3602.01 |
| Init A → D | −3.69% [−10.17, +3.25] | −1.00% [−4.52, +2.65] | −0.1538% [−0.1584, −0.1493] | 2373.73 → 2328.15 |
| Std A → D | −0.32% [−2.64, +2.04] | +1.74% [−1.37, +4.96] | −0.1406% [−0.1454, −0.1358] | 3602.25 → 3525.41 |

| Full suite | Elapsed | Instructions | Peak RSS | Median RSS |
| --- | ---: | ---: | ---: | ---: |
| A → B | +0.43% [−1.28, +2.16] | −0.0720% [−0.0788, −0.0651] | −2.76% [−6.69, +1.35] | −4.17% [−6.87, −1.39] |
| A → C | +0.28% [−1.39, +1.99] | −0.0435% [−0.0436, −0.0433] | +0.03% [−3.50, +3.68] | +0.88% [−2.38, +4.25] |
| B → D | −0.37% [−2.33, +1.64] | −0.0422% [−0.0503, −0.0342] | −1.71% [−5.04, +1.74] | −0.47% [−3.97, +3.17] |
| C → D | −0.22% [−1.97, +1.56] | −0.0707% [−0.0855, −0.0560] | −4.44% [−7.11, −1.70] | −5.44% [−9.00, −1.75] |
| A → D | +0.06% [−0.40, +0.53] | −0.1142% [−0.1291, −0.0993] | −4.42% [−6.43, −2.36] | −4.61% [−6.07, −3.13] |

In the factorial comparison, A → D moved the elapsed mean from 146.97 to 147.06 seconds. The four direct pairs put the timing difference within about half a percent of zero. The two individual changes had much wider timing intervals. Peak and median aggregate RSS were 13.873 → 13.261 GiB and 9.361 → 8.929 GiB respectively. The observed Mathlib and CSLib high-water marks changed by −7.55% [−11.85, −3.03] and −5.78% [−11.03, −0.21]. Both shared columns and the schedule of overlapping processes can affect RSS.

[Managed peaks](evidence/sharing-charges.csv) decreased on all eleven parallel exports and increased on none. For Mathlib, sharing declarations saved 604,163,212 bytes. Sharing original levels saved another 13,857,570. The level-heavy control shows why an export with many more original levels might benefit disproportionately.

For A → D, L2 fills changed by +2.89% [−1.61, +7.58] and system-wide reads by −0.98% [−8.38, +7.01]. The sampled footprint and the amount read from DRAM measure different things. The effect on retired instructions was small enough that cache behavior could easily matter to the overall result.

## Does repair need a writable copy?

A missed proof goes back through the full declaration checker. D still reconstructs a private environment for this uncommon path. R removes that reconstruction too. After all workers join, the repair loop visits missed jobs in reverse order and selects progressively shorter slices. It still rewinds the decoder and restores the parameter registry before each proof.

The stream already checked freshness, policy and the declaration shape and provisionally installed the exact singleton. Split the ordinary check from installation. R checks the original judgment in a fresh private state with submission disabled. Only the producer installs declarations. A failed check still requires serial replay. This distinction matters because the absence of a fast result says nothing about whether a proof is valid.

**Force the path before timing it.** In two separate diagnostic builds lower the parallel threshold to one byte and make the fast worker report a miss for job indices divisible by the stride, starting at zero. Run 54 inputs with both axiom policies. Use stride one with two and eight workers, then stride 17 with eight. Compare both builds with an independent single-worker check of the same input and policy. Exclude build identifiers and the two variable resource charges. Require exact charges too when a serial restart supplies the result.

All [648 comparisons](evidence/repair-controls.csv) matched. In each arm 72 repairs succeeded, 144 ended in a rejection on replay and 12 ended in a decline on replay. The remaining 96 never entered repair. The forward reference failed when sent through repair, even though its name had a binding in the final index.

[Four paired counter blocks and four separate timing blocks](evidence/repair-screen.csv) used eight workers, O2 diagnostic builds and the system allocator on the 4,096-job inputs. Intervals are paired 95% intervals. The controls induce much more repair than a normal export.

| Input | Miss stride | Instructions D → R | Elapsed D → R | Managed peak in both, bytes |
| --- | ---: | ---: | ---: | ---: |
| Chain | 1 | −17.984% [−17.985, −17.983] | −17.87% [−20.47, −15.18] | 27,200,799 |
| Chain | 17 | −1.413% [−1.414, −1.412] | −12.05% [−27.34, +6.46] | 27,200,799 |
| Extra levels | 1 | −6.020% [−6.021, −6.019] | −8.63% [−10.40, −6.82] | 24,554,847 |
| Extra levels | 17 | −0.255% [−0.256, −0.255] | +1.29% [−2.11, +4.80] | 24,554,847 |

The managed peak was set outside repair. The identical `wait4` high-water marks on these small cases can include the launching process's footprint before exec. Use the direct full-suite samples for resident memory.

**How much does repair cost in a normal build?** The [full 278-export comparison](evidence/repair-arena.csv) used the ordinary optimized D and R images. All 278 pairs of work and managed peak charges were identical in each repetition. Four direct pairs gave 147.70 → 146.76 s, −0.63% [−1.98, +0.73]. Sampled peak RSS moved from 13.23 to 13.45 GiB, +1.63% [−3.41, +6.92]. Two counter pairs gave +0.0441% [+0.0439, +0.0444] instructions and −2.62% [−4.85, −0.35] L2 fills. This is a useful check on causal explanations. Code outside a frequently exercised path can change compiler decisions and cache behavior, even when the accounting and the data shared by workers agree.

The same pair used four counter blocks and four timing blocks on [Init](evidence/repair-init.csv) and [Std](evidence/repair-std.csv).

| Export and change | Elapsed | Checker CPU | Instructions | Managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Init D → R | +1.75% [−3.94, +7.78] | −0.63% [−1.35, +0.10] | +0.0589% [+0.0547, +0.0631] | 2328.15 → 2328.15 |
| Std D → R | −0.39% [−5.82, +5.35] | −0.09% [−2.67, +2.57] | +0.0498% [+0.0453, +0.0543] | 3525.41 → 3525.41 |

## Did shared data make L2 misses worse?

The four-way measurements on Init and Std showed more L2 fills in D. Is reading common data more expensive than reading private copies? Separate requests for code and data. Run five more counter blocks on [Init](evidence/sharing-cache-init.csv) and [Std](evidence/sharing-cache-std.csv), using A, B, C, D and R once in each position. A preliminary group with six counters failed the coverage requirement. Use only the four-counter repetitions here.

| Export and change | L2 fills | Code read misses | Demand data read misses |
| --- | ---: | ---: | ---: |
| Init A → D | +3.80% [+3.14, +4.46] | +11.04% [+9.80, +12.29] | +2.10% [+1.33, +2.87] |
| Init D → R | −2.57% [−2.86, −2.29] | −4.84% [−5.41, −4.27] | −1.72% [−2.22, −1.22] |
| Init A → R | +1.13% [+0.32, +1.94] | +5.66% [+4.00, +7.35] | +0.34% [−0.46, +1.15] |
| Std A → D | +4.14% [+3.61, +4.68] | +12.81% [+11.05, +14.59] | +1.78% [+0.74, +2.83] |
| Std D → R | −2.44% [−3.22, −1.66] | −5.30% [−6.65, −3.93] | −1.21% [−2.16, −0.25] |
| Std A → R | +1.60% [+0.56, +2.65] | +6.83% [+5.61, +8.06] | +0.55% [−1.02, +2.14] |

R leaves the common worker representation intact. Its change to an uncommon path shifts the cache numbers again. The instruction stream, including inlining and placement, is a competing explanation. The two request counters have different event definitions from the line-fill counter. They cannot be added to reproduce it. These measurements leave the attribution to individual source changes open.

## Can readers start before the stream ends?

D relies on a single join. Publishing while appends are still possible adds another constraint. A row can remain logically immutable while a growing vector or Linux mapping moves it to a new address. Keeping a slice into the old allocation after that move is invalid.

A Linux research build keeps an anonymous reservation for expression rows and holds older allocations of growing source columns until readers release them. The producer publishes after 32 jobs per logical lane, then doubles the publication frontier. The last batch can be short. There is one current snapshot. Each in-flight reader keeps the snapshot it acquired. The dispatcher uses a mutex and condition variable per stripe transfer, with private proof state assigned to logical lanes in 32-job stripes. Before EOF one thread produces input and seven can consume it. The producer joins the workers at EOF.

Use the **same executable** for H and E. H publishes on schedule but holds the workers at the queue until EOF. E lets them read immediately. Both reserve the same budgets and charge retired generations conservatively until the join. Compare H and E to isolate early release. D has a different partition, storage layout and budget split. Compare D and E to decide whether the entire change pays for itself.

In two opposite-order [diagnostic pairs](evidence/epoch-phases.csv), record the [publication frontiers](evidence/epoch-releases.csv) and [physical threads](evidence/epoch-physical.csv). Use `/proc/thread-self/schedstat` for CPU service and time runnable. Ranges below show the two observations. The held bytes are the accounting allowance for older storage. Actual readers may have released it sooner.

| Export | Jobs | Publications | Done by EOF, H | Done by EOF, E | Producer CPU (s), H | Producer CPU (s), E | Held (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Init | 51,821 | 9 | 0 | 24,224 | 0.98–1.00 | 1.89–1.93 | 29.05 |
| Std | 91,157 | 10 | 0 | 40,128–40,448 | 1.81–1.82 | 3.64–3.67 | 58.31 |

Starting sooner both finishes useful work and makes the producer consume more CPU time. The observed runnable delay alone cannot explain the additional producer service. Compare total CPU and elapsed time separately when multiple files compete for the same cores.

Use four blocks of each kind on [Init](evidence/epoch-init.csv) and [Std](evidence/epoch-std.csv). Use two counter blocks and four direct blocks on the [full suite](evidence/epoch-arena.csv).

| Export and change | Elapsed | Checker CPU | Instructions | Managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Init H → E | −8.42% [−11.68, −5.04] | +6.50% [+4.65, +8.38] | +0.0042% [−0.0029, +0.0113] | 2385.74 → 2385.74 |
| Std H → E | −14.25% [−14.73, −13.77] | +5.75% [+1.97, +9.67] | +0.0016% [−0.0045, +0.0077] | 3790.80 → 3790.80 |
| Init D → E | −11.81% [−22.59, +0.48] | +7.51% [+4.28, +10.84] | +1.0136% [+1.0110, +1.0161] | 2328.15 → 2385.74 |
| Std D → E | −14.19% [−16.69, −11.62] | +11.26% [+7.31, +15.35] | +2.7461% [+2.7420, +2.7502] | 3525.41 → 3790.80 |

| Full suite | Elapsed | Instructions | Peak RSS | Median RSS |
| --- | ---: | ---: | ---: | ---: |
| D → H | +2.77% [+1.46, +4.10] | +3.2609% [+3.2505, +3.2713] | +7.79% [+5.14, +10.51] | +2.47% [+1.42, +3.52] |
| H → E | −0.54% [−2.04, +0.98] | +0.0012% [−0.0065, +0.0089] | +21.33% [+15.02, +27.99] | +53.89% [+48.52, +59.44] |
| D → E | +2.22% [+0.74, +3.71] | +3.2621% [+3.2597, +3.2646] | +30.78% [+26.37, +35.35] | +57.69% [+51.71, +63.89] |

H and E agreed on every [work and peak charge](evidence/epoch-charges.csv). Early release alone changed full-suite CPU time by +2.95% [+2.55, +3.34]. Relative to D, E changed full-suite CPU time by +6.38% [+6.07, +6.68]. The largest managed peak grew from 8,024,364,989 to 8,884,607,956 bytes. Seven exports had higher peaks. Keep the single frozen version. A future overlap design needs to address retained allocations and producer service together.

**Why can identical charges coexist with a much higher resident set?** Check the [process intervals and the integral of total RSS](evidence/epoch-memory.csv) in H and E. In every run, Mathlib and CSLib were the first two large checks. Both were active through 30 seconds. No other export large enough for proof workers started in that interval. Background checks of smaller exports are included. Take each RSS observation to last until the next one and the last observation to last until the sampler stopped. The split at 30 seconds is a retrospective check.

| Same executable, four direct pairs | Held until EOF | Early release | Change [95% CI] |
| --- | ---: | ---: | ---: |
| Mean total RSS, first 30 s (GiB) | 4.70 | 8.99 | +91.35% [+80.61, +102.73] |
| Mean total RSS, remainder (GiB) | 10.30 | 14.10 | +36.86% [+31.03, +42.95] |
| Total RSS integrated over the run (GiB·s) | 1,404.66 | 1,988.66 | +41.50% [+35.55, +47.71] |
| CSLib duration (s) | 36.55 | 50.38 | +37.82% [+34.40, +41.33] |
| Mathlib duration (s) | 145.52 | 145.15 | −0.27% [−3.72, +3.30] |

Releasing work changed the footprint even while the same two large inputs were running. It also kept those checks concurrent for longer. The effect reaches well beyond the capacity of the retained input columns. These data cannot separate private graph lifetimes, allocation policy and changed contention. They show why testing the publication policy on a single export can favor the wrong choice for the suite.

## Which work could shared results actually remove?

Worker tables can still contain independent answers about the same syntax. In a separate diagnostic, record the source declaration, worker, authority and parameter-registry versions at job entry. Log successful constant reconstruction, support-mask misses, candidate equations, completed checks and expensive closed inference misses to one buffered stream per worker. Merge the streams **in source order within each export**. A producer earlier in the source could still finish later in real time. These figures assume instant publication wherever an earlier match exists.

All 1,444,142 jobs on the [eleven parallel exports](evidence/sharing-opportunities.csv) succeeded in one attempt each. The following are counts for that execution. They are independent of how often adjacent instructions get sampled by a profiler.

| Event | Observations | Distinct keys across exports | Sum of distinct keys per worker | Earlier use by a different worker |
| --- | ---: | ---: | ---: | ---: |
| Reconstruct a constant by canonical name | 48,438,333 | 1,269,707 | 3,049,101 | 44,237,360 |
| Compute missing support for an original expression | 16,221,971 | 14,481,080 | 15,672,736 | 1,642,683 |

The last column counts events. An item can occur repeatedly after another worker used it. The number of distinct extra copies of a support key across workers is 15,672,736 − 14,481,080 = 1,191,656. A universal table would carry the cost of all its other entries too. A constant view includes data that depends on the checking attempt. Share the immutable parts separately. Regular definitions accounted for 10,742,328 reconstructions, inductive signatures 17,013,616.

**Would publishing declaration certificates help?** A worker discarded a positive original-judgment flag 1,180,817 times. Look for a subsequent `eq_1` probe of a definition with a body, identical ordered parameters and a missing issuer flag. There were 30,276 such probes. An earlier queued declaration had produced a positive flag in 12,918 cases, of which 9,185 were on a different worker. The consumer would still have to prove the lexical and structural premises. A count of issuer flags alone would overstate the opportunity.

**Would sharing closed judgments help?** Restrict this question to successful checks of closed original expressions eligible for the existing memo, at least 256 kernel steps, with at most four relevant parameters. The full key includes the expression, arity and every parameter in order. A memo entry supplies well-typedness only. It cannot supply a type or a graph-local value in another worker. Count a published entry only after its source job succeeded.

For a missed lookup, record the half-open interval between the kernel step counters at entry and return. Take the union within each attempt to avoid counting nested inferences twice. The 383,289 measured misses covered 676,911,624 of 14,077,622,308 kernel steps (4.81%). This measure excludes small misses, other types of check and other phases. Steps can vary substantially in CPU cost. A hit still needs inference and independent comparison with the expected type.

Compare two ways of publishing. The [confirmed bank](evidence/sharing-opportunities.csv) requires seeing a completed judgment a second time, just as the private memo does. For the [first-success experiment](evidence/sharing-first.csv), include any completed pending key at publication, even if a worker would immediately evict it. Recheck the same exports in a new process per file. Match attempt counts, admissions, source steps, missed intervals and charged work before comparing the two replays. The replay assumes unlimited retention. No experimental result feeds back into a verdict.

| Producer requirement | Published records | Earlier matches on another worker | Covered steps | With identical authority and universe versions | Covered steps with both versions |
| --- | ---: | ---: | ---: | ---: | ---: |
| Second observation | 7,850 | 15,264 | 13,620,590 (0.0968%) | 33 | 34,357 (0.00024%) |
| First success | 317,808 | 69,562 | 69,647,896 (0.495%) | 1,031 | 374,886 (0.00266%) |

The broader test ignores authority and registry differences. Neither replay establishes transport of a proof obligation across workers. A narrower proof of compatibility could use just the dependencies of the expression. The measured coverage puts a low priority on a concurrent cache for this class of checks. The figures say nothing about transporting open judgments or replacing repeated normalization.

**What changes when an application refers to local bindings?** The [open-application replay](evidence/sharing-open.csv) uses the same jobs and checks each export’s steps and charges against the closed replay. Record successful application checks costing at least 1,024 steps eligible for the lexical store, with up to 16 active frames and eight universe parameters. Record each frame’s domain and optional let value. A mask bit selects a frame starting with the innermost one. Use the producer’s actual mask, including every frame when there was no dependency analysis.

The private stores published 4,518,756 entries, including 14,522 with a restricted mask. Retain every published entry in replay. At each miss compare only against earlier successful jobs in the same export. Count nested intervals once within each row. Rows overlap.

| Criterion | Misses | Covered steps | Share of worker steps |
| --- | ---: | ---: | ---: |
| All eligible misses | 5,797,242 | 9,392,114,353 | 66.71662% |
| Same expression on another worker | 137,078 | 206,599,735 | 1.46758% |
| Also same depth and ordered parameters | 124,164 | 189,503,915 | 1.34614% |
| Also all frames identical | 73,472 | 121,774,891 | 0.86502% |
| Match using the actual dependency mask | 73,472 | 121,774,891 | 0.86502% |
| Mask match and both versions identical | 358 | 425,198 | 0.00302% |
| Earlier local publication still retained in replay | 11,004 | 18,661,221 | 0.13256% |
| Cross-worker mask match with no local match | 69,576 | 116,810,795 | 0.82976% |

This illustrates a limit of sharing completed answers. Eligible misses include two thirds of worker steps, yet the earlier publications from other workers with matching bindings and parameters cover less than 1%. In this trace the dependency masks added no matches beyond exact frames. Identical versions are a particularly strict comparison because even an unrelated declaration can change the version. A successful lookup would still have to infer a type. Keep sharing the underlying immutable inputs while investigating the work inside the many unmatched calls.

## Can workers share rule discovery?

A derived reduction tree can refer to values that live in just one graph. In the [open-application diagnostic](evidence/sharing-open.csv), also time each completed call to `derive` with the thread CPU clock. Compare canonical names in source order. Ignore universe arguments and all other graph differences. This deliberately broad match estimates how much derivation might be worth investigating. It grants no right to install a tree from another worker.

| What happened | Calls | Steps | Worker CPU (ms) |
| --- | ---: | ---: | ---: |
| All completed derivation attempts | 220,429 | 23,538,544 | 4,769.039 |
| Installed a tree | 201,929 | 21,112,374 | 4,292.994 |
| Installed after another worker succeeded for this name | 192,515 | 19,720,123 | 4,064.590 |
| Published a negative bit | 3,398 | 759,438 | 119.749 |
| Tried after another worker set the bit | 6,969 | 920,534 | 183.210 |
| Succeeded after another worker set the bit | 1,908 | 175,816 | 46.632 |

The 88 workers used 981.51 CPU seconds in this diagnostic pass. The calls with an earlier success on another worker accounted for 0.4141% of that total. This is one run including clock and tracing overhead. There is no timing interval. The categories overlap. A reusable decision tree would still need to bind each graph’s arguments.

The negative memo is simpler. One bit merely suppresses an optional attempt. Test [three modes of one O2 diagnostic binary](evidence/sharing-bitmap.csv), all six orders on each input with performance counters. P uses the original private bits. S starts with one zeroed table for the workers, uses relaxed loads and sets bits with atomic fetch-or. W uses private bits and merges them once between the two contiguous ranges already assigned to each worker. All workers finish their first range before any reads the union. Include the shared table in the managed charge for S and W. Check P against R including the charged work and peak capacity.

| Input and mode | Work charged | Managed peak (bytes) |
| --- | ---: | ---: |
| Init P | 1,061,452,931 | 2,441,246,956 |
| Init S | 1,060,928,206 | 2,452,488,388 |
| Init W | 1,061,387,628 | 2,441,315,080 |
| Std P | 1,836,542,695 | 3,696,659,384 |
| Std S | 1,834,616,883–1,834,959,301 (4 distinct) | 3,694,140,696–3,694,150,796 (3 distinct) |
| Std W | 1,836,027,380 | 3,694,731,144 |

| Change | Instructions | Checker CPU | Elapsed |
| --- | ---: | ---: | ---: |
| Init P → S | −0.0803% [−0.0834, −0.0772] | −0.03% [−0.71, +0.65] | −0.72% [−1.80, +0.37] |
| Init P → W | −0.0153% [−0.0170, −0.0137] | −3.11% [−3.71, −2.51] | +2.55% [+1.12, +4.01] |
| Std P → S | −0.1350% [−0.1535, −0.1166] | +0.32% [−0.84, +1.48] | +0.83% [−1.22, +2.91] |
| Std P → W | −0.0778% [−0.0808, −0.0748] | −2.66% [−4.26, −1.03] | −1.41% [−3.42, +0.65] |

**Could the different charges just be a sampling error?** These are exact fields of the checker’s report. All six repetitions agreed within each mode on Init. In a second diagnostic executable retain the same eight worker partitions, budgets and ranges. Start one worker at a time, wait for it to finish, then start the next. Try ascending and descending worker IDs. This forces [two legal schedules](evidence/sharing-orders.csv) without changing the task assigned to any worker. Use the experiment for accounting only.

| Input and mode | Work, ascending | Work, descending | Peak bytes, ascending | Peak bytes, descending |
| --- | ---: | ---: | ---: | ---: |
| Init P | 1,061,452,931 | 1,061,452,931 | 2,441,246,956 | 2,441,246,956 |
| Init S | 1,060,675,555 | 1,060,652,932 | 2,437,169,024 | 2,448,716,360 |
| Std P | 1,836,542,695 | 1,836,542,695 | 3,696,659,384 | 3,696,659,384 |
| Std S | 1,834,131,689 | 1,834,845,537 | 3,765,322,272 | 3,709,474,260 |

Every check accepted. Sharing the bit immediately makes the charged work and peak depend on scheduling, which matters near a public limit. No test here establishes an actual verdict difference. A midpoint merge preserved repeatability in the six blocks but slowed Init. Keep private bits. An immutable snapshot at a predetermined point remains a reasonable control if derivations ever account for much more worker time.

## What belongs in a declaration?

Test three ways of moving work out of constant reconstruction. Each starts from R unless otherwise stated.

* M recognizes an exact singleton `all` group when the declaration is installed. Borrow the name field for that group. For other groups derive the end of the name list from the next parameter offset or the end of the visible column. A template shrinks from 48 bytes to 44.
* F uses those four bytes to store the parsed unfolding height of a regular definition. It preserves the original digits and defers failure on a malformed or oversized height until a reader actually needs it. Use M as the control for this extra change.
* I uses the mutually exclusive roles of a declaration. An ordinary definition can have an unfolding hint. A checked inductive signature has no such hint. Use that space for a constructor's family and index or a direct index into the recursor table. This removes the constructor and family arrays and three binary searches. It retains the 48-byte template.

I writes only to the unpublished signature suffix, after checking the complete family and reserving all necessary space. The same commit makes the entries and their computation data visible. Nested families associate each original member with its primary recursor. Later helper recursors cannot change that link. Lookups still check the canonical name, the caller's declaration boundary and the visible recursor and rule prefixes. The index identifies data. It grants no permission on its own.

Use all six orders in the three-way comparison of R, M and F on [Init](evidence/descriptor-init.csv) and [Std](evidence/descriptor-std.csv). Compare R and I in four counter blocks and four separate timing blocks on [Init](evidence/facets-init.csv) and [Std](evidence/facets-std.csv).

| Export and change | Elapsed | Checker CPU | Instructions | Managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Init R → M | −2.39% [−7.77, +3.30] | −0.22% [−0.99, +0.56] | +0.0015% [−0.0035, +0.0065] | 2328.15 → 2327.65 |
| Std R → M | −0.29% [−1.82, +1.26] | −0.25% [−1.26, +0.76] | +0.0018% [−0.0004, +0.0040] | 3525.41 → 3524.41 |
| Init M → F | +1.42% [−1.11, +4.02] | +0.46% [−0.70, +1.64] | −0.0037% [−0.0080, +0.0007] | 2327.65 → 2327.90 |
| Std M → F | −0.03% [−1.33, +1.29] | −0.26% [−0.73, +0.21] | −0.0054% [−0.0094, −0.0015] | 3524.41 → 3524.91 |
| Init R → F | −1.00% [−6.43, +4.75] | +0.25% [−1.16, +1.68] | −0.0022% [−0.0044, +0.0001] | 2328.15 → 2327.90 |
| Std R → F | −0.32% [−1.93, +1.32] | −0.51% [−1.17, +0.15] | −0.0036% [−0.0082, +0.0009] | 3525.41 → 3524.91 |

| Export and change | Elapsed | Checker CPU | Instructions | Managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Init R → I | −3.47% [−16.17, +11.15] | +0.29% [−7.35, +8.55] | −0.0889% [−0.0951, −0.0826] | 2328.15 → 2328.12 |
| Std R → I | −0.38% [−1.08, +0.32] | −0.22% [−0.72, +0.29] | −0.0980% [−0.1010, −0.0950] | 3525.41 → 3525.34 |

M saves 0.5 MiB on Init and 1 MiB on Std. Parsing heights up front saved about five thousandths of a percent of Std instructions relative to M. Both changes would add another representation to decode for ordinary declarations. Neither resolved a wall-time improvement in these local measurements. Leave both out and test I on the full suite. The next three rows come from the same [three-way comparison](evidence/facets-arena.csv) using four direct and two counter blocks.

| Full suite | Elapsed | Instructions | Peak RSS | Median RSS |
| --- | ---: | ---: | ---: | ---: |
| A → R | +0.33% [−0.40, +1.06] | −0.0715% [−0.0810, −0.0619] | −4.34% [−8.38, −0.13] | −2.41% [−5.44, +0.71] |
| R → I | −0.42% [−1.95, +1.13] | −0.1071% [−0.1082, −0.1060] | +1.33% [−4.78, +7.84] | −0.37% [−2.61, +1.93] |
| A → I | −0.09% [−1.34, +1.17] | −0.1785% [−0.1870, −0.1700] | −3.07% [−6.50, +0.50] | −2.77% [−4.13, −1.40] |

Direct lookup alone (R → I) reduced checker CPU by 0.66% [0.22, 1.10] and L2 fills by 1.54% [0.50, 2.57]. It lowered the [managed peak](evidence/facets-charges.csv) on 136 exports, raised none and lowered the work charge on 202. Keep I. Its value is simpler ownership and less work. The wider timing interval leaves small gains and regressions unresolved. Individual process peaks can still move in different directions. For example, the observed con-leche high-water mark increased by 4.75% [1.21, 8.41] relative to R.

## What remains on the critical path?

I took 147.45 s [144.34, 150.56] and used 92.71% [91.09, 94.34] of the available logical CPU time. These are intervals on four whole-run means. At eight logical CPUs, even with perfect scheduling, one minute allows 480 CPU seconds. Relative to measured CPU demand the reduction needed is 56.10% [55.91, 56.29]. That calculation assumes unchanged CPU cost per operation. Contention can change it.

The next high-value question is why so many distinct application checks need to traverse and rebuild related terms. Trace reads of the same source under different bindings. Separate the cost of finding a binding from the cost of checking the instantiated expression. Change one at a time and check whether the last large proof finishes earlier. The [prior measurements of repeated syntax](PERFORMANCE-LIFETIMES.md#does-revisiting-syntax-mean-repeating-an-evaluation) show why counting repeated source handles alone would be misleading.

## When do related declarations belong on one worker?

On Init and Std, grouping jobs by namespace saved about one tenth of
the CPU time. Across all 278 checks the same policy added CPU work.
**Count how often the evaluator has to ask for a value as well as how
often the cache has it.** The difference matters most on Mathlib.

The release control (A) uses the Rust sources of `1260201`. Each lane
gets two complementary ranges in source order. B keeps the weight
function, 32 times the declaration ordinal plus the expression frontier.
Take successive differences for job weights. Hash the first two name
components to a bucket and sum the weights of its ordinary jobs.
Concatenate the buckets in index order and place each job according to
its midpoint in that order. A large bucket may span workers. Keep
reflection jobs on their original rank rotation. Link jobs in increasing
source order within each lane so declarations never see future proofs.
Only the placement uses hashes. Replay failed jobs at their original
frontiers in reverse order after all workers join.

The i5-10210U ran native O3, synthetic PGO, fat LTO, tuned mimalloc and
automatic workers. Use AB, BA, BA, AB for both [Init plus Std](evidence/namespace-local.csv)
and [fresh Arena](evidence/namespace-arena.csv). For the two local checks
sum elapsed time and counters and take the higher peak. Arena samples
sum resident memory across concurrent processes. Brackets give 95%
Student intervals for percentage changes on paired log ratios.

| Metric | Init plus Std | Arena |
| --- | ---: | ---: |
| Wall time | −2.58 [−8.11, +3.28] | +1.71 [−6.04, +10.10] |
| CPU time | −10.34 [−12.28, −8.35] | +1.78 [+0.61, +2.96] |
| User instructions | −5.902 [−5.904, −5.901] | +1.021 [+1.020, +1.023] |
| L2 fills | −6.96 [−8.63, −5.25] | +2.12 [+0.85, +3.40] |
| Peak RSS | −9.94 [−12.56, −7.24] | +2.53 [−0.09, +5.23] |

All eight suite runs accepted 162 inputs and rejected 116. [Eleven exports](evidence/namespace-charges.csv)
changed work or managed peak. The fourth pair reversed the wall time
comparison. Other processes used 70.2 fewer CPU-seconds during B in
that pair. Keep all four pairs. B took more CPU time and retired more
instructions in every pair. The change in host memory traffic was
+2.41% [−6.55%, +12.23%]. A socket counter includes competing workloads.

### Which part of the miss count changed?

Run both cache observers separately and check their charges against
the corresponding release results. The [counts](evidence/namespace-cache.csv)
come from one observation per build and export. Euler here is Arena's
`navier-stokes-euler`.

| Export | Requests (millions) | Miss rate | Misses (millions) | Graph capacity refusals |
| --- | ---: | ---: | ---: | ---: |
| Init | 11.78 → 11.18 | 67.14% → 65.95% | 7.91 → 7.37 | 0 → 0 |
| Std | 19.93 → 18.56 | 64.55% → 63.01% | 12.86 → 11.70 | 2 → 3 |
| Euler | 63.82 → 69.81 | 59.18% → 60.58% | 37.76 → 42.29 | 17 → 20 |
| Mathlib | 280.84 → 287.73 | 65.43% → 65.89% | 183.77 → 189.59 | 103 → 106 |

Multiply the additional requests by A's miss rate. That accounts for
78% of the increase in misses on Euler and 77% on Mathlib. The remainder
is the rate change at B's volume. This calculation cannot tell us why
the requests increased. A graph that runs out of space can lose useful
entries. Separating jobs that share a graph can do the same. A graph
lookup miss also includes cheap attempts that never reach the threshold
for saving a graph.

### Which worker held up the team?

In a separate full trace of each build use [Proofiler's worker
comparison](https://github.com/SaveTheRbtz/kefir-proofiler/tree/de59144)
to pair the [teams by export](evidence/namespace-workers.csv).
The [CPU estimates](evidence/namespace-phases.csv) assign 201.7 and
205.5 CPU-seconds to `source_miss`, including inlined operations. Across
all 11 teams, workers used 804.41 and 820.75 CPU-seconds. The busiest
thread and the last to return differed in six teams on A and three on B.

| Export | Worker CPU (s) | Maximum (s) | Maximum / mean | Last worker ready and waiting (s) |
| --- | ---: | ---: | ---: | ---: |
| Mathlib | 428.14 → 443.45 | 54.46 → 58.10 | 1.02 → 1.05 | 36.47 → 35.04 |
| Euler | 91.95 → 101.23 | 13.38 → 14.24 | 1.16 → 1.13 | 14.45 → 15.68 |
| Cedar | 46.36 → 41.99 | 6.61 → 8.67 | 1.14 → 1.65 | 7.48 → 7.15 |
| Std | 29.83 → 25.65 | 4.80 → 4.37 | 1.29 → 1.36 | 3.82 → 1.46 |

Cedar saved CPU time overall while lengthening the busiest worker's
path. Euler distributed a larger job more evenly. Follow the individual
declarations on Cedar and test whether keeping temporal neighbors
together when a graph would overflow helps Euler and Mathlib.

The first teams started at 11.61 and 11.78 s. Before those starts, too
few runnable threads accounted for 37.89–37.90 and 42.00–42.02 idle
CPU-seconds respectively, even with the other readers. Over each entire
recording that shortage cost 67.98–67.99 and 71.48–71.50 CPU-seconds.
These ranges bound missing exit times, rounded outwards. Repeated
timing uncertainty belongs to the untraced runs above.
