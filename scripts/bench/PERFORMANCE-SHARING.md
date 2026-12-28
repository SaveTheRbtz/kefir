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

## Can a stalled proof block publication?

A proof can hold up acceptance while later proofs finish. The
[first streaming version](https://github.com/SaveTheRbtz/kefir/tree/9bc5551/src/check/environment/frozen)
required every worker to acknowledge each interval before the reader
could reuse its storage. Even an empty assignment needed an answer.
The [next experiment](https://github.com/SaveTheRbtz/kefir/compare/9bc5551...35f325d) removed that rendezvous.

On Linux and 64-bit Windows the [reader](../../src/check/environment/validation/stream.rs)
assigns each proof as it arrives. Before it can block for more input, open
a private declaration stage or stop, it publishes one immutable view to
all lanes with new work. This also works on a pipe that stays open.
Each job keeps its own visibility limits, universe scope and authority.
The writer retains the name index. A proof sees exactly its original
name and byte prefixes, even when later records share the same view.
A later declaration can fill an atomic name slot, so a reader checks
the declaration ordinal before using the entry.

A [lane](../../src/check/environment/frozen/pipeline.rs) owns a deterministic
sequence of jobs, a private evaluator and its resource ledger.
The immediate namespace selects a preferred lane. Consecutive jobs
in that namespace try the last assigned lane first. This lets a run of
siblings reuse one graph even after moving to a less loaded lane.
Count one unit per new source expression and one per obligation. When the
preferred lane would exceed the mean by more than the largest obligation
seen, use the least loaded lane. Even if all names share one prefix, that
lane's previous load is at most the old mean, and adding the next job
preserves the bound. This estimates input volume. A short reduction can
cost more than a long proof.

A free pool thread can steal a lane or a [branch of its queued
declarations](../../src/check/environment/frozen.rs). After a lane has
charged a full work block, a proof that costs more than all its predecessors
triggers a look at the latest published view. Divide that proof's charge
by the preceding charge, rounding up, to estimate how many successors
to expose. Cap this count at the length of the processed prefix. Stop at
the first body whose root was visible to the preceding queued declaration,
since the lane may already have checked that expression.

Each selected job gets its own graph and ledger even when run inline.
Workers split the available indices in two recursively. Short reads can
change the shape of that tree. They cannot change the selected jobs.
The owner retains its original graph, adds the work of both branches
and accounts for the larger scratch peak above the retained bytes.
The optional `stolen_declaration_branch` counter records a hit when a
different thread runs the right branch.

Each lane holds at most its running view and the newest pending view.
Workers write results into the original slots. Once they join, the reader
checks the consecutive verified prefix. An earlier failed proof takes
precedence over a later input error.

Workers can [check a miss privately](../../src/check/environment/frozen.rs)
against the original prefix while other lanes continue. The reader and
workers draw from a [shared budget](README.md#accounting). If memory
pressure displaces a graph, the checker rebuilds only the affected lane
after the other graphs retire.

Concurrent regular file checks in one process share a pool. Within each
file the [decoder](../../src/decode/primitive_decode/typed.rs) appends
applications, binders and monomorphic constants directly to reserved
storage while workers check earlier proofs. The
[previous decoder](https://github.com/SaveTheRbtz/kefir/blob/b795cdb/src/decode/primitive_decode/typed/parallel.rs)
split a resident buffer among workers, wrote proposals to scratch and
merged them in order. The direct path avoids these joins and computes
metadata once the preceding operands are available. A pipe can block on
a separate reader stack. The Arena harness launches a process per export.

An [open-stream test](../../src/run.rs) holds the first proof until a proof
beyond the first 127 finishes and observes verification progress twice before EOF. The
[pipe tests](../../tests/proof_workers.rs) cover competing failures and
check the reported position and charges with different thread limits.
An earlier [short-read test](https://github.com/SaveTheRbtz/kefir/commit/37a5a43)
measured 0.95 ± 0.11 ms from the first write to rejection of a malformed
line after three valid declarations, including launch. The previous reader
had no report by 250 ms in any of four alternating pairs. Both withheld
acceptance of valid input until EOF.

### Can decoder helpers get ahead of admission?

Yes. On the first 16 MiB of Std, seven helpers accounted for all 60
samples in the asynchronous application parser. In a separate diagnostic
the reader consumed 190,244 prepared rows out of 223,496 applications.
Adding metadata let it consume 40,083 complete application rows. Helpers
could use the immutable prefix and the immediately preceding application
in their chunk. The [earlier dependency replay](PERFORMANCE-TARGET.md)
allowed arbitrary preceding local rows, all expression kinds and ready
name and level tables.

The [paired measurements](evidence/decoder-lookahead.csv) compare each
experiment with [direct admission at 58067dc](https://github.com/SaveTheRbtz/kefir/commit/58067dc).
The reader handled the first chunk and any late work. It never waited
for a helper. All publication and decisions stayed in input order.

* **Read** allowed one 512 KiB read with 64 KiB logical chunks. **Parse**
  added one task per later full chunk. **Metadata** also computed application
  rows and scheduled the nearest chunk first.
* **Group** raised the read ceiling to 1 MiB and gave a task up to four
  chunks. **Bounded** also limited each request to the bytes already
  consumed after the first chunk. This preserved the two progress
  observations required by the open-stream test. The larger initial
  request had exposed only one.
* Three direct controls tested an early record tag check, tracking the
  last LF on every read, and tracking it only with pending proofs.

Metadata cut elapsed time **5.85% ± 2.34%** on 400,000 consecutive
applications, while adding **95.38% ± 1.00%** instructions. On the 16 MiB
Std and Mathlib prefixes it added **3.14% ± 0.15%** and **2.84% ± 0.08%**
instructions respectively. Neither time change was resolved. Keep the
direct reader. With pending proofs the reader can reuse the position of
the last buffered LF until it reaches that line, avoiding another scan
for every intervening record.

Each comparison used the six orders of three native release builds
without PGO on eight Intel logical CPUs. Changes are means of paired
percentages with 95% Student half-widths in percentage points. Measure
elapsed time separately from user-mode perf counters. The CSV names
Std and Mathlib prefixes by MiB, ending at the last complete line.
The chain contains 32,768 linked theorems. Exit codes, reports and
charged work matched after excluding build and specification hashes
and managed peaks. The prototypes reserved extra input and proposal
space. The samples and row counts above are individual diagnostics.

### Does faster publication mean less work?

Use [the 514-export receipts](evidence/frontiers.csv) for end-to-end
comparisons. Each run checked all exports from scratch on eight Intel
logical CPUs with automatic proof workers. Every run produced 273 accepts,
225 rejections and 16 input errors. The table reports means and two-sided
95% Student intervals across runs of each fixed image. They exclude
retraining variation. Host contention varied, so use instruction counts
and check the individual wall times before inferring a speedup. RSS is the
peak simultaneous sum sampled every 100 ms.

| Version | Runs | Elapsed (s) | Instructions (B) | CPUs active | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Production at 37a5a43 | 2 | 69.79 ± 17.86 | 722.4388 ± 0.0096 | 6.40 ± 2.20 | 5.57 ± 2.61 |
| Direct slots with OnceLock | 2 | 62.71 ± 35.22 | 722.4868 ± 0.0029 | 6.95 ± 2.29 | 5.05 ± 0.71 |
| Direct slots in existing space | 2 | 66.99 ± 6.50 | 722.4372 ± 0.0015 | 6.65 ± 1.66 | 4.64 ± 6.17 |
| Streaming 15009 | 2 | 81.14 ± 26.51 | 827.7807 ± 0.0047 | 6.40 ± 0.98 | 8.17 ± 1.39 |
| Growing window | 2 | 68.39 ± 24.08 | 759.6684 ± 0.0024 | 7.05 ± 2.12 | 8.17 ± 1.48 |
| Every nth job | 2 | 77.87 ± 17.90 | 864.1525 ± 0.0415 | 7.14 ± 0.80 | 8.21 ± 7.29 |
| Shared pull | 2 | 74.11 ± 31.97 | 848.3354 ± 16.1961 | 7.35 ± 2.25 | 7.30 ± 0.85 |
| Broad namespace | 2 | 70.18 ± 19.78 | 766.6935 ± 0.0238 | 6.73 ± 0.92 | 8.08 ± 0.78 |
| Two choices | 2 | 78.73 ± 28.73 | 834.6268 ± 0.0649 | 6.87 ± 0.91 | 7.76 ± 0.11 |
| Immediate namespace | 2 | 67.58 ± 2.48 | 768.9581 ± 0.0104 | 7.15 ± 0.23 | 7.34 ± 0.09 |
| Shared pool | 2 | 93.71 ± 62.97 | 949.1465 ± 5.8597 | 6.34 ± 3.82 | 8.16 ± 0.33 |
| Bounded checker | 2 | 156.27 ± 46.91 | 1673.0257 ± 0.0223 | 6.83 ± 1.72 | 8.45 ± 1.36 |
| Credit checked inferences | 2 | 129.09 ± 52.23 | 1317.6625 ± 0.0725 | 6.47 ± 1.15 | 6.48 ± 0.80 |
| Reduce before comparing | 2 | 186.91 ± 57.23 | 2000.9712 ± 0.0504 | 6.66 ± 1.48 | 7.84 ± 2.19 |
| Streaming with ordered retries | 2 | 75.15 ± 17.12 | 848.3547 ± 1.9981 | 7.10 ± 0.67 | 7.75 ± 3.38 |
| Resume interrupted judgments | 2 | 74.79 ± 24.40 | 847.3386 ± 0.4215 | 7.05 ± 1.10 | 7.75 ± 1.32 |
| Check independent arguments in the pool | 2 | 70.95 ± 24.66 | 848.1681 ± 4.5183 | 7.30 ± 1.87 | 7.52 ± 2.17 |
| Reopen checked binders in the pool | 2 | 73.02 ± 19.54 | 850.7624 ± 5.0057 | 7.15 ± 1.32 | 7.85 ± 2.68 |
| Decode mixed records across the pool | 2 | 73.82 ± 37.92 | 853.1650 ± 2.2808 | 7.13 ± 3.42 | 8.28 ± 8.17 |
| Recurse and recover in the pool | 2 | 74.36 ± 29.03 | 854.6813 ± 4.5702 | 7.04 ± 1.45 | 7.92 ± 1.00 |
| Plan recovery independently of placement | 2 | 74.12 ± 23.65 | 858.5975 ± 49.2833 | 7.07 ± 1.95 | 7.72 ± 3.33 |
| Spread excess namespace work | 2 | 71.57 ± 30.58 | 868.3740 ± 6.0928 | 7.33 ± 3.08 | 8.39 ± 0.79 |
| Expand certified strings in the graph | 2 | 67.46 ± 2.08 | 864.4150 ± 16.3968 | 7.67 ± 0.37 | 7.28 ± 1.12 |
| Resolve cold stalls against their original prefix | 2 | 68.93 ± 4.35 | 857.8061 ± 9.9422 | 7.50 ± 1.49 | 7.72 ± 2.23 |
| Check rigid roots and wide naturals in the graph | 2 | 68.67 ± 2.55 | 879.8710 ± 34.1336 | 7.62 ± 0.99 | 7.65 ± 1.95 |
| Expand byte arrays and compare unit-like terms in the graph | 2 | 69.22 ± 1.34 | 871.5077 ± 8.7833 | 7.70 ± 0.04 | 7.81 ± 2.74 |
| Compare inductive families against sorts directly | 2 | 67.61 ± 9.08 | 875.7163 ± 7.5654 | 7.69 ± 0.02 | 7.31 ± 2.89 |

The [direct comparison](evidence/frontiers-direct.csv) ran `627d6bf` and
`035ce75` in the order AB, BA, BA, AB. It used the same two images as
the counter runs, with neither a profiler nor a memory sampler. Both
used automatic workers. Direct time was **61.96 ± 8.58 s** before streaming
and **67.06 ± 3.06 s** afterward. The mean relative change across pairs was
8.90 ± 16.59%. CPU time changed by 20.21 ± 9.24%. Each export
had exactly the same work and peak capacity as in its own counter runs.

The new build retired **21.22 ± 1.05% more user instructions** than
`627d6bf` in the counter runs. This comparison pairs the two trials by
number. The direct measurements above provide the timing comparison.
[Group the exports](evidence/frontiers-cost.csv) and the nine libraries
account for 145.35 ± 7.52 billion of the 153.28 ± 7.57 billion extra
instructions. Mathlib alone adds 75.33 ± 0.38 billion. All 54 stress
cases combined add 7.26 ± 0.05 billion. These comparisons
include differences in training
and code layout as well as the changes to verification and scheduling.

On the latest build, two counter runs used **7.69 ± 0.02 of 8 logical
CPUs** on average. This is task CPU time divided by elapsed time. It
includes runtime overhead and says little about an individual core or
a single large proof. The [Std trace](evidence/frontiers-traces.csv)
still shows the busiest pool thread using 1.33 times the mean CPU service
in one diagnostic run.

At the measured cost of 520.24 ± 71.54 CPU-seconds, even a perfect
distribution over eight CPUs would take 65.03 ± 8.94 seconds. Ten seconds
allows 80 CPU-seconds. Holding the service rate fixed, reaching the goal
requires eliminating **84.62 ± 2.11%** of the work measured in CPU-seconds.
Mathlib, CSLib and Navier–Stokes Euler used **73.67 ± 0.22%** of user
instructions together. Optimizing only the 918 successful handoffs would
leave the cost of decoding and the much more frequent graph successes.
Measure both in those three libraries.

The [streaming checker](https://github.com/SaveTheRbtz/kefir/commit/662225b)
processed a pipe without waiting for EOF. It eliminated whole-file replay.
The [resumption change](https://github.com/SaveTheRbtz/kefir/commit/5b6c6d5)
kept interrupted comparison, reduction and application prefixes within the
same graph. At [the first parallel argument revision](https://github.com/SaveTheRbtz/kefir/commit/5ca943f)
the suite spent **17.76 ± 0.69% more instructions** than the direct slots
in [627d6bf](https://github.com/SaveTheRbtz/kefir/commit/627d6bf). These
are two differences paired by trial number. The timings do not resolve
a speedup. Mathlib alone added 54.07 ± 4.72 billion instructions. A
single stress case, `perf/grind-field-kernel-cancel`, added 17.3008 ±
0.0001 billion. All 20 of its final theorems exhausted the first attempt
and repeated work in separate cold checks. A namespace-only change kept
all 20 stalls, even when one lane owned those proofs.

Progress must measure completed obligations. One experimental version
let a diagnostic probe displace a pending positive check and declined
at Mathlib declaration 655,441. Restoring the order of those attempts
let the check finish with the same initial allowance. Exclude incomplete
runs from speed comparisons.

### What can a second worker verify?

The [graph checker](../../src/check/environment/kernel/dag/typing.rs)
checks the statement, then infers the function prefix once. To split the
last two arguments, the remaining Pi bodies must each ignore their latest
binder. The resulting type must match the expectation. A failure to show
this during planning leaves the ordinary application check available.

Fresh source rows and available CPUs bound the initial plan. A small
application with two distinct application or lambda operands can also
yield after 2²⁰ graph steps. If both operands still need checking, the
planner tries the same independence checks. The parent keeps its graph,
including completed judgments and available continuation frames. A
mandatory child uses the shared resource budget through completion.

A branch names its operand, the checked function prefix and a position
in that prefix's signature. It reopens the same binders with the original
universe scope and authority. This works even for function-valued domains.
The planner can reuse a leaf only for the same term and expected domain
in that context. No private graph identity crosses a fork.

Use [argument steps](README.md) to count actual work per placement.
The [compact proof test](../../tests/proof_workers.rs) repeats one open
expression under distinct bindings. Its syntax grows linearly and the
number of applications checked grows quadratically.

The following [historical argument counters](evidence/frontiers-arguments.csv) use separate
release builds with statistics enabled. Each library ran once per image.
The closed-only planner found no splits. Reopening checked binders, omitting
a private name index and considering a split after one block of new rows
exposed 433 pairs. Recursive planning exposed four more. The table shows
the recursive build before the change to inline placement.

| Library | Pairs offered | Ran on another thread | Inconclusive pairs | Graph successes | General checks completed after a graph miss |
|---|---:|---:|---:|---:|---:|
| Std | 39 | 14 | 0 | 104,760 | 238 |
| CSLib | 85 | 24 | 0 | 425,852 | 200 |
| Mathlib | 313 | 79 | 5 | 731,438 | 502 |

A fork is a pair of branches. Nested forks count separately. An
inconclusive pair cannot reject the proof. The three versions completed
the same numbers of graph and general checks. Shared leaves eliminated
one check in the synthetic diamond and none in the eight candidate
lookups on Mathlib. The general checker still supplied 940 successful
checks across the three libraries.

### Can one namespace use more than one core?

Use [2,048 proofs under one name prefix](evidence/frontiers-namespace.csv),
each applying an identity function 256 times. In six alternating pairs
without a profiler, spreading the excess load reduced mean elapsed time
from 79.58 ± 4.58 to 41.91 ± 0.74 ms. Mean active CPUs increased from
2.13 ± 0.04 to 6.25 ± 0.14. CPU service also increased, from
169.77 ± 9.30 to 262.05 ± 3.76 ms. Four further pairs with instruction
counting used 601.38 ± 0.52 and 604.45 ± 5.11 million user instructions.
Intervals are 95% Student intervals. The single inline pair is a control
for correctness. The full Arena experiment does not establish the same
wall-time improvement.

### Which judgments still need a second evaluator?

Count completed judgments at the same declaration frontier and name.
Fewer handoffs alone can hide a failed attempt. These are single
[diagnostic runs](evidence/frontiers-migration.csv) with counters on.
Each column counts checks completed by the general evaluator after the
graph was inconclusive. The same 1,263,029 roots entered the graph.

| Change | Std | CSLib | Mathlib | Total |
|---|---:|---:|---:|---:|
| Spread excess namespace work | 238 | 203 | 502 | 943 |
| Expand certified strings on demand | 100 | 169 | 351 | 620 |
| Probe stalled proofs in a private prefix | 100 | 169 | 351 | 620 |
| Check rigid roots and large naturals | 59 | 125 | 293 | 477 |
| Check byte arrays and unit-like equality | 59 | 125 | 293 | 477 |

The graph took over all 466 of the missing judgments. An isolated trial
removing the guard on repeated predecessors looked promising by count
alone. Of the 56 handoffs that disappeared, just 25 reached a graph
success. The other 31 became inconclusive in both value evaluators.
Keep the guard. On Std, a separate trial comparing two projected fields
after reducing their subjects still needed the same 59 general successes.

To test deletion, bypass general verification on retained single
declarations with bodies, including their serial retries. Leave ordinary
checking available. Run the same inputs with one physical proof thread
per file and compare verdicts and diagnostics with the pinned reference.
These are [coverage tests](evidence/frontiers-coverage.csv), one run per
input, with instrumentation and concurrent host work.

| 505 non-library exports | Matched | Declined | Timed out at 90 s | General successes in completed runs |
|---|---:|---:|---:|---:|
| Before byte arrays and eta | 505 | 0 | 0 | 37 |
| Same code with general verification bypassed | 476 | 28 | 1 | 0 |
| After byte arrays and eta, recovery enabled | 505 | 0 | 0 | 14 |

Eleven byte-array exports and nine eta exports declined in the deletion
test. The graph now covers the 23 successful general judgments on those
inputs. It resolves literal constructors only under a visible certificate.
For records it checks the common type, eta permission and every dependent
field before recording that the type is unit-like. Exact equality of
function types permits applying both sides to the same fresh local.

For [the nine libraries](evidence/frontiers-oracles.csv), the bypass
used one proof thread per export. Init Prelude matched. Std, Init and
Reachability hit the reduction path limit. CSLib and Mathlib timed out
at 270 seconds. Cedar, Con Leche and Navier–Stokes Euler timed out at
390 seconds. These deadlines were for diagnosis. Each timeout leaves
the result unknown.

[Repeat the bypass](evidence/frontiers-removal.csv) after both the graph
changes and the removal of the original let scan. Select the 31 completed
declines, keeping the same input bytes and inline placement. All 20 byte
array and eta cases now check with zero graph misses. Ten remaining cases
reach the reduction path limit. `perf/ite-taken-branch` is unsupported. The six earlier
timeouts were outside this repeat.

Together the nine libraries and 505 other exports used [918 successful
general judgments](evidence/frontiers-replay.csv) on 20 exports after
the byte-array and eta changes. Std, CSLib and Mathlib ran with automatic
proof workers and the remaining 511 used inline checking. This tally
combines placements and includes only successful general checks following
a graph attempt. Other uses of the general evaluator and the ordinary
checker are outside this count.

The last recorded event for 733 judgments was a failed type comparison.
That locates the handoff. It cannot explain what prevented the terms from
matching. A guard on large predecessors accounted for another 125. The
CSV groups these observations by export, with evaluator steps before and
after the handoff. Start with Mathlib and Con Leche and trace the first
unresolved pair inside each comparison.

A graph miss alone can never justify rejection. The graph can now report
a specific contradiction when the mandatory judgment establishes a
non-proposition theorem, unequal universe sorts or a rigid local against
a sort. Interrupted and speculative comparisons remain inconclusive.
Keep general verification and ordinary checking until their surviving
cases have direct graph tests, including invalid twins.

### How much work does a failed proof repeat?

A stalled cold check could repeat a long positive search before trying
a bounded contradiction check. Give the latter the original declaration
prefix, including its private scratch space. Return to positive checking
if the negative check is inconclusive. An earlier definitive failure
takes precedence over later retries.

The [probe runs](evidence/frontiers-probes.csv) measured two attempts
on each trained executable. User instructions in billions with 95%
Student intervals fell from 5.295 ± 0.004 to 0.313 ± 0.001 for
`perf/proj-applied-struct-arg-bad` and from 5.103 ± 0.003 to
0.114 ± 0.004 for `perf/unfold-before-literal-bad`. Both rejected.
The positive `perf/grind-field-kernel-cancel` used 45,458,783 work
units after this change, up from 41,696,644. Work units describe the
checker's resource ledger. Instructions measure execution on this CPU.

A separate deletion removed a declaration retry for a let whose annotation
and value were the same inductive family. A committed nullary inductive
type and a sort have distinct rigid heads in either order. The ordinary
checker now records that evidence during comparison. On `bugs/constlevels`,
four alternating pairs took 3.56 ± 0.11 and 3.52 ± 0.04 million user
instructions respectively (95% Student intervals). Keep this change for
the simpler handling of invalid proofs.

### What can move between workers?

The [large-proof retry](../../src/check/environment/kernel/parallel.rs)
gives each premise a logical owner. A consumer can proceed conditionally
with a lazy reference to a written annotation or an earlier argument.
Binders scope over their bodies and domains can refer only to earlier
arguments. Nothing escapes until all partitions pass. The same pool can
take another branch while joining a sibling. Readers no longer park on
premise condition variables. A worker can still have to evaluate a shared
argument in its own graph.

An attempted shortcut in recovery used the expected domain in place of
the written lambda annotation. It accepted a negative fixture. The
regression test preserves the written annotation even when the expected
domain is convertible.

The [placement checks](evidence/frontiers-placements.csv) compare each
export's logical work and peak managed bytes. In `open`, both normal runs
and a process hosting all readers agreed. An inline run charged Mathlib
110,794,372,951,068 work units instead of 140,107,071,125,670. Recovery
still used the execution thread count to partition an expensive check.
The `final` version chooses those partitions from the original reservation
and changes only where the checks execute.

Each placement ran the 514 exports from scratch. The automatic and inline
checks used the release executable. The pooled driver linked the same
trained library, opened each file independently and returned results in
input order. Each digest covers the mapping from export name to the pair
of work and peak charges, encoded as compact JSON with sorted keys.
The selected version matched on all 514 in all three placements.
This checks scheduling on the same host. Changing the available CPU count
can change the plan.

The full input still has to remain addressable. Later records may refer
to any earlier expression. The writer bounds the number of queued views
per lane, while retained syntax and job storage grow with the input.
Reclaiming arbitrary old rows would need a last-use guarantee or backing
storage.

### Should comparison wait for reduction?

The [local probes](evidence/frontiers-probes.csv) include two expensive
negative cases and a positive recursive computation. To separate comparison
order from code layout, a [second experiment](evidence/frontiers-policy.csv)
used a single native release image without PGO. Each policy paid for the
same thread-local selector. The eight policies ran once forward and once in reverse.
All checked Std and rejected both invalid inputs. These are user instructions
on Std in billions, with 95% Student intervals for two trials.

| Policy | Instructions (B) |
|---|---:|
| Bounded comparison | 40.95 ± 0.30 |
| Skip probes on reduced heads | 40.95 ± 0.66 |
| Use identical verified proof types | 40.95 ± 0.56 |
| Delay the first uncertain comparison | 41.16 ± 0.03 |
| Reduce nonrigid heads first | 71.77 ± 0.05 |
| Allow only outer probes | 78.05 ± 0.10 |
| Suspend after a short probe | 91.251 ± 0.002 |
| Postpone every probe until the final attempt | 98.71 ± 0.04 |

Reducing first can destroy a common head that would have closed a comparison.
A delayed probe can then pay for both reductions and the original comparison.
Retain bounded comparison and resume a partially checked prefix only when the
operation and all its inputs match.

### Should only idle workers start the second branch?

The [fork experiment](evidence/frontiers-idle.csv) used two balanced proof
trees of 65,536 leaves under a binary function on proofs. The negative twin
passed a proposition in place of a proof in the left subtree. A diagnostic
build ran each policy four times with one thread and four times with four.
For a valid input every policy used exactly 21,545,710 work units. A stolen
branch supplied its result at the join without starting again.

On the invalid twin, waiting for left success always used 32,703,419 units.
Running both premises always used 33,130,675. Offering the second branch
only to a thief used the lower amount inline and the higher amount in all
four parallel trials. A timing-dependent difference of 427,256 units could
change a resource verdict near the limit. Keep logical ownership fixed.
A worker can steal the mandatory check. A race cannot decide its charge.

### Where did workers wait?

[Proofiler traces of Std](evidence/frontiers-traces.csv) separate sleeping
from runnable delay and actual execution. Each row is one diagnostic run,
sometimes concurrent with compilation. Durations summed across threads
can exceed elapsed time. The worker start delay in the full-suite CSV
uses a separate 100 ms sampler, so zero there means a team was already
visible at the first sample. Where the reader runs inside the pool, the
worker columns include its time. The trace groups all eight pool threads
by their actual scheduled spans. There is no separate reader measurement.

| Std trace | Reader running (s) | Workers running (s) | Workers waiting (s) | Workers runnable (s) | Busiest / mean |
| --- | ---: | ---: | ---: | ---: | ---: |
| Streaming 15009 | 2.22 | 15.28 | 11.01 | 1.75 | 1.20 |
| Growing window | 2.18 | 14.44 | 3.82 | 1.86 | 1.10 |
| Every nth job | 2.52 | 17.10 | 1.63 | 1.59 | 1.09 |
| Shared pull | 2.84 | 18.33 | 0.77 | 5.81 | 1.06 |
| Broad namespace | 1.71 | 9.16 | 5.70 | 0.13 | 3.46 |
| Two choices | 2.37 | 15.98 | 1.39 | 0.81 | 1.08 |
| Immediate namespace | 2.38 | 14.01 | 2.84 | 3.65 | 1.14 |
| Shared pool | 3.05 | 17.56 | 3.87 | 23.27 | 1.52 |
| Bounded checker | — | 39.21 | 6.99 | 2.69 | 1.15 |
| Credit checked inferences | — | 31.16 | 8.21 | 19.23 | 1.25 |
| Reduce before comparing | — | 56.73 | 14.55 | 38.80 | 1.25 |
| Streaming with ordered retries | — | 22.72 | 29.56 | 106.62 | 1.61 |
| Resume interrupted judgments | — | 23.47 | 23.88 | 98.40 | 1.67 |
| Check independent arguments in the pool | — | 23.26 | 16.80 | 38.79 | 1.60 |
| Reopen checked binders in the pool | — | 20.03 | 17.85 | 29.82 | 1.81 |
| Decode mixed records across the pool | — | 21.06 | 13.19 | 75.32 | 1.64 |
| Recurse and recover in the pool | — | 20.60 | 3.96 | 77.60 | 1.33 |
| Plan recovery independently of placement | — | 19.98 | 3.59 | 32.88 | 1.33 |
| Spread excess namespace work | — | 20.49 | 3.58 | 24.85 | 1.28 |
| Expand certified strings in the graph | — | 20.96 | 0.19 | 79.14 | 1.30 |
| Resolve cold stalls against their original prefix | — | 21.31 | 18.44 | 66.18 | 1.71 |
| Check rigid roots and wide naturals in the graph | — | 21.10 | 3.08 | 29.18 | 1.32 |
| Expand byte arrays and compare unit-like terms in the graph | — | 21.05 | 3.19 | 26.79 | 1.27 |
| Compare inductive families against sorts directly | — | 21.09 | 5.81 | 25.23 | 1.33 |

[Unwrapped checks of Std](evidence/frontiers-std.csv) used the same
optimized binaries with no profiling process. In each series the order
alternated forward and backward for four runs per image. The shared pull
counter gave four different logical work totals and four different peak
charges. In that trial each physical worker owned a cache. The order of arrivals
changed which earlier judgments a proof reused. Every fixed assignment repeated both
charges. The physical scheduling order may vary. A public resource decision
must remain reproducible.

### Reproducing the comparison

Use the [pinned inputs](README.md) and build each version with
`scripts/pgo/build.sh --synthetic`, native O3, one code generation unit,
fat LTO and `KEFIR_PGO_FEATURES=short-graph-hash,large-graph-cache`.
Train with `KEFIR_PGO_PROOF_THREADS=auto`. Run `scripts/bench/arena.py`
with `--arena-514`, the exports and checker, `--events instructions:u,cycles:u`
and `--allow-accounting-changes`. Leave job and proof counts automatic.
Use the same mimalloc preload with purge delay −1, arena eager commit 1
and THP setting 2. Compare each export's charges with the first trial of
its own build. Use the images and run IDs in the receipts to identify
the measurements.

The committed builds in the recent rows use these labels in the CSV files.

| Label | Commit | Change |
|---|---|---|
| `decode` | [9227389](https://github.com/SaveTheRbtz/kefir/commit/9227389) | Mixed expression records |
| `final` | [74776ee](https://github.com/SaveTheRbtz/kefir/commit/74776ee) | Placement-independent recovery |
| `balance` | [c490fef](https://github.com/SaveTheRbtz/kefir/commit/c490fef) | Namespace placement |
| `strings` | [85ce93d](https://github.com/SaveTheRbtz/kefir/commit/85ce93d) | Certified strings |
| `recovery` | [1f34b54](https://github.com/SaveTheRbtz/kefir/commit/1f34b54) | Bounded contradiction check |
| `graph` | [580aecf](https://github.com/SaveTheRbtz/kefir/commit/580aecf) | Rigid roots and wide naturals |
| `unify` | [f5516fa](https://github.com/SaveTheRbtz/kefir/commit/f5516fa) | Byte arrays and eta |
| `rigid` | [035ce75](https://github.com/SaveTheRbtz/kefir/commit/035ce75) | Sort versus inductive type |

The `tree` control used recursive splitting before the placement fix. The
`unguarded` control removed predecessor limits from `strings`. The deletion
test bypassed general checking of retained single declarations with bodies,
first on `graph` and again on `rigid`. Each diagnostic image had separate
counters. Use its digest to join rows across diagnostic tables.

* The split and shared queues used the same checker. Removing the limit
  of two large inputs changed time by +0.33 ± 9.82 s and instructions by
  −0.00031 ± 0.00075 billion across four pairs. The first Mathlib worker
  observation came 18.82 ± 5.72 s later under higher reader concurrency.
* Each one-split pair prepared the same prefix around half the file.
  The control held execution until EOF. The second arm launched early.
  The copied version duplicated payloads, the segmented version shared
  prefixes with separate tails and the dense version used stable contiguous
  addresses. Use two valid pairs per build. One setup pair inherited the
  hold flag in both arms and is excluded.
* The continuous versions first promoted the initial expression array
  into a mapping, then reserved it before reading. Both limited the writer
  to two outstanding intervals. The window version allowed an extra
  interval per proof lane. The adaptive version grew its planning interval
  with the input seen. Both still needed acknowledgments.
