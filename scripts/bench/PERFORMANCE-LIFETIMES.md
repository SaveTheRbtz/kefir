# Expression lifetime and performance in Kefir

The [follow-up experiments](PERFORMANCE-REGIONS.md) test disabling mid-check
collection, rewinding at comparison exits and retaining a single escaping row.

The old GRH limit combined a temporary growth cost and a much larger lifetime problem. Chunking removed the temporary cost. The next full run reached capacity for 2³² expression rows and still declined for storage. To separate construction from liveness, count survivors at points where the checker can enumerate every root, then run the same checks with and without reclaiming the rest.

On Linux, the [lifetime changes](#must-every-local-variable-keep-its-type-alive) cut peak RSS **85.38% [85.25, 85.50]** on dependent binders, **54.52% [54.22, 54.83]** on repeated substitutions and **91.08% [91.06, 91.10]** on a reduction-limit case. Those are generated controls. The [full Arena measurements](#how-much-did-arena-change) and the [Windows proof diagnostic](#did-the-declaration-fit) answer different questions.

Letters in the evidence identify measured builds. A is the chunked parent, B changes the head loop and C adds private head collection. D and E change structural comparison. F, G and T study the lifetime of terms across comparisons. H changes the binding stack. I includes universe levels, P trims a suffix of bindings, J follows the actual binding paths and K skips inactive local entries. L packs the sequence cache, M recycles local rows and N moves cached constant data into the value itself. T1–T3, X and O are separate layout experiments. Each table names its baseline. Intervals are paired 95% Student intervals on log ratios unless otherwise specified. They cover repeat variation of the measured images on the stated machine.

## Which generated expressions must stay live?

An [expression ID](../../src/syntax/expressions.rs) is four bytes. The **row it names** is 16 bytes. At the [original GRH decline](evidence/grh-allocation-boundary.json), Kefir had processed 536,817,385 records and retained 2,147,483,648 rows. Each record can supply at most one explicit expression. That leaves **at least 1,610,666,263 generated rows** (24 GiB). This bound says nothing about how many could die before the declaration ended.

**Test the lifetime first.** Count rows created during one uninterrupted head reduction. Stop at a step boundary after at least 262,144 new rows, start from the machine's actual handles and follow syntax edges to their children. Count each new slot once with a separate stack and bitmap. Then add roots from binding plans, templates and their rule prefixes, completed heads and locals, in that order, keeping the same bitmap. Older terms cannot point into this interval. A handoff ends the interval. [All 260 snapshots](evidence/head-reachability.csv) give the root counts (including duplicates), highest referenced position relative to the start and additional unique rows reached by each group.

Where could we observe this? Across the 278 original exports, the largest **end minus start** observed at ordinary session exit was 1,037,965 rows on `con-leche`. Short files used one proof worker, large files automatic workers. This measures net growth and can miss a transient spike. We therefore kept the original suite for regression testing and built three separate controls.

```sh
python3 scripts/bench/head_controls.py target/arena-corpus/exports/perf/ite-taken-branch.ndjson accept target/accept.ndjson
IN=target/accept.ndjson target/pgo/kefir --single-pass --proof-threads=1 --axiom-policy=allow-all-declared-axioms
```

The [generator](head_controls.py) checks the input hash and adds four unused records just before the last theorem. A raw `imax` selects [ordinary inference](../../src/check/environment/validation.rs) for that theorem. `reduction-limit` keeps the original numeral 300, `accept` uses 9, and `reject` additionally supplies an ill-typed argument. Use a distinct output name for each.

* On `reduction-limit`, 31,414 of 54,005,454 rows in one interval were reachable at its last snapshot. The reducer reached 28,583 and the template and prefix caches added 2,831. That is **0.0582%** in this snapshot. This diagnostic process eventually hit its 3 GiB address-space cap. We excluded it from timing.
* On `accept`, at the first snapshot the machine reached 775 of 262,179 rows. The plan cache added 83,356 and templates and prefixes added 2,552. **Ignoring caches would have underestimated reachability by more than 100×.** Some entries can be discarded at the cost of recomputation. These counts bound what the owners can read. A minimal proof may need less.

**Exploit the order already present.** [Go's Green Tea collector](https://go.dev/blog/greenteagc), [enabled by default in Go 1.26](https://go.dev/doc/go1.26#runtime), accumulates nearby marks while a page waits in a queue. Its [span scanner](https://go.dev/src/runtime/mgcmark_greenteagc.go#L842) tracks marked and scanned objects separately and selects sparse or dense scans. Kefir has a stronger invariant. During [consecutive steps of one head](../../src/decode/primitive_decode/ordinary_session/inference/driver.rs), every child precedes its parent. A single descending pass visits a row after every possible parent, even within a word. Skip empty words and visit only set bits. This removes the queue, scanned bits and synchronization. The sparse control gives little reason to load every row with SIMD.

Moving survivors is a separate choice. The [term compactor](../../src/syntax/expressions/compact.rs) uses an [offset vector](https://www.steveblackburn.org/pubs/papers/ovc-ismm-2026.pdf#page=4). Each 32-row group needs one 32-bit mark word and the destination of its first survivor. Count earlier set bits to translate a reference. That costs 256 KiB per 16 MiB scanned. Move survivors forward in source order, rewrite the same root slots and repair compact operands. The rows and their escaped operands both move toward lower addresses. Keeping escaped operands out of line ensures the write cursors never pass unread data.

In C, only the head's unpublished suffix can move. Pin earlier rows, binding plans and transported templates. Invalidate any rule prefix with a movable key, argument or result. Stop at a child request, finite attempt, completion or error. The trigger is one growth chunk. Revisit at most half a chunk of survivors so even a fully live interval requires at least half a chunk of fresh allocation before another scan. Scratch space and work are charged. Reuse slots without shrinking the backing store. Let payloads, level lists and literal bytes still retire with the declaration. A long run of short owners, a late pinned ID or one very large step can still exhaust storage.

**Separate the cost of collecting from the cost of driving the reducer.** A is the chunked parent, B keeps consecutive head steps in the reducer, and C adds compaction to B. Linux i5-10210U, Rust 1.95, native O3, fat LTO, synthetic PGO. Each block runs all three in varying order. Arithmetic means and paired log-ratio 95% Student intervals quantify variation between runs of these binaries. The controls used one proof worker, the system allocator and a 6 GiB address-space cap. Hardware counters ran in separate blocks. [Input and build hashes](evidence/head-builds.json) · [All control measurements](evidence/head-controls.csv)

| Control | Blocks per mode | A → C peak RSS, MiB | RSS change | A → C elapsed, s | Elapsed change |
| --- | ---: | ---: | ---: | ---: | ---: |
| Accept | 6 | 141.59 → 63.84 | −54.91% [−54.94, −54.88] | 1.257 → 1.183 | −5.87% [−9.28, −2.33] |
| Reject | 4 | 141.56 → 63.84 | −54.90% [−54.95, −54.85] | 1.301 → 1.226 | −5.72% [−8.23, −3.13] |
| Reduction limit | 4 | 1,009.75 → 122.59 | −87.86% [−87.97, −87.75] | 13.191 → 12.270 | −6.97% [−9.45, −4.43] |

On the largest control B cut user instructions by 4.918% and C added 0.605% relative to B. The net reduction was 4.343% (each interval narrower than 0.001 percentage points). From B to C, time changed −1.79% [−3.05, −0.50] on this control, −0.65% [−3.25, +2.02] on acceptance and −0.02% [−2.61, +2.65] on rejection. Every build reached the same reduction limit at declaration 1,442. Managed peak on this input fell from 1,071,783,850 to 138,806,362 bytes. That deterministic ledger includes retained capacities and temporary reservations. RSS is measured separately.

## When does a visited set cost more than the walk?

**Check which limit arrived next.** A [Windows trace of the chunked parent](evidence/grh-row-pressure.json) on the original 61,570,595,788-byte GRH input recorded the move from 2³¹ rows to the next chunk with 38,860,435,127 live managed bytes. That is 36.19 GiB. The earlier estimate of 35.04 GiB held other allocations fixed at the public refusal. This observation was in speculative repair with a different live set. The progress counter there does not identify the theorem.

The trace subsequently reached **capacity for 2³² rows** with 76,027,256,151 bytes charged (70.81 GiB). The last growth event establishes capacity. It cannot tell us if every slot was filled or what caused the retry. Private bytes dropped from 75.78 billion to 0.67 billion, the work and declaration counters restarted, and the process read more bytes than the entire export. This matches the [serial restart path](../../src/run.rs). The trace covers one attempt on Zen 3 with a 96 GiB diagnostic budget. The 16 GiB production limit stays in place.

**Find the active operation.** In an 88.074 s window in repair, one thread accumulated 87.984 CPU seconds and the only other thread accumulated zero, with 24 logical processors available. A larger worker pool alone cannot divide a single serial dependency. Use Windows Performance Recorder to capture sampled CPU stacks, retain just the identified checker process and resolve the code addresses against the matching executable and PDB. The first two captures provided leaf addresses only. The next four supplied call stacks.

| UTC on Dec 12, 2026 | Stack samples in 131,072-slot activation / total | Share | Process faults/s |
| --- | ---: | ---: | ---: |
| 23:32:00 | 746 / 5,382 | 13.9% | 184,881 |
| 23:33:48 | 768 / 5,383 | 14.3% | 185,896 |
| 23:40:23 | 2,392 / 4,379 | 54.6% | 749,937 |
| 23:40:45 | 2,382 / 4,378 | 54.4% | 725,145 |

These are inclusive sample counts with zero reported lost events. Faults include soft faults and use the process observation interval around each capture. They give no disk-read count. Adjacent samples share execution history. Compare the windows separately. Extrapolating a 54% saving to the full proof would assume that these few seconds represent the entire run and that activation disappears completely.

**Keep the allocation, expire the facts.** A structural equality walk must discharge every outstanding obligation. A pair inserted while checking one conjunction cannot certify another one, even if the next request has the same IDs. An early mismatch may have abandoned the first conjunction. The [visited list in hnswlib](https://github.com/nmslib/hnswlib/blob/master/hnswlib/visited_list_pool.h) uses a fresh generation per search and clears on wrap. [Kefir](../../src/check/environment/normalization/full/positive/reuse.rs) needs two kinds of pairs. Put the kind in the low bit, reserve zero for empty and use the remaining seven bits for 127 generations. Advance only when the table is needed. Clear before a stamp repeats. Keep the allocation in one inference driver and release it on exit.

One stamp and two full-width IDs need nine bytes per slot. Four stamps beside four pairs make a 36-byte group with no padding. A 131,072-slot table takes 1,179,648 bytes instead of 1,572,864. The number of slots, hash, warm-up and 16-probe bound stay fixed. A full neighborhood drops the reuse opportunity. The worklist still checks the pair. Retaining storage can raise the live charge between walks, so measure both peak capacity and time across a complete check.

**Test both sides of activation.** The [generator](structural_controls.py) makes two encodings of the same type. One repeats each leaf within a row and the other repeats the whole row. A cast from one to the other requires structural comparison. Repeat the cast to vary the number of walks independently of the graph size.

```sh
python3 scripts/bench/structural_controls.py 64 512 target/grid.ndjson
IN=target/grid.ndjson target/pgo/kefir --single-pass --proof-threads=1 --axiom-policy=allow-all-declared-axioms
```

With `--cache-stats` in a separate instrumented build, width 32 at 128 casts had no probes. Width 64 at 128 casts admitted 698,112 pairs across the walks, with a peak of 5,454 entries and zero hits. At width 256 a single cast admitted 118,480 and refused 9,854 admissions. With `--shared`, width 64 at one cast recorded 12 hits and 8,200 admissions. With `--reject` the declared result type is wrong. [Counters and hashes](evidence/structural-builds.json) · [First comparison](evidence/structural-controls.csv)

**Check the regression before keeping the change.** D adds generation stamps to C. The sparse control improved but both the inactive and dense controls slowed down. Below activation, user cycles rose 4.78% [3.76, 5.80] while instructions fell 0.27%. This rules out clearing the table as the explanation for that slowdown. On the dense control instructions rose 1.62% while L2 fills fell 27.58% [23.22, 31.70].

E also handles equal application IDs directly and reads both children of an unequal pair once. On the same three graph widths, C → E retired 13.17%, 22.06% and 10.01% fewer instructions respectively (each 95% interval narrower than 0.001 percentage points). L2 line fills fell 18.18% [16.67, 19.66] on width 64 and 29.93% [28.36, 31.46] on width 256. [Counter measurements](evidence/structural-inline.csv) · [Builds and controls](evidence/structural-inline.json)

A small fixture's inherited RSS can exceed the checker's peak. Exclude inherited RSS from the first two series. Repeat with a small launcher that forks, executes the checker and records peak RSS from `wait4`. One of six initial width-256 timing pairs coincided with building and testing that launcher. Including it gives −9.50% [−16.22, −2.24], excluding it gives −6.76% [−7.74, −5.77]. Use the [independent repeat](evidence/head-validation.csv) below. Each cell compares six C → E pairs with one proof worker.

| Width × casts | System allocator, elapsed | mimalloc, elapsed | System allocator, peak RSS |
| --- | ---: | ---: | ---: |
| 32 × 512 | −7.49% [−8.26, −6.73] | −4.63% [−10.29, +1.39] | +3.16% [−1.33, +7.85] |
| 64 × 512 | −54.34% [−56.26, −52.32] | −20.24% [−22.38, −18.05] | −9.31% [−11.78, −6.78] |
| Same, reject | −54.00% [−55.76, −52.18] | −18.90% [−23.00, −14.58] | −9.48% [−13.29, −5.50] |
| Same, shared | −46.55% [−47.87, −45.21] | −16.48% [−19.97, −12.83] | −7.30% [−10.23, −4.26] |
| 256 × 128 | −8.79% [−11.39, −6.12] | −4.12% [−5.29, −2.92] | −6.08% [−9.73, −2.29] |

None of the five mimalloc RSS intervals excludes zero. A smaller table alone need not reduce resident memory. The launcher also repeated the reduction controls in four A → E pairs. Peak RSS fell 54.94% [54.90, 54.97] on acceptance, 54.95% [54.87, 55.02] on rejection and 87.91% [87.89, 87.92] at the reduction limit. Elapsed changes were −3.40% [−14.81, +9.54], −6.21% [−8.11, −4.26] and −6.94% [−8.40, −5.46] respectively.

**Return to all 278 exports.** [A, B and C](evidence/head-arena.csv) ran in blocks on the Intel host with automatic proof workers, mimalloc and all verdict checks. The four timed blocks gave 150.61 → 152.50 s for A → C, +1.26% [−4.22, +7.05]. A [second series](evidence/structural-arena.csv) rotated A, C and E. Each timed observation checked all 278 exports afresh. Compiler training used only the synthetic generator.

| Build | Four direct elapsed times, s | Mean, s [95% interval] |
| --- | --- | --- |
| A, chunked parent | 148.100, 151.395, 147.800, 148.836 | 149.03 [146.43, 151.63] |
| C, private head collection | 150.529, 147.606, 148.667, 149.261 | 149.02 [147.08, 150.96] |
| E, structural changes | 150.734, 149.163, 149.445, 148.044 | 149.35 [147.59, 151.11] |

In this second series C → E changed elapsed time +0.22% [−1.03, +1.49]. A → E changed it +0.21% [−2.13, +2.61]. Between C and E, two separate counter blocks gave −0.0012% [−0.0018, −0.0005] user instructions, −1.53% [−3.61, +0.60] L2 fills and +0.01% [−17.95, +21.91] system memory reads. The system meters include unrelated traffic. Direct timings include ordinary host variation, including brief diagnostic preparation during block one of the second series. Every arm had 162 accepts, 116 rejects, identical per-export work and a largest managed peak of 8,643,849,656 bytes. These intervals do not establish an Arena speedup or exclude small regressions.

A separate release-mode stress build lowered the trigger to 32 rows and enabled relocation assertions. It preserved the non-accounting results of all 354 differential cases. Ten cases activated collection. Five additional generated controls reached at least 1,118,208 safe points and reclaimed at least 15,270,770 rows. The diagnostic reports at powers of two, hence the lower bounds. The original six native and Wasm controls agreed on verdicts and retained the pre-existing differences in work and peak charges.

**Recheck on another architecture.** Windows x86-64, 24 logical CPUs on Zen 3, Rust 1.95 MSVC, znver3 O3, fat LTO and synthetic PGO. Eight matched C → E single-worker pairs per [structural control](evidence/structural-zen.csv) gave these elapsed changes.

| Width × casts | System allocator, Windows |
| --- | ---: |
| 32 × 512 | −23.04% [−23.75, −22.32] |
| 64 × 512 | −54.51% [−56.20, −52.75] |
| Same, reject | −55.47% [−56.44, −54.48] |
| Same, shared | −45.76% [−47.80, −43.63] |
| 256 × 128 | −18.15% [−18.87, −17.43] |

Use the [original 7,856,803,652-byte Navier–Stokes export](evidence/ns-lifetime.csv) (SHA-256 `26f0c44e978c3069112027a76ac5bf2a9a157829a504e5b0dc62804152481877`) to check whether the local savings matter to another proof. An earlier four-pair A → C comparison gave 37.02 → 37.49 s, +1.27% [−2.17, +4.82]. Four balanced C → E pairs with automatic workers and the standard profile all accepted. Elapsed went from 37.28 to 36.72 s, −1.51% [−3.97, +1.02]. CPU time changed −1.23% [−2.93, +0.50]. The largest private-memory samples changed −0.77% [−2.88, +1.39]. All eight runs charged 26,516,278,848 work and peaked at 17,093,879,631 managed bytes.

**Where were cores idle?** The [poll intervals](evidence/ns-lifetime-timeline.csv) use process CPU deltas. In all eight runs, the last sample before the first interval using more than two CPUs was 14.18–14.98 s after the first poll, with 98.30–99.69% of process read bytes already transferred. The live thread count rose from 5 to 29. The third quarter of samples averaged 21.34–21.54 CPUs, against 12.29–12.67 for the whole check. Ranges here are observed extrema. Transfer counters include buffered reads. They cannot establish time waiting for the disk. Investigate the release of ready work before changing queue order. See the [earlier pipeline experiment](PERFORMANCE-STUDIES.md#use-independent-evidence-and-comparable-intervals) for a separate test of earlier release.

## What survived the first fix on GRH?

The [terminal serial report](evidence/grh-row-pressure.json) gave a precise location. After 6,410.762 s the chunked parent declined for storage at declaration 533,001, `GlobalTheory.ArcQ.isArcFr_eq_of_overBase`. Its reported peak was 73,752,943,203 bytes. This single run included the speculative work and retry. The report covers the retry's accounting. Keep it separate from the historical refusal at declaration 829,257. The [parallel proof study](PERFORMANCE-PARALLEL.md) isolates this declaration and measures the work inside and after its worker team.

Look up the last explicit expression before the reported input position in the original index. Its zero-based ID is 298,136,351. At entry to the last growth the length was 4,293,918,720. That leaves **at least 3,995,782,368 generated rows**, or 59.54 GiB at 16 bytes each, even before filling that chunk. The bound alone cannot distinguish reachable rows from garbage.

**Does collecting long reductions change the outcome?** The [full Windows run of C](evidence/grh-row-pressure.json) reached the same declaration, record 302,853,695 and peak of 73,752,943,203 managed bytes and declined for storage. One unpaired run per image cannot measure the change in speed. It does give a second direct observation of the failure location.

**Reproduce the location.** On Windows, follow the theorem's dependency closure and reindex it with all bodies and proofs preserved. The result contains 89,847 declaration records and 19,143,381 explicit expressions in 1,069,088,596 bytes. As a negative control replace only the final theorem's proof ID with its type ID. Keep both proofs on the same host. Use one worker, a diagnostic 1.5 GiB managed limit and a 2 GiB process job. The instrumented Windows GNU builds record stack offsets at 16 MiB capacity boundaries. Their wall times include diagnostic overhead and concurrent background work.

A and E both rejected the altered proof at the final theorem. On the intact input both declined for storage there with capacity for 87,031,808 rows. E held 67,888,427 more rows than the declaration watermark at rollback. In all 64 final-declaration growth stacks the ordinary inference driver was active. 52 included head advancement and 48 included cached reduction. These counts overlap and sample allocations, so they do not estimate CPU shares. E recorded **no private head collection**. Many short requests can retain more than one long reduction.

**Which boundary owns the garbage?** In [the bounded comparison](evidence/grh-comparison.json), F began each interval at a comparison request. The driver accumulated rows across *different* requests and the interval never got long enough to collect. G began at the outer driver instead. During the final declaration it reclaimed 1,402,142,357 rows in 1,337 collections, with at most 432,796 surviving suffix rows immediately after any of them. This counts reused slots many times. The input still declined. On a [Linux repeat with the reduction-limit control](evidence/outer-validation.csv), four system-allocator pairs comparing E with G (column F in this early comparison) reduced peak RSS 26.26% [26.21, 26.31] at an elapsed change of +1.78% [−2.67, +6.44].

T combines G's term collection with the smaller stack described below. The same number of rows died and the last collection left 432,212, but generated universe levels had grown alongside them. The next **768 MiB** reservation for the level array would have taken the live charge from 1,024,492,811 to 1,829,799,179 bytes, beyond the 1,610,612,736-byte cap. The failed reservation is absent from the peak. Counting expression rows alone would miss the cause of this second refusal.

**Follow only handles that can survive.** A [driver](../../src/decode/primitive_decode/ordinary_session/inference/driver/region.rs) owns the generated rows between entry and return. Collect between comparison steps with no child result in flight. The active chain may contain a waiting inference parent and comparisons. Defer across normalization, arithmetic, observation and rollback. Evict caches whose keys or results can refer to moving IDs. Walk pending types and requests, frames, environments, comparison state, diagnostics and every local created in this interval, including inactive locals. A surviving binding or memo key can be as important as the current term.

After a successful pass, allocate at least the greatest of one chunk, the root count bound and the surviving interval before another. This amortizes the cost of repeated tracing even if there are many roots for few survivors. Charge the scan to the work limit and reserve scratch through the managed budget. Skip if there is insufficient headroom for the bitmap. A work-limit failure during tracing releases scratch before that DAG’s rows move.

The level pass has its own growth threshold. Trace from surviving sorts, constant argument lists and saved domain levels in the inference frames. Apply the same ordered [bitmap and rank calculation](../../src/syntax/compact.rs) in both level numbering regimes. Slide each live constant's argument list toward the front. Preserve distinct identities even for equal level expressions. Expression IDs, level IDs and rows retain their original widths. The collector never moves original input or recycles free-variable IDs. Inactive locals, let payloads and literal bytes can still grow.

**Cut the cost of one binding before tracing it.** The old persistent environment copied a 12-byte root and one to seven 128-byte blocks for every extension. H uses [Myers' random-access stack](https://publications.mpi-cbg.de/Myers_1983_6328.pdf#page=1). Each [16-byte node](../../src/check/delayed/environment.rs) holds a binding, parent, skip link and depth. Equal leading spans of length 2ᵏ − 1 combine with the new binding. Extension takes constant time, lookup takes logarithmic time and both branches of an old environment remain valid. Test dense lookups around skip boundaries, branching, the full binding payload and failure cleanup.

The [cast generator](cast_controls.py) repeats substitution and comparison in one inference. Set depth and count independently to vary the work per request and the number of requests. Add `--reject` to change only the target type.

```sh
python3 scripts/bench/cast_controls.py 512 4096 target/casts.ndjson
IN=target/casts.ndjson target/pgo/kefir --single-pass --proof-threads=1 --axiom-policy=allow-all-declared-axioms
```

**Does forgetting the last few bindings suffice?** I retains every environment binding as a term root. On 4,096 casts at depth 512, it used 54.66% less peak RSS [54.34, 54.97] than E, but took 6.49% longer [4.98, 8.01] than H. P removed the suffix after the newest referenced binding and screened immutable local handles. Relative to I it saved 0.724% of user instructions (interval width below 0.001 percentage points), changed L2 fills +0.25% [−1.27, +1.81] and charged exactly the same work and managed peak. An old branch can be dead even when a newer binding survives. [Initial comparison](evidence/initial-stack-controls.csv) · [Suffix experiment](evidence/trim-controls.csv)

J marks the actual parent chains, starting at every environment held in a frame or diagnostic view. A skip target is always an ancestor, so the parent edge alone suffices. Rewrite both links, then visit the surviving binding slots as term roots. This uses the same mark words and rank calculation as universe levels. On the same control, J versus I changed instructions −3.592% (interval width below 0.001 points), L2 fills −40.28% [−44.45, −35.79] and elapsed time −6.28% [−9.94, −2.47]. Their managed peaks remained identical. The benefit appeared in the cost of tracing.

**Compare with the previous measured build.** [These matched blocks](evidence/stack-controls.csv) used the Linux system allocator and one proof worker. Each block included E, H and J. Four-way blocks included I. The [build inventory](evidence/stack-builds.json) identifies the images, generated inputs and stress builds.

| Control | Direct blocks | E → J peak RSS, MiB | RSS change | E → J elapsed change |
| --- | ---: | ---: | ---: | ---: |
| 512 × 256 | 6 | 45.79 → 28.32 | −38.16% [−38.25, −38.06] | −6.13% [−13.41, +1.76] |
| 512 × 2,048 | 4 | 264.04 → 121.95 | −53.81% [−54.38, −53.24] | −2.62% [−7.08, +2.06] |
| Same, reject | 4 | 263.48 → 122.47 | −53.52% [−54.75, −52.26] | −6.37% [−13.49, +1.35] |
| 512 × 4,096 | 4 | 513.73 → 233.14 | −54.62% [−54.90, −54.34] | −6.12% [−8.35, −3.83] |
| Head, accept | 4 | 63.77 → 59.68 | −6.41% [−6.65, −6.17] | −1.85% [−6.40, +2.92] |
| Head, reject | 4 | 63.84 → 59.71 | −6.47% [−6.60, −6.34] | −0.62% [−5.74, +4.79] |
| Reduction limit | 4 | 122.39 → 90.08 | −26.40% [−26.91, −25.88] | +1.21% [+0.29, +2.14] |

**Repeat the adverse result.** The [confirmation](evidence/cumulative-controls.csv) added four timed blocks with A, E, I and J and separate counter runs. E → J elapsed changed +2.14% [−1.67, +6.10] at the reduction limit. Pooling the two series gives **+1.68% [+0.26, +3.11]** elapsed and **−26.30% [−26.50, −26.10]** peak RSS. The measured loss is specific to this path and baseline. Two counter blocks gave +0.762% instructions (interval width below 0.001 points) and +7.18% [+3.55, +10.93] L2 fills. The final check still declined at the same declaration and reduction limit. On the long cast control, pooling the two series gave −5.86% [−6.68, −5.04] elapsed and −54.75% [−54.94, −54.56] peak RSS.

**What changed across the whole series?** The same confirmation measured A and J directly, removing the need to multiply results across days or build pairs. Each instruction interval was narrower than 0.001 percentage points.

| A → J | Peak RSS, MiB | RSS change | User instructions | Elapsed, s | Elapsed change |
| --- | ---: | ---: | ---: | ---: | ---: |
| 512 × 4,096 | 512.97 → 232.02 | −54.77% [−54.81, −54.73] | −6.019% | 1.347 → 1.210 | −10.16% [−11.33, −8.97] |
| Reduction limit | 1,009.16 → 90.07 | −91.07% [−91.09, −91.06] | −3.778% | 12.830 → 12.277 | −4.32% [−8.48, +0.03] |

At a forced 32-row threshold with relocation assertions enabled, J preserved all 354 differential outcomes. Of these, 55 reached comparison collection. Five additional generated controls reached at least 160 such collections and reclaimed at least 26,133 rows in total. Native and Wasm agreed on the same six controls, retaining the existing accounting differences. Unit tests exercise disjoint level ranges, shared and abandoned environments, prefix invalidation, slot reuse, full scratch budgets and work exhaustion during marking.

## Did the savings transfer to Windows?

Keep the MSVC build settings, run the [same four generated workloads](evidence/stack-zen.csv) on Zen 3 with one proof worker, and repeat eight paired blocks on each input. The two images are E and J. The diagnostic builds used for the GRH closure have different instrumentation. The pairs below use the standard profile.

| Depth 512 | Managed peak E → J, bytes | Elapsed E → J, s | Elapsed change |
| --- | ---: | ---: | ---: |
| 256 casts | 74,766,210 → 42,260,354 | 0.0791 → 0.0703 | −11.09% [−12.39, −9.77] |
| 2,048 casts | 543,563,522 → 208,019,202 | 0.5566 → 0.4930 | −11.44% [−13.09, −9.76] |
| Same, reject | 543,563,522 → 208,019,202 | 0.5544 → 0.4908 | −11.47% [−12.88, −10.05] |
| 4,096 casts | 1,069,227,778 → 398,139,138 | 1.0975 → 0.9630 | −12.25% [−13.39, −11.10] |

**Repeat on the original proof.** On [Navier–Stokes with all 24 workers available](evidence/ns-collection.csv), four more E → J pairs all accepted. Elapsed changed from 37.006 to 36.786 s, −0.60% [−3.46, +2.36]. CPU changed −0.28% [−2.69, +2.19] and the largest private-memory sample changed −0.33% [−4.18, +3.68]. The managed peak stayed at 17,093,879,631 bytes. Work fell from 26,516,278,848 to 26,496,521,693. These four pairs cannot establish a speedup or rule out a small slowdown.

J used 12.71 CPUs on average. In the [poll intervals](evidence/ns-collection-timeline.csv), the first quarter of samples averaged 0.99–1.00 CPUs, the third quarter 21.60–21.72. Each run spent 14.46–15.29 s in intervals below two CPUs. These are observed ranges over four runs. The memory change leaves the initial period of low utilization in place.

## Did the declaration fit?

On the [same Windows closure](evidence/grh-comparison.json), both I and J reached the 100-minute diagnostic deadline without a verdict on the intact proof. Both rejected the altered proof at declaration 89,847. The following counts cover only completed collections in the final declaration before the deadline.

| Build | Collections | Cumulative term rows reclaimed | Most suffix rows left after a pass | Highest managed peak observed, bytes |
| --- | ---: | ---: | ---: | ---: |
| I, retain binding history | 7,225 | 17,882,986,088 | 5,530,712 | 1,117,661,099 |
| J, trace binding parents | 7,407 | 18,930,117,862 | 5,845,372 | 1,117,661,099 |

In J, the first completed collections past **2³¹, 2³², 2³³ and 2³⁴** cumulative removals left **688,194, 1,251,461, 2,431,368 and 5,156,972** suffix rows respectively. The level count fell across 88 pairs of consecutive samples. The last sample still had 3,769,990 local entries. Dead intermediate terms explain considerable storage pressure. The growing live set leaves the eventual requirement open.

The same physical slot can contribute to many removals. Neither build needed a wider ID to process this much cumulative work. Both traces are partial and ran alongside other jobs. These counts cannot establish final acceptance, whole-proof memory requirements or a relative execution speed.

## How much did Arena change?

Run the [three measured binaries](evidence/stack-builds.json) on all 278 original exports with automatic workers and the same mimalloc policy. The [first four direct blocks](evidence/stack-arena.csv) included a 176-second run. Keep that observation, [repeat four blocks](evidence/stack-repeat.csv), and measure other host activity. Each block ran all three configurations, with the order varied. Estimates for other processes, from aggregate busy CPU time less measured child CPU time, ranged from 0.16 to 0.61 logical CPUs on the repeat. This estimate includes the harness and accounting differences.

| Elapsed time | First four | Second four | All eight |
| --- | ---: | ---: | ---: |
| E → H | +5.90% [−7.76, +21.60] | −0.58% [−2.78, +1.66] | +2.61% [−2.96, +8.50] |
| H → J | −1.84% [−16.93, +15.98] | +0.88% [−1.22, +3.03] | −0.49% [−6.20, +5.57] |
| E → J | +3.95% [−1.30, +9.48] | +0.30% [−3.76, +4.52] | +2.11% [−0.70, +4.99] |

The eight direct runs per image gave 151.07 [147.39, 154.75] s for E, 155.17 [147.69, 162.65] s for H and 154.29 [149.39, 159.20] s for J. Each run matched 162 accepts and 116 rejects. H changed work on 78 exports. J matched H's work on every export. Per-export managed peaks were unchanged across these three versions. The largest was 8,643,849,656 bytes.

**Could a slowdown be hiding in the noise?** E → J child CPU time rose **1.39% [+0.53, +2.26]**. H → J alone gave +0.30% [−1.35, +1.98]. In two separate counter blocks E → J changed retired user instructions by +0.00125% [−0.00026, +0.00277], L2 fills by +4.09% [−4.78, +13.78] and system-wide memory reads by +0.51% [−13.65, +16.99]. The small instruction delta gives little support to extra tracing work as the explanation. CPU seconds per instruction can also rise with lower frequency, contention or code layout changes.

**Separate cycles and frequency.** Run [four further blocks](evidence/stack-frequency.csv) using A, E and J. Count user cycles and reference cycles in the same run. Their ratio estimates relative clock rate while the task ran in user mode. The counters require a perf wrapper for each file, so compare these timings only within these blocks.

| Measurement | A → J | E → J |
| --- | ---: | ---: |
| Elapsed | −0.53% [−3.10, +2.11] | −1.46% [−4.94, +2.14] |
| CPU seconds | −0.12% [−2.33, +2.14] | −0.24% [−2.87, +2.45] |
| User cycles | +0.61% [−0.38, +1.61] | +0.80% [+0.05, +1.56] |
| User reference cycles | −0.27% [−2.48, +1.99] | −0.22% [−2.48, +2.08] |
| Cycles / reference cycles | +0.88% [−2.23, +4.10] | +1.03% [−1.87, +4.01] |
| L2 fills | +2.70% [+2.44, +2.96] | +3.41% [+2.92, +3.91] |
| System-wide memory reads | +0.06% [−1.78, +1.93] | −0.65% [−2.77, +1.52] |

The earlier increase in CPU seconds did not repeat here. The estimates leave room for frequency changes in either direction. More L2 fills did reproduce for these images. E → J also used slightly more cycles. These measurements cannot attribute the difference to any one piece of code or establish a whole-suite memory-bandwidth increase.

J used 1,122.65 [1,110.37, 1,134.93] CPU seconds and averaged 7.28 [7.12, 7.44] of eight logical CPUs in the direct runs. At unchanged CPU demand, perfect scheduling alone would still need about 140 seconds. To finish in 60 seconds on this machine requires at most 480 CPU seconds, a cut of about 57% even with no idle time.

## Must every local variable keep its type alive?

J recorded 8,818,260,082 local entries in total across the 7,407 [collection events](evidence/grh-comparison.json). Its mark pass visited the entire history after the driver started. Its rewrite pass did this again. The [context depth limit](../../src/resource/profile.rs) bounds the number of active entries at any event. Summing the smaller of that limit and each event's local count gives **at most 474,393,989 active entries** per walk. At least 94.62% of the visits were to inactive entries. This bound concerns root visits. It cannot count unique dead terms, since other roots may still refer to them.

[Go's stack scanner](https://go.dev/src/runtime/mgcstack.go#L34) distinguishes a remaining stack allocation from pointers that still need tracing. Here the proof checker already stores the necessary liveness information. Each [local ID](../../src/syntax/local_context.rs) is issued once. Production lookup requires an active bit and leaving a binder clears that bit permanently. The active stack has strictly increasing IDs, so K can walk backward to the first ID below the driver's starting watermark. A context entry keeps its original ID and position. Only reachable expression handles move. Diagnostic snapshots may omit inactive entries from this interval after collection. The availability check runs before reading a payload whose slots might have been reused.

**Vary history independently of active depth.** Fix the type at 32 pairs of binders. Each pair binds an element and a value whose type depends on that element. At the end of the type, compare a constant with an identity application that reduces to the same constant. [Increase the number of casts](binding_controls.py) in a single inference. Use `--reject` to change only the claimed result. Include a small case below activation, the previous long cast control and the reduction-limit case.

```sh
python3 scripts/bench/binding_controls.py 32 32768 target/bindings.ndjson
IN=target/bindings.ndjson target/pgo/kefir --single-pass --proof-threads=1 --axiom-policy=allow-all-declared-axioms
```

The [Linux control measurements](evidence/active-controls.csv) compare J → K with one proof worker, system allocation and the small launcher. Each row has four direct pairs and four counter pairs. Each instruction interval was narrower than 0.001 percentage points. [Build and input checks](evidence/active-builds.json)

| Case | Peak RSS, MiB | RSS change | Instructions | Elapsed, s | Elapsed change |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2,048 casts | 26.73 → 26.42 | −1.15% [−4.11, +1.90] | <0.001% | 0.157 → 0.156 | −0.80% [−1.20, −0.40] |
| 16,384 casts | 104.42 → 67.15 | −35.70% [−36.92, −34.46] | −4.136% | 1.363 → 1.299 | −4.66% [−11.27, +2.45] |
| 16,384 casts, reject | 105.57 → 67.14 | −36.41% [−37.32, −35.48] | −4.128% | 1.285 → 1.216 | −5.38% [−8.23, −2.44] |
| 32,768 casts | 205.32 → 100.24 | −51.18% [−51.56, −50.79] | −4.067% | 2.565 → 2.490 | −3.03% [−12.11, +7.00] |
| 512 × 4,096 substitutions | 233.11 → 233.16 | +0.02% [−0.04, +0.08] | −0.269% | 1.236 → 1.239 | +0.24% [−3.14, +3.74] |
| Reduction limit | 90.32 → 89.99 | −0.37% [−1.50, +0.78] | −0.389% | 12.373 → 12.389 | +0.13% [−2.05, +2.36] |

On the longest dependent case the managed peak fell from 352,395,522 to 252,256,514 bytes. L2 fills fell 50.40% [47.67, 52.99] and dirty L2 evictions fell 62.17% [58.89, 65.19]. The two 16,384-cast cases had identical peak charges within each build. On the independent 512 × 4,096 substitution control, retiring inactive local payloads barely changed RSS. The lifetime of the generated type matters.

**Measure the complete change directly.** [Four additional direct A → K pairs and two counter pairs](evidence/active-cumulative.csv) use the same conditions. The instruction intervals again have width below 0.001 percentage points.

| Case | Peak RSS, MiB | RSS change | Instructions | Elapsed, s | Elapsed change |
| --- | ---: | ---: | ---: | ---: | ---: |
| 32,768 casts | 687.80 → 100.58 | −85.38% [−85.50, −85.25] | −3.102% | 2.586 → 2.482 | −4.07% [−6.46, −1.62] |
| 512 × 4,096 substitutions | 513.49 → 233.51 | −54.52% [−54.83, −54.22] | −6.271% | 1.388 → 1.238 | −10.87% [−13.23, −8.44] |
| Reduction limit | 1,008.83 → 89.99 | −91.08% [−91.10, −91.06] | −4.153% | 12.852 → 12.213 | −4.98% [−5.73, −4.22] |

**Repeat on Zen 3.** Across [eight Windows pairs for each dependent input](evidence/active-zen.csv), every work count, managed peak and input hash matched Linux. At 2,048 casts elapsed changed −0.63% [−2.83, +1.63]. At 16,384 casts it changed −2.37% [−4.49, −0.21] for acceptance and −3.03% [−4.24, −1.79] for rejection. At 32,768 casts it changed −2.43% [−4.76, −0.04].

On the [full Navier–Stokes export](evidence/ns-active.csv), all eight checks accepted. Four paired J → K runs changed elapsed time from 37.159 to 36.767 s, −1.05% [−2.81, +0.73]. CPU seconds changed −0.40% [−2.19, +1.42]. Work remained 26,496,521,693 and managed peak remained 17,093,879,631 bytes. K averaged 12.73 CPUs over the four checks. The [per-run intervals](evidence/ns-active-timeline.csv) show 14.21–14.50 s below two CPUs and third-quarter means of 21.60–21.73. The timing alone cannot identify what limited concurrency early on.

**Check the full suite again.** [Four direct blocks and two counter blocks](evidence/active-arena.csv) used A, J and K in all six orders. Every run matched all 162 accepts and 116 rejects. With automatic workers and mimalloc, J → K went from 151.851 to 148.643 s, −2.12% [−4.18, −0.01]. Child CPU changed −0.93% [−2.44, +0.60], retired instructions −0.0006% [−0.0012, +0.0000], L2 fills −3.00% [−9.40, +3.86] and system memory reads +0.24% [−1.77, +2.29]. All work and peak charges matched the parent. The elapsed interval only just excludes zero and the counter runs gave −0.004% [−1.16, +1.17] elapsed. It would be risky to project the direct timing difference onto other inputs.

Against A in the same blocks, K changed elapsed by −2.25% [−9.60, +5.69], CPU by −1.22% [−4.44, +2.11], instructions by −0.0029% [−0.0045, −0.0013] and L2 fills by +0.07% [−6.06, +6.60]. Peak charges matched on all 278 inputs. Work changed on 78. K took 148.64 [145.87, 151.42] s across the four direct runs. [Binary and evidence identities](evidence/active-builds.json)

K passed 354 differential checks, 310 policy comparisons and six CLI checks. At a 32-row diagnostic threshold with relocation assertions it preserved all 354 outcomes. 55 of the cases collected across comparisons. Native and Wasm still agreed on six control verdicts. The local-context test covers both sides of the watermark, gaps in the active IDs and the diagnostic availability filter.

## Which facts have to fit in a sequence cache entry?

For a neutral application with two to eight arguments the [sequence index](../../src/check/environment/kernel/values.rs) stores one candidate value ID. Recheck the head, universe instance, predecessor and every argument in the actual cell array. A collision can increase comparisons. The fingerprint alone can never establish a match.

Keep the value ID at 32 bits. Pack the seven possible lengths in three bits and use eight bits for the nonzero epoch. That leaves 21 bits for the fingerprint. Even the largest table uses only 19 bucket bits after folding in the top length bit. The length fixes the extent of the contiguous producer run. The epoch prevents a different graph from supplying even a candidate ID. Clear the entire retained buffer before reusing epoch one. Other caches keep full keys and 32-bit epochs.

**Compare the generated loads.** The first eight-byte entry (T1) kept a separate epoch byte. T2 asked for a comparison of the four bytes as a unit. Its generated x86-64 code still used several loads. T3 stores the comparison word as a single `NonZeroU32`, allowing one 32-bit load and comparison. This changes the 12-byte entry to eight bytes in the [charged layout](../../src/check/environment/kernel.rs) too.

[Four counter pairs per comparison](evidence/sequence-stamps.csv) on Init and Std used automatic workers. Compare each trial to its own baseline. T1, T2 and T3 start from J. L uses the single-word implementation on top of K with additional epoch tests.

| Comparison | Init instructions | Std instructions | Init L2 fills | Std L2 fills |
| --- | ---: | ---: | ---: | ---: |
| J → T1 | +0.053% [0.052, 0.054] | +0.079% [0.074, 0.084] | −5.11% [−6.33, −3.87] | −4.08% [−4.95, −3.20] |
| J → T2 | +0.044% [0.042, 0.047] | +0.083% [0.080, 0.086] | −5.01% [−5.45, −4.56] | −4.43% [−5.23, −3.61] |
| J → T3 | −0.038% [−0.044, −0.031] | −0.035% [−0.041, −0.030] | −2.41% [−3.13, −1.68] | −3.04% [−3.85, −2.23] |
| K → L | −0.035% [−0.040, −0.030] | −0.034% [−0.040, −0.029] | −0.21% [−1.37, +0.97] | +0.24% [−1.04, +1.52] |

On K → L both inputs used **16 MiB less managed capacity at peak**. The L2 reduction seen against J did not persist against K. The four counter pairs give elapsed changes of +2.27% [−8.02, +13.71] for Init and +0.35% [−0.66, +1.36] for Std. Count the storage gain separately from the unresolved timing effect.

**Why did Mathlib use more?** Of all 278 exports, 51 managed peaks fell and one rose. Five exports changed their work charge. The [graph retention rule](../../src/check/environment/kernel/retention.rs) considers both total footprint and the size of each construction index it can drop. Smaller entries can change either decision.

On those five inputs [keep the smaller layout and restore the old size for those decisions alone](evidence/sequence-retention.csv). Count 12 bytes per sequence bucket in the quota test and in the list of reclaimable indexes. Charge the actual eight bytes everywhere. Use automatic proof workers and the same allocator. This diagnostic build used native O2 without PGO. Compare only the integer charges. Two runs gave identical results and recovered K's work charge on every input.

| Mathlib | Managed peak, bytes | Work charged |
| --- | ---: | ---: |
| K, 12 bytes | 8,643,849,656 | 22,565,975,141 |
| 8 bytes with the old retention calculation | 8,639,241,988 | 22,565,975,141 |
| L, 8 bytes | 8,648,423,857 | 22,559,128,044 |

Holding the old decision rule fixed saved 4,607,668 bytes. Using the new size in the rule added 9,181,869 bytes, leaving a net increase of **4,574,201 bytes**. The change in work also followed the rule. On CSLib both steps reduced the peak. As in the [spine storage experiment](PERFORMANCE-STUDIES.md#how-can-a-smaller-record-raise-the-peak), these are portable capacity charges. Summed worker peaks can occur at different times.

**Check the full suite.** All 12 [full Arena runs](evidence/sequence-stamps.csv) reproduced 162 accepts and 116 rejects. In two counter pairs K → L retired 0.0814% fewer instructions [0.0736, 0.0892]. User cycles changed −0.11% [−1.63, +1.42], L2 fills −0.07% [−4.68, +4.75] and system memory reads +1.01% [−11.58, +15.38]. Four timing pairs gave arithmetic means of 157.83 and 158.14 s. The paired log change was −0.24% [−18.72, +22.45]. These noisy times cannot establish either speedup or equivalence. The memory and count effects justified carrying the change into the next comparison.

L passed 45 default and 48 all-feature tests, 354 differential checks, 310 policy comparisons, six command-line cases and six native versus Wasm controls. All differential outcomes matched with collection forced at 32 rows. The compiled test for epoch separation later received an initializer-only cleanup.

## Does retiring a local type retire its record?

K stops tracing a type once its binder leaves the scope. It still appends a 16-byte local record and a membership bit for each new identity. In the [partial trace of J on the original GRH input](evidence/grh-local-history.json), the 256th comparison collection reported 21,707,066 local entries since driver start. The depth limit allows at most 65,536 of them to be active. Storing those entries alone takes at least 331 MiB of payload, even if none of the inactive records keeps a term alive. The depth limit would allow **1 MiB** of active local records.

**Keep identities monotone and recycle the storage.** M separates the count of IDs issued from the number of records in [the local context](../../src/syntax/local_context.rs). It preserves the same diagnostic history as K. Below the first retired ID, a record still occupies its original slot. Use its two spare bytes for the zero-based depth at entry. The ID must still match the active stack at that depth. This removes the membership bitmap.

On collection, slide the active suffix down in ID order. An enclosing driver can later move the boundary earlier. In either case, destinations never pass unread rows. Above the boundary, a pop removes the record. Later bindings can reuse the row but always get a new ID. Look up a packed ID by binary search among at most 65,536 ordered active IDs and count back the same distance from the end of the row vector. A rollback with no remaining live suffix can simply truncate. The ledger pays for both vectors, growth and the possible slide. Capacity allocated before the first retirement can remain until the context is dropped. Neither this change nor expression collection removes the 32-bit limit on identities.

[Four direct and four counter pairs per control](evidence/local-slots.csv) compare L → M with one worker and the system allocator. Instruction intervals are narrower than 0.001 percentage points.

| Control | Peak RSS, MiB | RSS change | Instructions | Elapsed, s | Elapsed change |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2,048 casts | 26.94 → 26.54 | −1.41% [−7.30, +4.85] | −0.220% | 0.147 → 0.147 | −0.10% [−0.67, +0.47] |
| 16,384 casts | 66.95 → 40.19 | −39.97% [−41.64, −38.26] | −0.032% | 1.193 → 1.198 | +0.37% [−1.32, +2.10] |
| 16,384 casts, reject | 67.31 → 40.47 | −39.88% [−40.48, −39.26] | −0.080% | 1.197 → 1.203 | +0.53% [−1.65, +2.76] |
| 32,768 casts | 100.48 → 40.83 | −59.38% [−61.00, −57.69] | +0.018% | 2.375 → 2.375 | +0.03% [−1.34, +1.41] |
| 512 × 4,096 substitutions | 232.19 → 232.45 | +0.11% [−0.57, +0.80] | +0.015% | 1.235 → 1.239 | +0.31% [−3.66, +4.46] |

At 32,768 casts, managed peak fell from 252,256,514 to 59,843,426 bytes and L2 fills fell 13.55% [9.29, 17.62]. The work charge fell from 463,870,622 to 336,993,071 while retired instructions rose slightly. A smaller reservation can avoid a large charge for copying capacity. That change in accounting need not represent a proportional change in CPU work.

**Check the cumulative effect against A.** A [fresh comparison of A and M](evidence/local-slots-cumulative.csv) used four direct and two counter pairs per control. The point estimates below use the same paired log ratios. Instruction intervals are narrower than 0.001 percentage points. These controls run on one worker, so their elapsed intervals do not predict utilization or throughput across files.

| Control | Peak RSS, MiB | RSS change | Instructions | Elapsed change |
| --- | ---: | ---: | ---: | ---: |
| 32,768 casts | 687.78 → 41.68 | −93.94% [−94.12, −93.76] | −3.084% | +1.38% [−6.71, +10.17] |
| 16,384 casts, reject | 347.19 → 40.64 | −88.30% [−88.84, −87.73] | −3.294% | −4.47% [−17.02, +9.99] |
| 512 × 4,096 substitutions | 513.50 → 231.94 | −54.83% [−55.00, −54.66] | −6.257% | −8.46% [−13.90, −2.68] |

The largest memory improvement came from the longest binding history. That case cannot establish a speedup. The elapsed interval excludes zero only on the substitution control.

M passed 47 default and 50 all-feature Rust tests, 354 differential cases, 310 policy comparisons and six command-line checks. The 32-row relocation variant matched all 354 outcomes and triggered collection across comparisons on 55 inputs. Six verdicts agreed between native and Wasm. The tests include an inner collection followed by an earlier outer mark, a stale ID after row reuse and a full stack after more than 65,536 IDs had retired.

## Which values can own an unfolding result?

Each graph value had a 20-byte payload and a 12-byte cache for a delta-free head, a full weak head and a delta reduction. Closures set the payload width. A constant needs three words for semantic data and is the only variant for which [unfolding](../../src/check/environment/kernel/defeq/delta.rs) stores a delta result. Put that optional result in the unused fourth word of the constant. Keep the other two caches in [eight bytes per value](../../src/check/environment/kernel.rs). That saves one eighth of these two arrays together. A newly constructed constant always starts with an empty cache. Reacquire the row by value ID after evaluation can grow the graph. Exclude the result from interning and equality.

**Measure on two parents.** X applies the layout to L. N uses a common constant constructor on top of M. [Four full-worker counter pairs on each input](evidence/payload-counters.csv) gave the same peak savings on both parents. Values below are per-input managed peaks, summing worker charges.

| Comparison | Input | Managed peak, bytes | Instructions | Elapsed |
| --- | --- | ---: | ---: | ---: |
| L → X | Init | 2,556,148,720 → 2,489,039,856 | +0.059% [+0.053, +0.065] | +1.50% [−0.29, +3.31] |
| M → N | Init | 2,556,148,720 → 2,489,039,856 | +0.056% [+0.051, +0.060] | +7.35% [−1.62, +17.13] |
| L → X | Std | 3,861,545,814 → 3,777,229,566 | −0.075% [−0.079, −0.071] | −0.19% [−1.50, +1.14] |
| M → N | Std | 3,861,545,814 → 3,777,229,566 | −0.073% [−0.075, −0.071] | +2.50% [−7.17, +13.18] |

The opposite directions for instructions repeat on both parents. On Init the two layouts charged identical work. On Std, changing the layout lowered the work charge by 764,058 units on each parent. Timing is inconclusive on both inputs.

**Why did three managed peaks rise?** Repeat the [retention control](evidence/payload-retention.csv) on the six exports whose work charge changed. Keep N's storage and charge actual bytes. In the graph quota comparison alone, add four bytes per logical metadata slot to restore M's decision. Two native O2 runs without PGO matched M's work charge exactly on all six inputs. Both runs produced identical peak charges. Columns are differences in MiB, rounded independently.

| Input | Layout at fixed decision | Changing the decision | Net M → N |
| --- | ---: | ---: | ---: |
| Mathlib | −128.00 | +122.24 | −5.76 |
| CSLib | −128.00 | +235.33 | +107.33 |
| Arena Euler | −127.14 | +97.46 | −29.68 |
| Cedar | −128.00 | +199.13 | +71.13 |
| con-leche | −120.00 | +138.36 | +18.36 |
| Std | −96.00 | +15.59 | −80.41 |

A previously oversized graph can stay available to a later declaration. The decision can also change which indexes survive. This explains why measuring the allocation alone overstates the savings. On CSLib the changed decisions cut work by 8,157,277 units and more than offset the space saving. All six work charges decreased. Charging the retired representation in production would make the quota depend on an obsolete layout.

## What happened across all 278 checks?

[Full runs](evidence/payload-arena.csv) used two three-way counter blocks and four separate timing blocks. Every ordering occurred once. Every run returned 162 accepts and 116 rejects. The [image and control identities](evidence/payload-builds.json) and [managed charge changes](evidence/payload-charges.csv) allow the comparisons to be checked independently.

| Quantity | L | M | N | L → M | M → N |
| --- | ---: | ---: | ---: | ---: | ---: |
| Elapsed, s | 152.20 | 155.00 | 157.04 | +1.80% [-3.24,+7.11] | +1.06% [-9.66,+13.06] |
| Child CPU, s | 1111.39 | 1120.37 | 1123.41 | +0.81% [-0.97,+2.62] | +0.21% [-4.71,+5.39] |
| Instructions, T | 1.658097 | 1.658068 | 1.655675 | -0.0017% [-0.0099,+0.0065] | -0.1443% [-0.1464,-0.1423] |
| Cycles, T | 2.3830 | 2.3859 | 2.3758 | +0.12% [-7.93,+8.87] | -0.43% [-6.78,+6.35] |
| L2 fills, billion | 62.826 | 62.722 | 61.914 | -0.17% [-7.48,+7.72] | -1.29% [-3.94,+1.44] |
| Host reads, GiB | 1787.1 | 1827.3 | 1677.8 | +2.06% [-63.94,+188.80] | -8.19% [-9.51,-6.85] |
| Host writes, GiB | 533.7 | 558.1 | 497.1 | +4.03% [-76.40,+358.53] | -10.69% [-41.20,+35.64] |
| Sampled peak RSS, GiB | 13.583 | 13.689 | 13.702 | +0.77% [-5.13,+7.04] | +0.11% [-2.09,+2.35] |
| Median RSS, GiB | 9.300 | 9.256 | 9.165 | -0.48% [-3.13,+2.24] | -1.00% [-5.27,+3.47] |
| Mathlib high water, GiB | 8.881 | 8.974 | 8.815 | +1.03% [-7.24,+10.02] | -1.75% [-6.54,+3.30] |
| CSLib high water, GiB | 6.852 | 6.794 | 6.851 | -0.85% [-2.20,+0.52] | +0.82% [-4.24,+6.15] |

The absolute columns are arithmetic means. Percentage intervals use paired log ratios. Time, CPU and [resident sizes](evidence/payload-rss.csv) use the four direct blocks. For each run, sum live checker RSS every 100 ms, then take the maximum and median over time. Shared pages may count more than once. The longest sampling gap was 119 ms. The sampler used 25.5 CPU seconds across 1857.0 wall seconds. The per-file columns use the largest observed Linux VmHWM before exit. Short processes or a final spike can escape observation. Counter blocks measure user-space instructions, cycles and L2 fills. Controller traffic covers the whole machine.

M lowered 2 peak charges and raised 0. N lowered 50 and raised 3. These counts are deterministic for the repeated inputs. They include the retention effect measured above. Neither timing comparison establishes a speedup. Both M and N passed 47 default and 50 all-feature Rust tests, 354 differential cases, 310 policy checks, six CLI boundaries and six native versus Wasm comparisons.

## Where does Arena still spend time?

Use [an independent run of J](evidence/stack-cycles.json). The harness checked all 278 results again and sampled user-mode cycles at 173 Hz in the driver and its children. The perf report counted 195,277 samples and reported none lost. Sum sampled periods, then divide the interval from the first sample to the last into [ten equal windows](evidence/stack-cycles.csv). The ranges describe different phases of this one run. They are not confidence intervals.

| Leaf symbol | Share of sampled periods | Window range |
| --- | ---: | ---: |
| [`small_application`](../../src/check/environment/kernel/eval.rs) | 13.74% | 10.49–14.67% |
| [`infer_inner`](../../src/check/environment/kernel/infer.rs) | 12.11% | 5.80–13.92% |
| [`thunk_general`](../../src/check/environment/kernel/eval.rs) | 10.07% | 7.05–11.06% |

Inlining can charge callees to these symbols. The profile does not distinguish an expensive operation from a cheap one repeated often. In both J counter runs, Mathlib accounted for 50.67% of user instructions, CSLib 16.56% and the Arena Euler export 11.37%, each rounded to two decimals. Instruction share does not tell us when the last job finishes.

## Does revisiting syntax mean repeating an evaluation?

A function application with several arguments has a chain of function operands, called its spine. Each visit to an application node while peeling the chain counts as an edge. The same source slot can be visited by inference and evaluation, by ordinary entry and when forcing a saved computation, and with many different substitutions.

**Predict different effects.** A reusable decoding of the source could save a walk even if the bindings changed. Reusing a computed value also requires compatible bindings and universe parameters. Deferring argument preparation could help if many prepared arguments remain suspended through a completed check.

[Count both walks](evidence/spine-walks.json) in a separate build of K. Run one worker in a fresh process per file. All three checks accepted and matched the uninstrumented reports including the charges, after excluding build and specification identifiers. Exact visit counts include the outer node. The next two columns estimate the share of evaluation visits with an earlier matching visit of either kind during the same kernel instance. The triple consists of the source slot, incoming environment ID and universe instance ID.

| Export | Evaluation edges | Inference edges | Same source | Same raw triple |
| --- | ---: | ---: | ---: | ---: |
| Init | 23,502,901 | 8,732,188 | 80.70% [72.81, 85.40] | 13.49% [8.67, 21.72] |
| Std | 41,313,539 | 14,987,782 | 79.44% [75.91, 82.78] | 19.94% [17.75, 22.80] |
| Cedar | 54,609,830 | 22,528,094 | 78.93% [76.73, 81.17] | 20.32% [18.31, 22.61] |

For the same triple with an earlier **evaluation** visit, the estimates fall to 3.28% [2.16, 5.29], 7.08% [4.79, 9.61] and 6.65% [4.37, 9.53]. A prefix visited while walking a longer application may never have yielded its own value. Conversely, distinct environments may agree on all the variables read. The raw match rates measure neither cache hits nor soundness of reuse.

**How much work went into new suspensions?** For each argument preparation during evaluation, compare the returned value ID to the length of the graph just before the call. Record new IDs returned in the delayed state. Inspect their tags just before retention at the end of a successful declaration attempt. A later declaration might still force them. Preparations in other kernel paths contribute to the last column's denominator only.

| Export | All argument preparations | New suspensions in successful attempts | Still suspended at attempt exit | Still suspended / all preparations |
| --- | ---: | ---: | ---: | ---: |
| Init | 23,501,652 | 951,506 | 194,888 | 0.83% |
| Std | 41,309,694 | 1,630,619 | 365,683 | 0.89% |
| Cedar | 54,607,389 | 1,927,403 | 410,090 | 0.75% |

These are counts in one execution per export. They say little about the cost of already evaluated arguments, reused suspensions or failed checks. They give a low priority to a queue aimed specifically at new suspensions still unforced at this boundary. For the next experiment, separate the cost of reading the same input rows from the cost of reconstructing bindings. A plan which still has to visit every binding may save very little.

<details>
<summary>Sampling and interpretation</summary>

Count all edges at the entry to the two walks and at each successful prefix step, including spilled arguments. Use the head environment supplied to the original walk before any prefix split. Keep previous-visit sets local to the thread. Clear the per-instance sets in `Kernel::new_in`. Group by source ID so a repeated visit and its predecessors are always sampled together.

With wrapping 32-bit arithmetic start at `h = id + 0x6b6b3543`. Mix with `h = (h ^ (h >> 16)) * 0x7feb352d`, then `h = (h ^ (h >> 15)) * 0x846ca68b`, then `h ^= h >> 16`. Keep the IDs whose low six bits are zero and use the next four bits for 16 groups. Draw 16 groups with replacement 5,000 times per export using Python's `Random(270).choices`. Take the ratio of summed counts in each draw and report sorted positions 125 and 4,875, counting from one. These approximate 95% intervals describe sensitivity to the sampled sources. They do not cover variation between executions or different proofs.

</details>

## How far can the head cache shrink?

After N, each value has two words for cached normalization results. On a separate [diagnostic run](evidence/head-cache-states.csv), dividing the number of stores of a different delta-free head by the number of values built gave 325,062 / 9,900,601 on Init, 484,343 / 17,509,582 on Std and 661,165 / 26,665,928 on Cedar. Those ratios range from 2.48% to 3.28%. A different head can still be needed after the full result has been cached.

O uses one word. One reserved value says that only the delta-free computation has completed. If that head differs from the original, the relevant value variants store the difference. [Four paired counter runs per input](evidence/head-cache-screen.csv) measured the following changes against N.

| Input | Managed peak, bytes | Instructions | Elapsed |
| --- | ---: | ---: | ---: |
| Init | 2,489,039,856 → 2,421,930,992 | +0.416% [+0.412, +0.421] | +1.13% [−12.24, +16.55] |
| Std | 3,777,229,566 → 3,687,472,446 | +0.364% [+0.363, +0.366] | +3.42% [−7.30, +15.39] |

The smaller representation saved another 64 and 85.6 MiB respectively. Both workloads retired more instructions and neither resolved a change in elapsed time. Keep N for the sharing trials. Consider O again if independent large proofs show a need for that extra space.

### Does placing both heads in the value row help?

**The combined row reduced managed memory.** Mathlib's maximum charge fell
from 5.479 to 5.342 GiB. The other 52 [changed peaks](evidence/heads-packed-ledger.csv)
also fell. For 225 exports both accounting fields stayed the same.
The interval on the peak resident set across concurrent checkers still
allows a change in either direction.

The evaluator at `808f51c` stores each 20-byte value separately from
two four-byte head IDs. The experiment combines all three in 24 bytes. A reserved
ID records completion of the delta-free computation. A full head ID
also implies that the delta-free computation finished. When that
computation changes a projection or constant, keep its result in the
variant payload. The reduction of a recursor or quotient and the
unfolding of a definition can use the same word since the kinds are
disjoint. Never include cached results in value equality.

In a [separate census](evidence/heads-packed-states.csv) of Init and Std,
10,163,965 of 11,028,382 successful delta-free computations kept the
same head. Of 4,496,162 cache hits, 83,677 returned a different head.
Both heads still matter. Among completed full computations after a
change, 130,923 differed from both the input and the delta-free head.

| Fresh Arena | Control | Combined row | Paired change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 133.651 ± 3.895 | 135.254 ± 4.636 | +1.195 [-3.170, +5.756] |
| Checker CPU (s) | 961.440 ± 7.503 | 959.763 ± 12.434 | -0.176 [-2.110, +1.797] |
| Peak RSS (GiB) | 8.764 ± 0.389 | 8.787 ± 0.328 | +0.271 [-4.835, +5.651] |
| Median RSS (GiB) | 5.970 ± 0.143 | 6.138 ± 0.098 | +2.820 [-1.042, +6.833] |
| User instructions (G) | 1534.510 ± 0.009 | 1530.887 ± 0.006 | -0.236 [-0.237, -0.235] |
| L2 line fills (G) | 54.777 ± 0.499 | 53.958 ± 0.308 | -1.494 [-2.800, -0.170] |
| Branch misses (G) | 11.803 ± 0.019 | 11.820 ± 0.024 | +0.137 [-0.227, +0.503] |

[Four pairs](evidence/heads-packed-receipts.csv) per series, on the Intel
i5-10210U with eight logical CPUs and automatic workers. Native O3,
synthetic PGO, fat LTO and mimalloc. A is the control. Each pass checked all
278 exports afresh and matched all 162 accepts and 116 rejects. Direct
runs used BA, AB, AB, BA and separate counter runs AB, BA, BA, AB.
Means ± 95% Student intervals and paired changes on log ratios.
On Init plus Std under counters, time changed +1.146 [-6.606, +9.542]%, user
instructions -0.279 [-0.283, -0.275]% and the larger process peak
-4.983 [-6.917, -3.008]%.

**Why did the work count change on five exports?** The decision to keep a
graph for the next declaration uses its estimated size. Keep the combined
row and add back four bytes per capacity slot and one 24-byte vector
header *only to this estimate*. The [five work counts](evidence/heads-packed-retention.csv)
all returned to their original values, while the smaller storage charges
remained. These single reruns test a deterministic decision. Keep the current
layout until the resident memory or timing benefit is clear.

**Check the overlap.** Every 100 ms, sum RSS for the live checkers.
[Peak times](evidence/heads-packed-overlap.csv) overlap Mathlib and different
neighbors. This sum can double-count shared pages and miss short peaks.
For the last two blocks of each series, [per-process readings](evidence/heads-packed-child.csv)
show who contributed to the peak and each observed Linux high-water mark.
The [two Proofiler recordings](evidence/heads-packed-traces.csv) show
35.74 and 35.59 CPU-seconds of insufficient runnable work before CSLib's
first worker. Mathlib's first worker ran at 34.85 and 34.74 s. These are
single diagnostic observations. The row change leaves this gap in place.
