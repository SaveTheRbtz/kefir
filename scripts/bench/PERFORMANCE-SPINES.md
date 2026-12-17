# Smaller application spines and the cost of keeping a graph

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
