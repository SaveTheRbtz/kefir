# Smaller application spines and the cost of keeping a graph

[Reusing the prefix of a long call](#how-much-of-a-long-call-must-the-checker-repeat)
removed two scratch buffers and saved 0.947% of instructions across Arena
(95% CI 0.946–0.948%).

**On the full Arena suite, peak resident memory fell from 13.53 to 10.18 GiB** (−24.82%, 95% CI −29.56 to −19.76). Median RSS fell from 8.88 to 7.18 GiB (−19.15%, −20.46 to −17.81). Elapsed time changed from 146.45 to 145.35 seconds (−0.75%, −2.28 to +0.80). The time interval includes a small slowdown. User instructions rose 0.509% [+0.506, +0.513].

Two changes contributed. In `8fc83b3` we [packed ordinary argument cells](../../src/check/environment/kernel/spines.rs) into eight bytes. This saved instructions but also let workers keep more values between declarations. In `dd418d0` we [allowed for one table replacement](../../src/check/environment/kernel/retention.rs) when deciding whether to retain a graph. The second change delivered most of the reduction in resident memory. Both keep the mid-check reclamation paths for proofs that need them.

All measured builds made the expected decision on every export. The [peak managed capacity](evidence/spines-ledger-C.csv) of the largest export fell from 8,023,971,517 to 5,826,529,773 bytes. Of 278 exports, 52 used less managed capacity and one used 272,408 bytes more. The measurements are from Intel Linux. Arena's Euler export is separate from the large Windows Navier–Stokes and GRH checks.

## Which memory is this?

[Disabling the mid-check collectors](PERFORMANCE-REGIONS.md) left the work on Arena unchanged. Those collectors manage generated expression syntax in the ordinary checker. Most work on Arena goes through a separate value evaluator. Its workers already retire whole private graphs or move a finished graph to the next eligible attempt. Avoiding collection in the ordinary checker cannot shrink this second graph.

An application such as `f a b` has a head `f` and a spine containing `a`, then `b`. The second cell points back to the first. The checker can retain both prefixes. Each cell previously used four 32-bit words for the preceding spine, the argument value or structure ID, a projection tag, and the length. The handles naming cells are already four bytes.

The design draws on two different lessons. [Log(Graph)](https://arxiv.org/abs/2010.15879) studies the cost of representing graph edges with fewer bits while retaining efficient traversal. [V8’s pointer compression experiments](https://v8.dev/blog/pointer-compression) show why measuring the resulting loads and branches matters. Kefir can exploit something specific to this graph. Only ordinary arguments need the compact representation. Keeping four words for a projection is cheap when almost every cell holds an argument.

## Which operations create the cells?

Two separate full runs sampled user cycles using last-branch call stacks at periods of 11,366,533 and 14,720,227. Starting at each leaf, locate the first visible evaluator frame. Above that point, take the first visible comparison or inference frame, skipping other modules. Of all records, 30.08–30.25% had an evaluator frame with a comparison requester and 15.15–15.21% had one with an inference requester. In both profiles `unfold_value` was the requester on 14.11% of records. These are ranges across [two profiles](evidence/spines-profiles.csv) of the runner and its children. Inlining, finite stacks and sampling limit this attribution.

On Std, the [inclusive counts](evidence/spines-unfold.csv) assign 46,704,338 new cells to successful derived reductions. Only 29,805,435 cells were created in the whole run. Reducing a rule can trigger more reductions, counting the inner allocations repeatedly. A second diagnostic assigned each allocation to the innermost active function from a [fixed list of callers](evidence/spines-requests.csv). The allocation total then matched the independent [constructor counts](evidence/spines-counts.csv) exactly on all three inputs.

| Export | New cells | Inference of arguments | Comparison | Replay | Rule matching | Runs of 2–8 arguments |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Init | 18,292,903 | 36.33% | 18.66% | 21.01% | 0.52% | 89.17% |
| Std | 29,805,435 | 32.58% | 21.99% | 21.19% | 0.75% | 90.08% |
| Cedar | 38,938,797 | 30.37% | 20.75% | 23.06% | 0.72% | 87.69% |

The four caller columns show selected disjoint categories. The last column counts cells by construction method across all callers. These are event counts in one execution per input. They measure allocation volume, including retired graphs. They do not measure simultaneous liveness or elapsed time.

## Can every prefix keep a four-byte handle?

The [spine store](../../src/check/environment/kernel/spines.rs) has one array of pairs of 32-bit words and one array of full cells. The compact array assigns IDs from zero upward. The full array assigns them from `u32::MAX` downward. Check the combined count before appending. Every existing ID remains in its original array. A lookup tries the compact array with an ordinary bounds check. An out-of-range ID indexes the full array by its bitwise complement. The arrays follow the graph together on retention. Only small compact buffers are reused between unrelated attempts.

The compact row preserves the entire value ID. Pack a 26-bit predecessor with a six-bit length in the other word. On the recorded parent traces a five-bit length would have left 77,851 cells on Std outside the common case. Six bits reduce this to 49,500. Even eight bits leave all 47,684 projections. On Init and Cedar the estimates at six and eight bits were identical. Six bits keep four times the predecessor range of eight bits. The [trace](evidence/spines-counts.csv) tests each old row independently. In the new graph a short argument following a high-numbered projection can itself need a full row.

Store each contiguous argument run entirely in one array. First check the supplied prefix, largest internal predecessor and final length. A hit in the sequence index still requires the head, levels, prefix and every argument to agree. In the compact case, each internal link increases both fields by one. After the checks, advancing by `(1 << 26) + 1` produces the next packed word. The length and predecessor limits affect representation only. The checker can still walk arbitrary spines and access interior prefixes.

## Why use two ranges?

We wanted to reduce space without introducing an extra memory read on every access. Three ideas competed in [the screening runs](evidence/spines-screen.csv).

* `three` stores a 12-byte ordinary row and forwards exceptional rows to a second array. `half` reduces the ordinary row to eight bytes. A full row still needs a forwarding entry, using 24 bytes in total. `dense` changes the packing order and advances both fields together when constructing a run. `side` keeps the argument in place with a separate 12-byte extension when needed.
* `handles` moves the length to the handle. This costs index space. Its exceptional range is fixed at half the ID space regardless of how many exceptions occur.
* `ends` grows the two ID ranges toward each other, with no forwarding entries. `both` uses a signed 26-bit link to reach the near part of either range. `stride` uses the unsigned layout in `ends` and advances both fields together in a run.

Repeating the **same** `half` executable on Std gave a wall time change of −2.98% [−4.82, −1.11] and then +0.72% [−1.79, +3.28]. Both runs saved 276.6 MiB of managed capacity and retired about 0.80% more instructions. Selecting the lowest single time would have given us little reason to expect the result to repeat.

We chose the `stride` algorithm. It preserved the original ID space, used at most 16 bytes of payload for any cell, and reduced both instructions and L2 fills relative to the parent on both inputs. Other candidates saved more L2 traffic. We rebuilt the selection as `step` after extracting the ID limit check for testing, correcting the test fixture and adding boundary coverage. The confirmation runs below compare those final bytes with the parent.

<details>
<summary>All eight alternatives on two exports</summary>

These exploratory intervals are per comparison. Each block runs each arm once with counters, changing the order between blocks. `half 1` and `half 2` denote independent series. Two blocks of the initial five-way Init screen overlapped input hashing. We repeated the entire five-way Init screen and used only the repeat (`screenClean`). Savings refer to the difference in peak managed capacity between the parent and that variant.

| Input | Storage | Pairs | Wall [95% CI] | Instructions [95% CI] | L2 fills [95% CI] | Peak charged MiB saved |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Std | half 1 | 6 | −2.98% [−4.82, −1.11] | +0.80% [+0.79, +0.80] | −3.26% [−4.25, −2.26] | 276.6 |
| Std | three | 6 | −0.84% [−4.78, +3.26] | +1.21% [+1.20, +1.21] | −4.03% [−4.72, −3.34] | 132.6 |
| Std | half 2 | 5 | +0.72% [−1.79, +3.28] | +0.80% [+0.80, +0.80] | −3.22% [−4.37, −2.07] | 276.6 |
| Std | handles | 5 | +0.45% [−2.28, +3.25] | +1.06% [+1.06, +1.06] | −3.52% [−4.37, −2.65] | 259.4 |
| Std | dense | 5 | +0.78% [−2.59, +4.27] | +0.17% [+0.17, +0.18] | −3.45% [−4.54, −2.34] | 276.6 |
| Std | side | 5 | +0.61% [−2.40, +3.70] | +0.71% [+0.70, +0.71] | −4.15% [−4.56, −3.75] | 276.2 |
| Std | ends | 4 | −0.51% [−1.74, +0.73] | +0.26% [+0.25, +0.26] | −2.01% [−2.70, −1.33] | 259.1 |
| Std | stride | 4 | +1.82% [−4.17, +8.18] | −0.10% [−0.11, −0.09] | −2.62% [−2.96, −2.27] | 259.1 |
| Std | both | 4 | −0.64% [−3.05, +1.82] | +0.47% [+0.46, +0.47] | −3.74% [−4.37, −3.11] | 260.1 |
| Init | half 1 | 6 | +0.94% [−0.51, +2.41] | +0.93% [+0.92, +0.93] | −2.30% [−2.90, −1.70] | 207.7 |
| Init | three | 6 | −0.72% [−2.98, +1.59] | +1.38% [+1.37, +1.38] | −4.13% [−4.53, −3.72] | 103.7 |
| Init | ends | 4 | −0.98% [−3.40, +1.50] | +0.17% [+0.17, +0.18] | −2.69% [−3.30, −2.08] | 222.7 |
| Init | stride | 4 | −0.48% [−4.19, +3.38] | −0.21% [−0.21, −0.20] | −3.33% [−3.97, −2.68] | 222.7 |
| Init | both | 4 | −1.05% [−4.14, +2.13] | +0.37% [+0.37, +0.38] | −4.09% [−5.17, −3.00] | 223.3 |
| Init | half 2 | 5 | −0.83% [−3.01, +1.39] | +0.93% [+0.92, +0.93] | −3.12% [−3.77, −2.47] | 207.7 |
| Init | handles | 5 | −1.64% [−3.74, +0.52] | +1.05% [+1.05, +1.05] | −4.01% [−5.23, −2.77] | 223.2 |
| Init | dense | 5 | −0.31% [−3.18, +2.65] | +0.27% [+0.27, +0.27] | −3.83% [−4.98, −2.68] | 207.7 |
| Init | side | 5 | −0.93% [−5.15, +3.47] | +0.84% [+0.84, +0.85] | −4.10% [−4.98, −3.22] | 207.8 |

</details>

## Does saving bytes change what stays live?

A worker can keep a completed graph for another attempt. The [existing policy](../../src/check/environment/kernel/retention.rs) may discard construction indexes to make it fit. Two smaller arrays can change that decision, so the new memory peak need not fall by the product of the row count and the bytes saved per row.

Use the same compressed evaluator in two fresh checks. In the first, make the retention decision using the new footprint. In the second, change only the estimate for that decision. Replace the two arrays with one 16-byte array at the same combined length and subtract the extra 24-byte vector header. Use each vector's logical capacity, zero for empty and otherwise rounded up to a power of two with a minimum of four. Both checks pay the actual storage charges. Neither changes the 512 MiB retention quota or the public memory budget.

| Export | Full cells | Cells built, new estimate | Cells built, old estimate | Peak managed MiB vs old estimate | Peak managed MiB vs parent |
| --- | ---: | ---: | ---: | ---: | ---: |
| Init | 0.210% | 18,273,511 | 18,273,511 | +0.0 | −222.7 |
| Std | 0.302% | 29,826,505 | 29,842,264 | +13.8 | −259.1 |
| Cedar | 0.284% | 37,933,427 | 38,826,142 | +254.8 | −141.7 |
| Mathlib | 0.489% | 421,746,643 | 424,066,822 | +416.4 | −86.2 |
| CSLib | 0.375% | 125,413,910 | 126,417,277 | +1414.2 | +769.7 |
| Arena Euler | 0.241% | 94,414,100 | 94,501,704 | +769.6 | +253.8 |

Full cells are a percentage of all cells built using the new estimate. The two peak columns compare that run with the alternative policy on compressed storage and with the original uncompressed checker. [The diagnostic](evidence/spines-retention.csv) used worker-local counters on the `ends` layout in separate O2 runs. Its work and peak charges with the real policy matched the selected PGO image on all six inputs. These counts come from one run per policy, without timing claims.

Each row records how the two policies would decide at each opportunity on **that run's** graph. Codes 0–6 mean keep all, drop the value index, drop the sequence index, drop the closure index, drop the environment index, drop all four, or decline the graph. Only disagreements appear in the transition columns. Once a different graph is retained the later decisions can diverge. A disagreement count cannot tell us the number of saved allocations.

On Cedar, retaining more indexes avoided 892,715 cell allocations. It cost 254.8 MiB of peak managed capacity compared with the old estimate, leaving a 141.7 MiB saving compared with the parent. On Init, the retention decisions always agreed and both compressed checks charged the same work. That work still differed from the parent by 240,848 units. The policy alone cannot explain the change. The numbering of cells also affects hashing and the sequence of cache hits.

On Mathlib, the smaller footprint let the checker save 2,320,179 allocations of cells while keeping an extra 416.4 MiB of peak managed capacity compared with the old estimate. On CSLib the extra retention cost exceeded the storage saving. The [compact-only ledger](evidence/spines-ledger-B.csv) shows three higher peaks.

### Would a reserve for the next resize help?

An [earlier experiment](PERFORMANCE-STUDIES.md#how-can-a-smaller-record-raise-the-peak) with a different encoding found that a longer-lived graph could grow a large evaluation table. We tested this mechanism separately. The table doubles and [reserves both sizes](../../src/check/environment/kernel/table.rs) while it rehashes. A move from 4,194,304 to 8,388,608 buckets needs a 160 MiB reservation for the new table alone.

At each eligible graph handoff we tried including the cost of the next replacement when deciding what to keep. The full estimate includes the entire new table. The proportional estimate counts the fraction of that cost corresponding to the entries added since the previous growth, reaching full cost at the next growth threshold. Neither changes how the checker admits a real allocation. All three policies used a single diagnostic executable. These [counts](evidence/spines-growth.csv) include all workers in one fresh run per row.

| Export | Extra reserve | Moves to 8,388,608 buckets | Peak managed MiB | Charged work |
| --- | --- | ---: | ---: | ---: |
| CSLib | none | 15 | 6,286.4 | 7,524,122,903 |
| CSLib | proportional | 0 | 4,651.2 | 7,566,239,062 |
| CSLib | full | 0 | 4,149.0 | 7,566,639,147 |
| Arena Euler | none | 3 | 5,285.8 | 4,648,041,176 |
| Arena Euler | proportional | 0 | 4,486.6 | 4,647,761,263 |
| Arena Euler | full | 0 | 4,027.1 | 4,672,492,733 |
| Std | none | 0 | 3,266.2 | 1,829,100,754 |
| Std | proportional | 0 | 3,266.2 | 1,829,111,401 |
| Std | full | 0 | 3,207.8 | 1,832,669,148 |

We selected the full estimate for a new set of full-suite checks. It requires one multiplication by a constant and works without a prediction of the next declaration's size. A graph can grow and rehash within one declaration. At handoff, allow for the replacement only when deciding whether to drop optional indexes or retire the whole graph. Every retained byte remains charged. The estimate never reserves memory, prevents growth, evicts an exact memo entry during a check or changes the public budget.

Both estimates avoided all moves to the 160 MiB table on CSLib and Arena Euler. More smaller tables had to grow. On CSLib, for example, moves to 2,097,152 buckets went from 24 to 40 with the full estimate. This tradeoff needs a direct timing test.

## How to read the measurements

The [build and image record](evidence/spines-images.json) identifies the parent `44b4205` (A), compact storage `step` (B) and the combined build `ahead` (C). The parent executable was built at `eda8967`, before a documentation-only change. The inventory records that executable’s original manifest. All three used Rust 1.95.0, native O3, fat LTO, synthetic PGO and mimalloc on the i5-10210U. Training used no Arena library or proofs. The unchanged scheduler had all eight logical CPUs available. The timed checker had no study instrumentation. We ran the [Std export](evidence/spines-std.csv) in isolation and the [full suite](evidence/spines-arena.csv) with one fresh process per export.

Wall, CPU and RSS use four direct pairs per workload. Performance counters use four separate pairs on Std and two in reversed order on the full suite. Each pair checks the same inputs. Means are arithmetic. Changes and 95% intervals use [paired log ratios and Student's t](variation.py). The original AB counter pair on Arena overlapped an inventory hash in A. We excluded [both observations](evidence/spines-overlap.csv) from the estimates and reran that pair. The two-pair estimates have only one degree of freedom. B stands for billions of events and M for millions. IMC reads and writes cover the whole system. All measured events required at least 95% coverage.

Every 100 ms a separate process sampled the sum of current checker RSS. Peak and median refer to this time series, including any shared pages counted by multiple processes. The individual high water marks use the largest observed Linux `VmHWM` per export. Sampling can miss short peaks. The charged peak in the checker is the maximum managed capacity within one export and is deterministic for each measured image. It excludes allocator overhead and depends on the growth and retention policies.

Rebuild each code revision separately with `KEFIR_PGO_FEATURES=short-graph-hash,large-graph-cache KEFIR_PGO_PROOF_THREADS=auto sh scripts/pgo/build.sh --synthetic`. Use the [Arena runner](README.md) with the allocator settings and input revision from the inventory. Collect `instructions:u`, `l2_lines_in.all:u`, `mem_load_retired.l3_miss:u` and `branch-misses:u` in the counter blocks. The full counter runs also measured `uncore_imc/data_reads/` and `uncore_imc/data_writes/`. Verify input hashes after timing. Require agreement with each expected exit status and public result, allowing the recorded work, peak, revision and documented resource profile changes. Require each image's own work and peak charges to repeat per export.

## Compact storage alone

The first series compares A and B. Each row shows the means and the paired change. The time interval on the full workload includes zero. On CSLib, a higher managed peak also came with a higher resident high water mark.

### Std

| Metric | Parent | Compact | Change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 6.593 | 6.589 | −0.08% [−2.16, +2.04] |
| CPU (s) | 34.54 | 34.52 | −0.07% [−1.56, +1.46] |
| Peak RSS (GiB) | 3.373 | 3.040 | −9.82% [−16.04, −3.13] |
| Median RSS (GiB) | 2.031 | 1.788 | −11.94% [−14.53, −9.27] |
| User instructions (B) | 58.635 | 58.579 | −0.096% [−0.098, −0.095] |
| L2 fills (B) | 2.052 | 2.002 | −2.41% [−2.76, −2.07] |
| Retired loads missing L3 (M) | 113.55 | 112.46 | −0.96% [−1.27, −0.65] |
| Branch misses (M) | 553.88 | 555.62 | +0.31% [+0.18, +0.45] |

### Arena

| Metric | Parent | Compact | Change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall (s) | 145.98 | 144.49 | −1.02% [−3.32, +1.34] |
| CPU (s) | 1087.4 | 1076.9 | −0.96% [−1.99, +0.08] |
| Peak RSS (GiB) | 13.276 | 13.271 | −0.04% [−2.01, +1.97] |
| Median RSS (GiB) | 8.876 | 8.942 | +0.75% [−1.52, +3.07] |
| User instructions (B) | 1640.491 | 1634.309 | −0.377% [−0.380, −0.373] |
| L2 fills (B) | 61.386 | 59.441 | −3.17% [−4.27, −2.05] |
| Retired loads missing L3 (M) | 3467.80 | 3428.62 | −1.13% [−3.44, +1.24] |
| Branch misses (M) | 14751.87 | 14768.32 | +0.11% [+0.04, +0.19] |
| IMC reads (GiB) | 1391.5 | 1348.0 | −3.12% [−7.13, +1.05] |
| IMC writes (GiB) | 424.3 | 405.1 | −4.53% [−5.89, −3.15] |
| Mathlib VmHWM (GiB) | 8.340 | 8.257 | −1.00% [−3.32, +1.37] |
| CSLib VmHWM (GiB) | 6.505 | 6.701 | +3.01% [+0.67, +5.41] |
| Cedar VmHWM (GiB) | 4.967 | 4.849 | −2.28% [−12.44, +9.05] |
| Con-Leche VmHWM (GiB) | 4.225 | 4.308 | +1.84% [−6.89, +11.39] |
| Arena Euler VmHWM (GiB) | 5.148 | 5.261 | +2.18% [−0.13, +4.54] |

## Compact storage with room for a resize

We repeated the first two executables alongside the combined one on [Std](evidence/spines-growth-std.csv) and [all 278 exports](evidence/spines-growth-arena.csv). The four direct orders were CBA, ABC, BAC and CAB. Full counter orders were ABC and CBA. The first change alone reduced full-suite time by 1.65% [0.78, 2.52] in this series. Across both series the same A and B images had eight direct pairs, averaging 146.22 and 144.26 seconds (−1.34% [−2.23, −0.43]). Their median RSS changed by +0.53% [−0.40, +1.46].

The combined build gave up some of that gain. Compared with compact cells alone, CPU time rose 0.72% [0.43, 1.02] and elapsed time changed by +0.91% [−0.43, +2.27]. We kept the resize estimate for its reproducible reduction in physical memory. A claim that the complete change made Arena faster would need narrower timing intervals.

### Std with the resize estimate

| Metric | Parent | Compact | With reserve | Reserve vs compact [95% CI] | Combined vs parent [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| Wall (s) | 6.475 | 6.433 | 6.449 | +0.25% [−1.12, +1.64] | −0.40% [−1.15, +0.35] |
| CPU (s) | 34.21 | 34.04 | 34.24 | +0.56% [−0.77, +1.91] | +0.09% [−1.29, +1.48] |
| Peak RSS (GiB) | 3.423 | 3.023 | 2.996 | −0.89% [−4.95, +3.34] | −12.47% [−15.70, −9.13] |
| Median RSS (GiB) | 2.032 | 1.849 | 1.813 | −1.94% [−5.02, +1.23] | −10.74% [−12.82, −8.62] |
| User instructions (B) | 58.635 | 58.578 | 58.987 | +0.698% [+0.694, +0.702] | +0.601% [+0.596, +0.605] |
| L2 fills (B) | 2.049 | 2.001 | 1.997 | −0.20% [−0.34, −0.06] | −2.54% [−3.12, −1.96] |
| Retired loads missing L3 (M) | 113.78 | 112.62 | 112.00 | −0.55% [−1.05, −0.05] | −1.57% [−1.99, −1.14] |
| Branch misses (M) | 553.81 | 555.67 | 561.47 | +1.04% [+0.94, +1.14] | +1.38% [+1.34, +1.42] |

### Arena with the resize estimate

| Metric | Parent | Compact | With reserve | Reserve vs compact [95% CI] | Combined vs parent [95% CI] |
| --- | ---: | ---: | ---: | ---: | ---: |
| Wall (s) | 146.45 | 144.03 | 145.35 | +0.91% [−0.43, +2.27] | −0.75% [−2.28, +0.80] |
| CPU (s) | 1091.0 | 1076.0 | 1083.8 | +0.72% [+0.43, +1.02] | −0.66% [−1.48, +0.18] |
| Peak RSS (GiB) | 13.529 | 13.152 | 10.176 | −22.67% [−27.17, −17.88] | −24.82% [−29.56, −19.76] |
| Median RSS (GiB) | 8.880 | 8.907 | 7.180 | −19.39% [−20.88, −17.88] | −19.15% [−20.46, −17.81] |
| User instructions (B) | 1640.481 | 1634.308 | 1648.838 | +0.889% [+0.888, +0.890] | +0.509% [+0.506, +0.513] |
| L2 fills (B) | 61.274 | 59.514 | 59.490 | −0.04% [−0.35, +0.27] | −2.91% [−8.56, +3.09] |
| Retired loads missing L3 (M) | 3469.77 | 3431.34 | 3397.13 | −1.00% [−1.24, −0.76] | −2.09% [−4.30, +0.17] |
| Branch misses (M) | 14749.69 | 14766.88 | 14933.89 | +1.13% [+1.12, +1.14] | +1.25% [+1.02, +1.48] |
| IMC reads (GiB) | 1388.4 | 1349.6 | 1346.6 | −0.22% [−3.57, +3.23] | −3.01% [−3.41, −2.60] |
| IMC writes (GiB) | 423.5 | 406.1 | 415.3 | +2.26% [+2.15, +2.37] | −1.94% [−3.62, −0.23] |
| Mathlib VmHWM (GiB) | 8.361 | 8.205 | 6.339 | −22.79% [−28.22, −16.95] | −24.23% [−28.37, −19.86] |
| CSLib VmHWM (GiB) | 6.532 | 6.627 | 4.889 | −26.26% [−33.48, −18.25] | −25.18% [−31.46, −18.32] |
| Cedar VmHWM (GiB) | 4.944 | 4.722 | 3.802 | −19.49% [−22.66, −16.19] | −23.10% [−27.39, −18.55] |
| Con-Leche VmHWM (GiB) | 4.144 | 4.231 | 3.717 | −12.11% [−18.86, −4.79] | −10.30% [−17.46, −2.51] |
| Arena Euler VmHWM (GiB) | 5.343 | 5.189 | 3.912 | −24.66% [−30.50, −18.33] | −26.75% [−36.64, −15.32] |

In the [individual export measurements](evidence/spines-groups.csv), instructions on CSLib rose by 1.26% [1.25, 1.27] with both changes. On Mathlib they rose by 0.19% [0.18, 0.20]. The first eight exports have individual rows. The rest share a row with the last finish and the sum of their counters. Elapsed intervals overlap while multiple exports run.

The combined checker used 7.46 [7.38, 7.54] out of eight CPU equivalents. Its mean was 145.35 s [143.75, 146.95]. At the same CPU cost, perfect occupancy would take 135.48 s [134.95, 136.01]. These arithmetic mean intervals use the four direct runs. Fitting into 60 seconds requires reducing work or increasing throughput per busy CPU. Keeping more workers busy alone cannot close the gap.

## What happened on the one higher peak?

The rejected `perf/loop-unfolded-once-bad` export grew by 272,408 managed bytes. Both the compact and combined builds rejected at declaration 1,366, record 84,733. In [four isolated counter blocks](evidence/spines-loop.csv) against the parent, compact storage alone increased instructions by 8.748% [8.746, 8.751]. Elapsed time changed +2.36% [−5.07, +10.37]. The `dense` variant, which also uses eight-byte rows for short arguments but retains insertion-order IDs, had the parent's work charge and increased instructions by only 0.227% [0.225, 0.230].

Test the numbering separately. Keep the compact layout and all graph operations. Change only the spine field in keys used by [the value index](../../src/check/environment/kernel/values.rs). For each full row, a diagnostic stores the number of compact rows already present. Add that number to the full row's array index to get its insertion ordinal. For a compact row, add to its index the count of full rows that preceded it. Both numberings name precisely the same immutable prefixes. Hash collisions and evictions can change because those numbers differ.

In [two runs per numbering](evidence/spines-numbering.csv), using the insertion ordinal restored the parent's work charge of 15,669,383. Using the compact ID reproduced the higher charge of 16,006,153. Value index evictions rose from 2,641 to 2,727. Misses in the value equality cache rose from 45,641 to 63,943. Peak closure index occupancy went from 16,140 to 16,567 entries, crossing the quarter-full growth threshold at 16,384. The index grew from 65,536 to 131,072 slots. The extra 2 MiB of index capacity is close to the 2,361,344-byte difference between the two diagnostic peaks. Individual high water marks can occur at different times. The file includes the counters that changed. Both modes add the same 24 bytes to the snapshot header and separate diagnostic storage.

This explains why the effect can exceed the size of the affected cells. We did not add an extra lookup or a numbering table to every graph on the strength of one short rejection.

## Checks

Both code revisions passed 61 default and 64 all-feature tests, including growth across packing boundaries, failed reservation, the last available ID, equality at interior prefixes and fresh graph reuse. The release checks covered 354 differential cases, 310 policy cases and six command-line cases. Nine additional controls matched native and WebAssembly outcomes and non-accounting fields. Work and peak capacity can differ by target. All full runs gave 162 accepts and 116 rejects, with the same rejection locations as the reference.

## Four-byte arguments in complete short applications

A complete run of up to eight arguments needs three bits per position.
Can the checker reconstruct each predecessor from that position and compare
the whole run with its existing SIMD code? We tried two layouts on Intel
Linux, alongside a separate change to the evaluation key.

| Build | Representation | Arena time | User instructions | Peak RSS |
| --- | --- | ---: | ---: | ---: |
| A | `4960ad1`, eight-byte ordinary cells | 136.64 s | 1,524.70 G | 8.77 GiB |
| B | A with [selected bindings](../../src/check/environment/kernel/eval.rs) as exact keys | −0.40% [−4.75, +4.15] | −0.355% [−0.355, −0.354] | +0.95% [−5.42, +7.76] |
| C | Position in the high bits of the stored argument | +0.69% [−1.05, +2.46] | +1.175% [+1.175, +1.176] | −6.26% [−12.83, +0.81] |
| D | Position in the low bits of the handle | −1.78% [−2.71, −0.83] | +0.362% [+0.361, +0.362] | −6.35% [−11.45, −0.96] |

[Measurements in run order](evidence/spines-short-runs.csv) cover four blocks
of 278 fresh checks per build, native O3, synthetic PGO, fat LTO and mimalloc.
The CSV also includes separate Init and Std runs. Match controls within the
same series and block. A is the arithmetic mean. Changes use paired geometric
ratios with 95% Student intervals on the log ratios. All counters had full
coverage. Four blocks cannot establish equivalence.

**Keep B for the reduction in executed instructions.** Its readiness check
and memo probe share an immutable prefix. The source expression determines
which positions matter. On Init plus Std, instructions fell 0.483%
[0.481, 0.486]. The full-suite L2 line count changed by +0.96% [−0.62, +2.57].
All 2,044 generated controls and all Arena exports preserved reports including
resource charges. In a separate Proofiler trace of B, 45,968 cycle samples
put 21.25% in `source_miss` and 11.95% in `infer_inner`. The checker used
7.25 logical CPUs on average. That trace alone gives no estimate of a speedup.

**Keep D experimental.** Peak RSS on Init plus Std fell 5.21% [3.93, 6.48].
The Arena timing advantage coincided with less competing work. Other busy
CPU time averaged 44.30 CPU-seconds during D and 66.87 during A. Across
eight logical CPUs, that difference is large enough to account for the
2.42-second gap. Checker CPU time changed by +0.66% [−0.21, +1.55] and L2
line fills grew 1.55% [0.26, 2.86]. D also reserves the high handle bit
for explicit cells, reducing their addressable range. C preserves that
range but needs extra decoding and increased CPU time 0.96% [0.32, 1.60].
Both layouts agreed on every verdict. C changed charged work on 28 Arena
exports and D on 32. A follow-up needs a full-range encoding and matched
host load before it can support a throughput claim.

## How much of a long call must the checker repeat?

An export can use both `f a b` and `f a b c`. Their shared prefix already
has a source ID. The [old checker](https://github.com/SaveTheRbtz/kefir/blob/ca8ae0726b1af17dcc0fcc0fec268364a4a4af19/src/check/environment/kernel/eval.rs)
walked to the head of every long application, grew a scratch buffer,
reversed its arguments and applied the whole sequence. Inference had a
second spill path. On a chain of *n* applications, requesting every prefix
that way visits *n(n + 1)/2* argument positions just to gather them.

Now [inference](../../src/check/environment/kernel/infer.rs) and
[evaluation](../../src/check/environment/kernel/eval.rs) collect at most
eight arguments, the existing inline capacity. The original prefix goes
through the regular lookup. Its scope, universe instance and checking
mode still matter. A successful inference without checking cannot justify
a later checked request. Evaluation forces the prefix before preparing
the suffix in source order.

With one fixed context, successful lookups and retained entries, each
distinct prefix needs at most eight argument visits of its own. This
bounds gathering work. Reductions, type comparisons and fresh contexts
can still cost more. A long cold call takes an extra nested request per
full suffix and may retain extra results. The depth and work guards
still apply.

### Force the difference between sharing and a single request

[Generate](prefix_cases.py) one function of *n* arguments and share each
prefix by ID. Ask for them in either order, or use only the final one.
The value variant also compares each prefix with a beta expansion in a
dependent index. Use the same input with both optimized checkers.

```sh
python3 scripts/bench/prefix_cases.py 4096 target/forward.ndjson --demand value
IN=target/forward.ndjson perf stat -e instructions:u target/pgo/kefir \
  --proof-threads=1 --axiom-policy=allow-all-declared-axioms
```

[Four paired blocks at each depth](evidence/suffix-scaling.csv) measure
user instructions. A is `ca8ae07` and B is `6f1eead`. The table shows 4,096 arguments. Managed peaks come
from the checker’s capacity ledger. Each was identical across repetitions.
For the four rows with multiple requests the 95% interval extends less
than 0.001 percentage point from the estimate on each side.

| Requests | Instructions, millions A → B | Change, % [95% CI] | Peak managed bytes A → B |
| --- | ---: | ---: | ---: |
| Types, forward | 2,416.92 → 49.49 | −97.9525 | 4,779,718 → 4,763,334 |
| Types, reverse | 2,415.81 → 48.43 | −97.9954 | 3,903,742 → 3,887,550 |
| Values, forward | 3,849.07 → 102.11 | −97.3471 | 12,056,442 → 12,433,306 |
| Values, reverse | 3,806.78 → 101.20 | −97.3415 | 10,753,802 → 11,392,810 |
| Final type only | 15.50 → 15.96 | +2.949 [2.944, 2.955] | 2,510,166 → 2,510,166 |
| Final value only | 16.87 → 16.87 | +0.024 [0.013, 0.034] | 2,510,802 → 2,510,802 |

Both builds rejected 96 additional cases with a wrong argument or
result type. Both accepted single requests at 65,520 arguments and
declined at 65,536 and 65,537 on native Intel. For these tests the
surrounding expression contributes to structural depth too. A separate
648-case check varied the chosen argument of a projection function,
two universes, open and closed terms, lambdas and lets. It matched all
216 accepts and 432 rejects. The broader 2,044 cases matched 665 accepts,
1,299 rejects and 80 declines. Compare reports after excluding build
identity, specification, charged work and managed peak.

### What transfers to the fresh suite?

B changes both long call paths. Use native Intel O3,
synthetic PGO, fat LTO, mimalloc and automatic workers. Run each export
in a fresh process. Use AB, BA, BA, AB for the [local tests](evidence/suffix-local.csv)
and [full Arena](evidence/suffix-arena.csv). Sum Init and Std time and
counts within a block and take the larger peak. Report means with 95%
Student intervals and paired changes with 95% Student intervals on log
ratios. Keep all blocks including competing work.

| Metric | Init + Std, A → B | Local Δ % [95% CI] | Arena, A → B | Arena Δ % [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Wall (s) | 9.09 ± 0.27 → 9.08 ± 0.20 | −0.09 [−4.27, +4.26] | 133.35 ± 6.18 → 130.56 ± 5.66 | −2.10 [−5.76, +1.71] |
| CPU (s) | 47.74 ± 0.28 → 47.88 ± 0.47 | +0.29 [−0.60, +1.20] | 965.61 ± 7.87 → 953.70 ± 6.92 | −1.23 [−2.09, −0.37] |
| Instructions (G) | 83.697 ± 0.001 → 83.371 ± 0.001 | −0.389 [−0.390, −0.388] | 1508.364 ± 0.005 → 1494.080 ± 0.014 | −0.947 [−0.948, −0.946] |
| L2 fills (G) | 2.741 ± 0.020 → 2.836 ± 0.042 | +3.45 [+1.27, +5.67] | 52.791 ± 0.382 → 53.234 ± 0.386 | +0.84 [−0.44, +2.13] |
| Branch misses (G) | 0.687 ± 0.001 → 0.684 ± 0.001 | −0.50 [−0.67, −0.33] | 11.763 ± 0.017 → 11.552 ± 0.016 | −1.80 [−1.98, −1.61] |
| Peak RSS (GiB) | 2.608 ± 0.009 → 2.560 ± 0.007 | −1.85 [−2.02, −1.68] | 8.856 ± 0.247 → 8.763 ± 0.210 | −1.04 [−5.67, +3.81] |

B retired 14.28 billion fewer user instructions per suite. The
[ten largest exports by baseline instructions](evidence/suffix-exports.csv)
show why Init and Std understated the saving. Mathlib alone saved
8.87 billion, down 1.180% [1.178%, 1.182%]. Reachability rose 0.257%
[0.250%, 0.263%]. The remaining 268 together rose 0.410% [0.408%,
0.413%]. Both builds returned 162 accepts and 116 rejects every time.
All counters had full coverage.

Elapsed time remains uncertain. Divide the difference in checker CPU
time by eight. That accounts for −1.49 s [−2.54, −0.44] of the −2.80 s
mean wall difference. Other work on the host accounts for −1.39 s
[−5.97, +3.19] and idle time for +0.07 s [−0.66, +0.81]. This decomposition
accounts for the observed time difference up to timer resolution.
Memory traffic on the whole host changed by −2.21% [−6.06%, +1.79%].
[Separate top-down measurements](evidence/suffix-topdown.csv) on
Init put the frontend change at +0.27 percentage points [−0.25,
+0.80] and backend at +0.22 [−0.66, +1.10]. These host-wide counts
include competing activity.

[Ledger charges](evidence/suffix-charges.csv) changed on 40 exports.
Mathlib’s managed peak grew by 8.25 MiB and CSLib’s fell by 100.54 MiB.
[Aggregate RSS samples](evidence/suffix-peaks.csv) peaked while Mathlib
ran with Con-Leche, Cedar or the Arena Euler export. The
[per-process samples](evidence/suffix-resident.csv) put Mathlib peak RSS
at −0.15% [−7.42%, +7.69%]. Median aggregate RSS changed by −1.75%
[−7.22%, +4.05%]. There is no clear resident memory saving.

### Which table can the checker skip?

Use [separate native O2 screens](evidence/suffix-pilots.csv) with
two Init plus Std pairs per variant, BA then AB. Compare each variant
against its own run of A. The following are changes in user instructions
with paired 95% intervals. These small experiments can distinguish large
instruction costs more readily than elapsed time.

* Reuse prefixes only in inference (`type8`) or evaluation (`eval8`).
  They saved 0.249% [0.226%, 0.273%] and 0.138% [0.129%, 0.147%]
  respectively. Both together (`fused8`) saved 0.369% [0.356%, 0.382%].
* Split earlier when a prefix has multiple function uses (`fusedbranch`),
  appears as an argument (`fusedarg`) or either (`fuseddag`). Even the
  cheapest raised instructions 0.207% [0.197%, 0.218%]. Encoding shallow
  variable indices at decode time for evaluation (`bind`), both paths
  (`both`) or a separate loop without hints (`plain`) also raised counts.
* Bypass sequence sharing for short neutral calls (`nomatch`), for a
  newly created operand (`fresh`) or for a single argument (`single`).
  The first raised instructions 9.04% [9.03%, 9.05%] and peak RSS 27.70%
  [21.80%, 33.89%]. Even a fresh operand can participate in later reuse.
* Postpone all non-strict calls (`lazy`), bypass the evaluation table
  while a direct slot is empty (`newslot`), admit after seeing a source
  hash twice (`doorkeeper`) or omit suspended entries (`late`). Each
  raised total instructions. Omitting suspended entries alone raised
  the count by 12.05% [12.04%, 12.06%]. Bypassing the table for neutral
  calls without bound heads (`neutral`) saved 3.72% peak RSS [2.30%,
  5.11%] at a cost of 7.96% more instructions [7.95%, 7.97%].
* Probing the table before testing readiness (`after`) saved 0.2757%
  [0.2751%, 0.2762%]. This changes when a suspension is forced. B keeps
  the existing readiness rule.

### Where was work missing?

[Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/cef81aa)
recorded a separate B run, with per-CPU switches and sampled call
stacks. [Physical core pairs](evidence/suffix-cores.csv) were occupied
86.66–91.74% of the time on average across their two logical CPUs.
There were 112.177–112.181 unused CPU-seconds. Too few running or
ready checker threads account for 59.442–59.444 of them. These are
bounds on missing exit events in one capture. They do not quantify
run-to-run variation.

[Split the timeline at observed worker dispatches](evidence/suffix-phases.csv).
Before the first proof worker ran at 11.19 s, the shortfall was already
35.24 CPU-seconds. From the first to the last Mathlib worker dispatch
interval (36.06–128.03 s), only 1.52 CPU-seconds went unused for lack
of runnable work. Another 34.69 CPU-seconds went unused while checker
threads were ready. This includes time the OS could give to other
programs. The trace contained 953.19 CPU-seconds of service. Dividing
evenly across eight CPUs would still take 119.15 s at the same cost.

One worker’s last switch was missing. With `account --bound-workers`,
10,028 samples had `source_miss` as their nearest match. Its estimated
share of worker CPU ranges from 24.7092 to 24.7099% when assigning the
uncertain 5.99 ms entirely outside or inside that region. This treats
the sample weights as fixed. A miss here means the direct lookup missed.
The larger table may still return a result.

### Can the last prefix lookup supply the row to inference?

[Inference](../../src/check/environment/kernel/infer.rs) loads an expression
to decide where the suffix ends. It then gets the same row again from
the source ID. Pass that first immutable row into `infer_node` and remove
the helper that returned only the operand IDs. Keep the closed-prefix
test before the length test. The same expression controls both the
lookup key and any later cache insertion.

For the [local](evidence/reuse-local.csv) and
[Arena](evidence/reuse-arena.csv) comparisons below, A is prefix reuse
(`6f1eead`) and B also passes the head row. Repeat the four paired
blocks with the same production recipe. Passing the row (`readhead`)
had saved 0.341% [0.330%, 0.352%] of user instructions in
[two O2 screening pairs](evidence/reuse-pilots.csv). The separate
`earlyhit` probe and its combination with the row handoff (`headplus`)
changed when a suspended value was forced. Neither enters the comparison
below.

| Metric | Init + Std, A → B | Local Δ % [95% CI] | Arena, A → B | Arena Δ % [95% CI] |
| --- | ---: | ---: | ---: | ---: |
| Wall (s) | 9.10 ± 0.66 → 8.87 ± 0.18 | −2.49 [−7.49, +2.78] | 128.82 ± 4.00 → 131.71 ± 7.11 | +2.21 [−3.06, +7.78] |
| CPU (s) | 47.70 ± 0.47 → 47.27 ± 0.21 | −0.89 [−1.54, −0.24] | 947.97 ± 5.02 → 951.05 ± 9.35 | +0.32 [−0.14, +0.80] |
| Instructions (G) | 83.371 ± 0.002 → 83.369 ± 0.002 | −0.003 [−0.006, +0.001] | 1494.087 ± 0.009 → 1494.124 ± 0.006 | +0.002 [+0.002, +0.003] |
| L2 fills (G) | 2.866 ± 0.033 → 2.709 ± 0.006 | −5.50 [−6.61, −4.36] | 53.682 ± 0.416 → 51.582 ± 0.296 | −3.91 [−4.35, −3.47] |
| Branch misses (G) | 0.683 ± 0.001 → 0.683 ± 0.001 | −0.00 [−0.24, +0.24] | 11.558 ± 0.033 → 11.559 ± 0.015 | +0.01 [−0.28, +0.31] |
| Peak RSS (GiB) | 2.580 ± 0.048 → 2.639 ± 0.071 | +2.26 [−0.20, +4.78] | 8.668 ± 0.342 → 8.594 ± 0.388 | −0.87 [−7.75, +6.53] |

**Keep the prefix version.** The change in [instructions by export](evidence/reuse-exports.csv)
was small even for Mathlib (+0.003% [0.001%, 0.004%]). L2 fills fell
3.91% [3.47%, 4.35%] across Arena. The CPU saving on Init plus Std
did not generalize. The mean wall difference of +2.89 s [−4.02, +9.80]
includes +2.84 s [−3.82, +9.50] of competing work divided by eight.
The time difference remains unresolved. Whole-host memory traffic
changed by +2.50% [−3.61%, +9.00%] and median aggregate RSS by +0.08%
[−1.41%, +1.58%]. Counter coverage was 100%. Both variants matched on
all 278 reports including charged work and managed peaks. The 2,044
generated cases and 168 additional application controls also agreed.

The O2 instruction saving did not carry over to the optimized build. On
Init plus Std, the more visible difference was in L2 line fills. To
distinguish fetching code from reading data, run Init again in
[all six orders](evidence/reuse-fills.csv) of the three images. In
this separate file A is the original `ca8ae07`, B uses prefixes and
C also passes the head row.

| User counter on Init | A → B, % [95% CI] | B → C, % [95% CI] | A → C, % [95% CI] |
| --- | ---: | ---: | ---: |
| L2 lines filled | +5.37 [4.65, 6.09] | −4.60 [−5.36, −3.83] | +0.52 [−0.17, +1.21] |
| L2 code read misses | +13.10 [11.86, 14.35] | −13.03 [−14.59, −11.44] | −1.64 [−3.49, +0.24] |
| L2 demand data read misses | +1.85 [1.24, 2.47] | −0.70 [−1.48, +0.09] | +1.14 [+0.60, +1.69] |

Code read misses track the reversal. They averaged 317.8, 359.4
and 312.7 million per run. The events measure different requests and
need not sum to total line fills. Neither optimized image has a separate
function symbol for the application walk. The
location and size of the resulting machine code also changed. This
experiment cannot separate instruction placement from the effect of
reusing the row.

### How many calls would have to change together?

Compare the [nearest matching call](evidence/reuse-attribution.csv)
in the two worker traces. The prefix version put 24.71% of observed
worker time in `source_miss`. The row handoff put 25.04% there.
[Core occupancy](evidence/reuse-cores.csv) in the latter ranged from
90.41% to 94.22% across the four physical cores, based on both
siblings. [Before the first proof team](evidence/reuse-phases.csv)
the checker lacked runnable work for 36.39–36.46 CPU-seconds. Uncertain
final switches account for the range. These are individual recordings.

Use [Proofiler’s budget calculation](evidence/reuse-coverage.csv)
on the row handoff trace with a 60 s target. Include every sample
whose visible stack contains any selected operation. Count a sample
once even when those operations are nested. This measures a broader
region than the nearest matching call. Hold the remaining work and
9.30 s of observed capacity gaps fixed.

| Calls included with their descendants | Time at 4×, s | Speedup needed for 60 s |
| --- | ---: | ---: |
| Weak head reduction and unfolding | 111.81 | Impossible |
| Definitional comparison | 87.34 | Impossible |
| Inference plus evaluation misses | 58.89 | 3.81× |
| Inference, evaluation misses and comparison | 52.16 | 3.05× |

The filters are `::whnf` and `::unfold_value`, `::defeq_with`,
`::infer_inner` and `::source_miss`, then the union of the last two
groups. For that union, perfect occupancy would still require 2.38×
throughout the selected region. A faster table can affect some of
these samples. Reaching the target requires cutting the cost of entire
recursive judgments. These calculations assume the recorded workload
and call paths stay representative.

## Can the first argument be its own link?

**Yes, under the 16 GiB profile.** The resulting representation used
less resident memory on Init plus Std, but the timing still allows an
8.2% slowdown. Keep the current layout until it wins on time too.

Use the checker from `ad57628` (A) and compare three ways to avoid
building intermediate rows. Run [four paired blocks](evidence/argument-links.csv)
with native O2, tuned mimalloc and automatic workers on the i5-10210U.
Use ABDC, BCAD, CDBA and DACB on each export. Sum Init and Std within
a block and take the larger RSS peak. Changes are percentages with 95%
Student intervals on paired log ratios.

| Variant | Wall | CPU | Instructions | L2 fills | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| B · Last binding | +5.25 [−4.30, +15.76] | +0.97 [−2.05, +4.09] | −0.37 [−0.37, −0.37] | +2.60 [+1.10, +4.12] | −2.29 [−4.87, +0.35] |
| C · Checked call | +6.68 [−3.56, +18.01] | +4.10 [+1.20, +7.08] | +0.71 [+0.71, +0.71] | +8.72 [+5.74, +11.79] | −0.02 [−2.34, +2.35] |
| D · Inline first argument | +3.56 [−0.88, +8.20] | +0.80 [−1.93, +3.60] | +0.52 [+0.51, +0.52] | +0.55 [−0.57, +1.69] | −2.71 [−4.90, −0.47] |

[Count operations separately](evidence/argument-link-counts.csv).
The counter builds matched each timed build's charges.

* **B** keeps just the last untyped substitution in the caller until
  a body needs its own scope. This can answer a direct lookup before
  extending the environment. On Std it avoided 2,653,642 extensions
  and reduced misses in the graph index from 8,025,646 to 7,443,548.
* **C** revisits an earlier checked sequence of two to eight Pi
  binders for the same function type. Check the function again and
  track which previous arguments changed. A domain independent of
  those positions can reuse its value. A checked argument also
  requires the same subject, typed context where relevant, and
  identical expected type. On Std, 4,383,560 of 5,194,613 domains
  survived, but just 736,077 argument checks did.
* **D** uses IDs starting with binary `10` to hold a first argument.
  The storage budget leaves fewer than 2³¹ ordinary cells and fewer
  than 2³⁰ full cells once other live allocations are included.
  A value ID fits in the remaining 30 bits. The second compact link
  recovers the leading bit from its length. A projection or a large
  predecessor can still use a full cell. The 96 GiB build uses the
  two original ranges. For a short call the lookup key includes the
  implicit predecessor, so `f a b c` and `(f a) b c` can share the same
  result after exact verification. On Init, 4,254,737 of 4,523,041
  new sequences omitted their first physical cell. Managed peak
  fell from 1,712,912,116 to 1,644,878,724 bytes. On Std it fell by
  only 5,543,240 bytes.

Each variant passed the unit tests, 2,044 differential cases, 956
focused cases and the 271 exports under 100 MB. D also passed unit
tests with the wider profile. [Work and peak charges](evidence/argument-link-charges.csv)
changed on 40, 92 and 65 of those exports respectively, counting
each variant separately. None of these screens measures full Arena
elapsed time.
