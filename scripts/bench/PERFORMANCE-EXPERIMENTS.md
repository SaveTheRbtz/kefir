# Forty ways to remove work from a fresh proof check

**The six scheduling and recovery proposals now have tests on real
proofs at normal limits.** They exposed two changes worth keeping.
[Binary arithmetic](#what-exhausted-the-fermat-workers) reduced work
in three proofs. [Releasing unused input](#can-an-earlier-repair-use-the-memory-of-later-proofs)
let the optimized checker finish the full Fermat file in one pass under
16 GiB. The [comparisons](#which-decisions-change-on-real-proofs)
explain why the general scheduling rules stayed the same.
[Direct Arena measurements](#did-the-fermat-changes-affect-arena-time)
show no resolved time change.

**All 40 directions now have measurements for at least one implementation.**
We kept three changes from the initial review. The [full-suite comparisons](PERFORMANCE-TARGET.md)
estimate a saving of **25.8268 ± 0.0126 billion instructions** across all
278 exports. With other work running on the host, all three elapsed-time
intervals included zero.

* **Compiler training.** Adding polymorphic application chains to the
  synthetic training set helped most exports. The training mix that
  covered the most sampled code did worse.
* **Wide binders.** A bounded worker-local table saved instructions
  and lowered managed capacity on seven libraries. The first version
  increased peak capacity on fourteen exports.
* **Expensive rejections.** Giving the ordinary checker a turn saved
  most on three invalid proofs. Doing so too early made other checks
  repeat work.

[The follow-up](#can-we-avoid-rebuilding-constants) separated reader work
from evaluator lookups. We kept the ordered summary pass and reused the
existing graph index. A [later comparison of compiled signatures](#which-argument-checks-can-a-compiled-signature-share)
led to two more changes. One reuses a verified prefix of arguments.
The other avoids allocating worklists when binding cannot change an
expression. [Tracking their consumers](#where-can-an-application-disappear)
led to a simpler fingerprint for application lookups. We then
[reused the formal parameters](#when-is-it-cheaper-to-keep-the-application)
when resolving a constant. A [mixed-record experiment](#can-a-helper-prepare-the-next-page)
then covered nearly all application rows. The improvement came from
simplifying the stored row. [Universe substitution](#can-a-universe-row-answer-its-own-offset-query)
subsequently removed a scratch map, simplified maximum selection and
reused completed child substitutions. [Tests with sparse and dense
binders](#can-a-binder-reuse-the-existing-path-through-its-environment)
led to a simpler depth test, more reuse of lexical ancestors and
fewer temporary copies. The table below classifies the original
proposals.

The most important unresolved question for the ten-second target is
how to remove work from large libraries. On Mathlib, the [first parallel reader](#can-a-second-core-build-the-input)
completed and kept just 0.37% of application rows on the helper thread.
The newer parser found 99.91% but left metadata to the checker.
The [repair controls](#did-parallel-execution-itself-help) found that cold
serial checks already captured the instruction gain.

**O** numbers refer to the original
architecture review. **K** numbers refer to the comparison with other kernels.
Each row names the mechanism tested and where the evidence stops.
A synthetic test can establish that a path executes. Its benefit on typical
proofs needs a separate measurement.

The [full-suite results](PERFORMANCE-TARGET.md) use the pinned Arena
inputs at `0dd08822`. The [paired screens](evidence/forty-pilots.csv) use the
same exports or separately named controls.
New Intel measurements count retired user-mode instructions. Error bars are two-sided 95% Student intervals.
Capacity deltas without intervals were identical in every repetition.
A minus sign means the candidate used less of the measured resource.

## Which expression evaluations can different binder depths share?

**Fewer calls did not guarantee a cheaper check.** On Std we avoided
2,016,405 entries to the recursive builder, 681,691 graph rows and
204,832 inference misses. The selective version saved 727.48 ± 0.18
million instructions in the O2 screen. Its first optimized build
**added** 110.71 ± 0.11 million. The complete check includes the cost
of finding equivalent expressions.

Consider `f #0 #2` and `f #4 #7`. Each occurrence reads two positions
in the same order. Following [Lojok’s rank compression](https://github.com/pmatos/lojok/blob/87f448c1617508e0eac171552d14ba63a90e42ac/lojok/copies.mojo#L164-L195)
and [capture keys](https://github.com/pmatos/lojok/blob/87f448c1617508e0eac171552d14ba63a90e42ac/lojok/fast.mojo#L3252-L3327),
we asked when those positions actually hold the same values.

* **A** is `5c929ec`. **B** adds one 32-bit representative per frozen
  expression and at most 16 MiB of scratch. A single pass compares
  child representatives and each child’s ranks in its parent. BMI2
  `pext` or a scalar walk extracts the ranks. A table collision loses
  a match when the full descriptor differs. B retains the original environment key
  and only shares multiple captures at identical relative spacing.
* **C** keys the original syntax ID by two to four graph values in
  increasing index order. The 32-byte entry preserves the universe
  instance. Its sentinel differs from value zero. The direct table
  grows to 4 MiB per graph and shares the existing collision guard.
* **D** uses both. A hit can cross unequal gaps. A miss still evaluates
  the original row under its own bindings. Visibility checks precede
  lookup, and an identity substitution cannot certify original syntax.

### How much work did each part remove?

Counts are millions of retired user instructions. The interaction is
`(D − C) − (B − A)`. [Local checks](evidence/lojok-pilots.csv) use four
blocks in ABDC, BCAD, CDBA, DACB order. The [full checks](evidence/lojok-blocks.csv)
use two blocks in ADBC, DCAB order. All [278 verdicts](evidence/lojok-exports.csv)
matched in every run.

| Export | A | B − A | C − A | D − A | Interaction |
|---|---:|---:|---:|---:|---:|
| Std | 32417.64 ± 0.18 | +395.26 ± 0.20 | +741.71 ± 0.07 | +116.41 ± 0.11 | −1020.56 ± 0.14 |
| Cedar | 52682.15 ± 0.22 | +760.16 ± 0.36 | +900.50 ± 0.45 | +266.80 ± 0.31 | −1393.85 ± 0.51 |
| Reachability | 12444.22 ± 0.05 | +4.35 ± 0.07 | +32.46 ± 0.08 | +2.28 ± 0.11 | −34.53 ± 0.10 |
| 8 layouts | 234.781 ± 0.003 | +0.920 ± 0.001 | +0.486 ± 0.003 | +0.415 ± 0.006 | −0.991 ± 0.007 |
| 32 layouts | 259.093 ± 0.001 | +1.419 ± 0.002 | +1.810 ± 0.002 | −2.002 ± 0.003 | −5.230 ± 0.006 |
| 128 layouts | 351.622 ± 0.001 | +2.770 ± 0.002 | +5.286 ± 0.001 | −13.053 ± 0.004 | −21.109 ± 0.004 |
| Arena | 975366.7 ± 11.5 | +6248.4 ± 30.4 | +26317.8 ± 17.5 | +6813.4 ± 4.9 | −25752.7 ± 42.9 |

Each synthetic case uses four pairs of values, each pair appearing
at 8, 32 or 128 different pairs of positions under 48 nested calls. With 128 layouts, D reused 508 of 512
roots across rows. All builds still produced 9,290 graph rows.
Interning already found these duplicates after descent.

The first four columns count events avoided by D relative to A.
The last three count cache hits by the row that wrote the entry.
[Separate counters](evidence/lojok-counts.csv) also distinguish
different rows with the same mask. Replacing a saved bucket hash
with the writer ID and recomputing it on resize (Z) reproduced D’s
event counts, work and managed capacity on all four inputs.

| Export | Requests | Builds | Rows | Inferences | Same ID | Shift | Different gaps |
|---|---:|---:|---:|---:|---:|---:|---:|
| Std | 4,092,010 | 1,996,490 | 394,733 | 132,736 | 2,542,448 | 1,192,120 | 807,635 |
| Cedar | 6,868,380 | 3,219,679 | 560,166 | 206,906 | 3,461,299 | 1,424,716 | 1,092,500 |
| Reachability | 169,382 | 77,206 | 12,376 | 4,719 | 68,757 | 33,811 | 27,646 |
| 128 layouts | 50,824 | 25,424 | 0 | 0 | 0 | 16 | 492 |

### Where did the savings go?

Changes below compare D with A. The first observed thread count above
two estimates worker launch. We sampled every 10 ms on local tests and
every 100 ms on Mathlib in the full suite. Competing jobs make elapsed
time particularly uncertain. Peak RSS is in MiB for individual exports
and GiB for the suite.

| Export | Elapsed s | CPU s | Peak RSS | First team s |
|---|---:|---:|---:|---:|
| Std | +0.30 ± 1.48 | 0.00 ± 0.79 | +98.7 ± 19.2 | +0.55 ± 1.55 |
| Cedar | −0.45 ± 4.95 | +0.71 ± 1.38 | +89.5 ± 187.1 | +0.73 ± 3.64 |
| Reachability | +0.40 ± 2.29 | +0.06 ± 0.67 | −7.1 ± 5.4 | −0.10 ± 0.22 |
| Arena (Mathlib team) | +199.95 ± 1335.05 | +0.63 ± 95.30 | +0.523 ± 1.186 | +16.84 ± 111.73 |

E initializes the representative column in bulk, compares a packed
child pair and drops a multiply that only permuted buckets.
H adds closure sharing to E. It checks lambda versus Pi, domain,
universe instance, use of the binder itself and all captured values
at each body’s own indices. J instead marks repeated shapes in E
and gathers values only for those. M combines H and J.

| Trial | Instructions M | Elapsed s | CPU s | Peak RSS MiB | Managed MiB |
|---|---:|---:|---:|---:|---:|
| Build the column, leave C unchanged | +749.31 ± 0.26 | −2.10 ± 1.28 | −0.43 ± 2.27 | +69.4 ± 39.2 | +37.87 |
| Read the prepared column (D) | −1374.58 ± 0.20 | +0.35 ± 5.97 | −0.38 ± 1.07 | −87.2 ± 154.6 | −84.81 |
| Six values per link with AVX2 lookup vs D | +204.11 ± 0.15 | +0.38 ± 7.83 | +0.04 ± 1.31 | +117.1 ± 47.0 | +168.00 |
| Pack the producer’s key vs D (E) | −262.01 ± 0.10 | −2.60 ± 5.59 | −0.70 ± 0.79 | +69.9 ± 102.5 | +0.00 |
| E vs A | −145.59 ± 0.19 | −1.73 ± 2.88 | −0.11 ± 0.28 | +62.8 ± 100.3 | −12.17 |
| Rename binder bodies vs E | −363.27 ± 0.17 | +1.44 ± 7.37 | −0.17 ± 0.41 | −0.5 ± 96.8 | −8.84 |
| Pack captures only for repeated shapes vs E | −326.43 ± 0.35 | −4.57 ± 12.05 | +0.12 ± 0.39 | −0.3 ± 135.8 | −1.84 |
| Share closure bodies only vs A | −533.27 ± 0.20 | +3.07 ± 8.30 | −0.32 ± 0.33 | +0.3 ± 162.9 | −52.62 |
| E and shared closures (H) vs A | −508.77 ± 0.15 | +0.07 ± 2.58 | −0.16 ± 1.05 | −18.6 ± 94.4 | −21.02 |
| E and selective lookup (J) vs A | −472.05 ± 0.20 | −0.34 ± 7.10 | −0.17 ± 1.20 | −39.1 ± 128.7 | −14.01 |
| Shared closures and selective keys (M) vs A | −727.48 ± 0.18 | −0.04 ± 4.13 | −0.32 ± 1.20 | −43.6 ± 101.3 | −21.42 |
| Indexed long and unrolled short reads vs M | −76.07 ± 0.12 | −3.55 ± 5.51 | −0.34 ± 0.74 | −36.4 ± 47.7 | +0.00 |

These are complete Std checks. The AVX2 version widens each environment
link from 8 to 32 bytes for a six-value permutation window. Faster reads
use the existing lexical display for distant positions and walk just
the gaps between selected nearby values. On Reachability that second
change added 0.037 ± 0.016 million instructions. Managed capacity was
unchanged for both.

In separate single full-suite screens, E, H and M changed instructions
by +1.274, −4.764 and −12.414 billion relative to the first A.
The CSV marks these extras separately. E and D had identical charged
work and managed peaks on every export. For M, Mathlib saved 4.78
billion instructions but required another 398.59 MiB of managed capacity.

On Std, M cut multi-value probes from 8,407,611 in D to 4,786,657.
It reused 222,670 closures across distinct body IDs. In the [first PGO check](evidence/lojok-std-pgo.csv)
of M, before the final collision charge, the change was +0.228 ± 3.993 s, +0.358 ± 0.195
CPU-s and +16.18 ± 115.01 MiB peak RSS. The [Proofiler recording](evidence/lojok-trace.csv)
found 728 of 8,149 reader instruction samples in preparation. Worker
samples fell from 34,414 to 33,845. Inlining changes attribution,
so the release decision uses complete runs.

### What would expose an invalid key?

All four initial builds agreed on 21 accepts and 21 rejections in
each of two layouts. Padding with 2,048 declarations and enough
bytes activated two workers. A forced descent at the original
indices independently reproduced a cross-gap hit. Changing the
argument or the visible frontier prevented reuse.

Tests caught nine mutations including omitting each captured value,
permuting them, omitting syntax or universe, erasing ranks and merging
lambda with Pi. Initially a collision evicted the lambda before the Pi
arrived. Placing them next to each other exposed the bug.

Intel Linux, eight logical CPUs, native code, tuned mimalloc and the
large-cache and short-hash features. O2 uses 16 codegen units without
PGO or LTO. The independent O3 check uses fat LTO, synthetic PGO and
four Std pairs in AB, BA, BA, AB order. Intervals are two-sided 95%
Student intervals on fixed images, paired for changes. Diagnostic
counts and samples come from separate processes.

Local CSV versions A, B, C and D are 4744, 4741, 4742 and 4743.
E, H, J and M are 4773, 4781, 4782 and 4787. Versions 4761, 4772,
4771 and 4774 isolate preparation, wider links and AVX2 on D or E.
Versions 4783 and 4784 change long and short reads. Versions 4785
and 4786 isolate closure sharing and equal spacing. Version 4788
changes both reads in M. Three-way controls rotate ABC, BCA, CAB
and two-way controls rotate AB, BA, BA, AB. Local arm letters
indicate order within each series.

### Did faster capture reads change the release result?

**Faster capture reads saved instructions on Std. The full suite still used more.**
We tested the selective version with a fix to the work charge for
colliding binder keys (B). C also reads nearby captures directly
and uses the existing environment index for longer walks. B and C
charged identical work and storage on every export. A is `5c929ec`.
These labels apply only to this release comparison.

| Intel Linux, three paired [blocks](evidence/shapes367-blocks.csv) | A | C | C − A |
|---|---:|---:|---:|
| User instructions (billions) | 826.7376 ± 0.0038 | 834.4726 ± 0.0010 | +7.7350 ± 0.0034 |
| Elapsed (s) | 170.328 ± 140.533 | 190.834 ± 366.668 | +20.506 ± 226.136 |
| Child CPU (s) | 529.693 ± 10.667 | 538.017 ± 24.517 | +8.324 ± 13.872 |
| Peak RSS (GiB) | 5.989 ± 0.393 | 5.634 ± 0.574 | −0.355 ± 0.450 |
| Median RSS (GiB) | 3.506 ± 1.183 | 3.809 ± 1.641 | +0.304 ± 0.495 |
| First Mathlib workers (s) | 53.38 ± 16.06 | 71.39 ± 62.53 | +18.01 ± 46.93 |

In billions of instructions, B − A was +14.8570 ± 0.0062 and C − B was
−7.1220 ± 0.0037. C saved 21.42 MiB of managed capacity on Std,
where the instruction change was −83.488 ± 0.185 million. On Mathlib alone,
C added 398.59 MiB. Its instruction changes in billions were
+6.24098 ± 0.00401 on Mathlib, +1.00673 ± 0.00081 on CSLib,
+0.52216 ± 0.00028 on Arena Euler and −0.03486 ± 0.00020 on the
other exports together. [All 278 verdicts](evidence/shapes367-exports.csv)
matched on every pass. We kept the existing checker.

Each binary used its own synthetic profile, native O3, fat LTO and
tuned mimalloc. The Std order was ABC, BCA, CAB and the suite order
was CBA, BAC, ACB. Minimum counter coverage was 100.00%.
Intervals describe repeated runs of these images. Builds and other
work ran concurrently. The first observed thread count above two
on Mathlib includes scheduling delay and a nominal 100 ms sampling
interval. Peak and median RSS cover simultaneous suite residency.

### What if we prepare less?

[Three-block O2 screens](evidence/shapes367-pilots.csv) used
ABC, BCA, CAB order. Each row compares fresh checks, in millions
of user instructions. All binaries also matched 21 accepted and
21 rejected controls with varying binder depths.

| Change within each experiment | Std | Reachability |
|---|---:|---:|
| Infer from syntax after refactoring M, still build all arguments | +444.94 ± 0.08 | +173.23 ± 0.01 |
| Then omit values unused by the dependent result | +47.30 ± 0.13 | −3.26 ± 0.02 |
| Compare binder bodies on demand vs `5c929ec` | +1238.98 ± 0.15 | −34.85 ± 0.05 |
| On demand vs preparing body identities once | +1772.19 ± 0.32 | −12.50 ± 0.03 |
| Split the directory and pass into serial partitions | +730.46 ± 0.32 | — |
| Run the same partitions in parallel | −46.52 ± 0.06 | — |

In `terms364` we kept graph values for repeated shapes and used
cached completed type checks separately for other eligible calls.
The first contrast includes the reorganization of M for the release
build. Only the second isolates omitting values. Every argument still
had to type check. The marginal benefit on
Reachability covered little of the cost of the new path.

In `demand375`, a cheap filter chose pairs of binder bodies for an
exact comparison of up to 32 syntax pairs. This saved 19.26 MiB of
managed peak on Std relative to the prepared version. In separate
[Proofiler runs](evidence/shapes367-samples.csv), preparing identities
took 691 of 10,335 reader instruction samples. Comparing bodies
on demand took 3,414 of 42,109 worker samples. Each count comes
from a single trace. The two phases have different sample totals.

In `pair384`, saving the last structural answer at each of 65,536 direct slots
changed the on-demand version by −155.88 ± 0.10 million
instructions on Std. Each 64-bit slot stores two distinct original
IDs, in ascending order for a match and descending order for a failed comparison.
Every match still requires checking the captured values. Compared with `5c929ec`,
the instruction change was +1083.07 ± 0.22 million on Std and
−37.50 ± 0.07 million on Reachability.

In `parts376` we divided one scratch allocation among disjoint
ranges. Across ranges we canonicalized only bound variables.
The serial and parallel versions charged identical work and storage.
Parallel minus serial elapsed time was +2.06 ± 4.49 s. Both cost more instructions
than one directory shared across all rows.

### How many binder shapes should one hash admit?

A lookup can compare two bodies on demand instead of preparing an
identity for every expression. We restricted the hint to bodies with
at most four occupied positions. It includes the head tag, depth,
number of positions and whether the body uses its own binder. These
are filters. Only an exact match can share a closure.

This exposed a scaling problem. Consider many functions of the form
`fun x => cᵢ y` with distinct constants, one common value of `y` and
the same domain. Every function has the same hint. Putting all these
keys in the same bucket requires comparing each new body with all the
previous ones. A limit on the length of one comparison cannot prevent
this.

We kept one candidate per hint. A mismatched candidate sends the
lookup and insertion to the original body key. The control varies
the captured value across the functions while retaining the same
source rows. Each cell subtracts the effect on the control from the
effect on the colliding family, relative to `5c929ec`.

| Functions | Unbounded candidates, M instructions | One candidate, M instructions |
|---:|---:|---:|
| 64 | +0.615 ± 0.024 | +0.028 ± 0.016 |
| 256 | +9.856 ± 0.007 | +0.104 ± 0.021 |
| 1,024 | +159.565 ± 0.004 | +0.416 ± 0.012 |

These [O2 trials](evidence/bodies398-pilots.csv) used three blocks
in ABC, BCA, CAB order. Each padded input includes 2,048 extra jobs
and totals 8 MiB to activate the graph workers. The smaller unpadded
checks exercise a different execution path. Both sizes rejected a
final function with the wrong return type.

Against the original key, the bounded version saved
331.815 ± 0.116 million instructions on Std and
21.160 ± 0.041 million on Reachability. Managed capacity fell by
79.60 and 4.25 MiB respectively. In separate [Std traces](evidence/bodies398-samples.csv),
`same_shape` accounted for 852 of 39,650 worker instruction samples
before bounding the candidates and 343 of 39,667 afterward.
A second version read immediate child ranks for a
richer filter. Reading that extra information added
170.146 ± 0.090 million instructions on Std in `hints393`.

**Why check a shared child?** We deliberately made the matcher
return true for any two identical source slots. This survived the
first test set. In the pair `#2 (#2 #1)` and `#2 (#5 #2)`, the two
right subtrees use their positions in the same order. The left
child denotes the higher rank in the first body and the lower
one in the second. Its ID is identical. This case caught the error.
[Both rank implementations](evidence/bodies398-mutations.csv)
caught all ten injected faults after that addition. We rebuilt the
tests once with BMI2 and once with BMI2 disabled. Only these
diagnostic builds contained injected faults.

In [four optimized Std pairs](evidence/bodies398-std.csv) against
`5c929ec`, the bounded lookup saved 196.610 ± 0.142 million
instructions and 79.60 MiB of managed capacity. The changes in
elapsed time, CPU and peak RSS were +2.70 ± 5.18 s,
−0.47 ± 0.86 CPU-s and −25.54 ± 112.51 MiB. Each image used
native O3, synthetic PGO, fat LTO and tuned mimalloc. The order
was AB, BA, BA, AB. These intervals and the O2 ones above are
paired 95% Student intervals on the measured binaries.

### Can the reader finish an unclaimed input range?

**Letting the reader take work back fixed a long wait. The extra scan
still cost instructions.** We tested one part of
[AITP’s parallel decoding](https://github.com/wogikaze/AITP/blob/7606ef4474c8674187c6ce222af6f9a6baa4c7a5/src/reader/parallel_ndjson.rs#L2710-L2904).
The Linux prototype divides a resident 64 KiB window into two
disjoint ranges. The two scans write application operands directly
into reserved slots in the source arena. The ordered reader admits
the valid prefix and completes a row if its summary was unavailable.
A row can read a finished child from the frozen prefix or from its
own contiguous run. Other dependencies wait for admission.

We charged the scan and reserved 40 KiB for descriptors. All three
versions used the same slots and recorded the same work and managed
peaks on each export. The serial version scans both halves. The
helper version sends the right half to a dedicated worker. With
stealing, the reader is one of two Rayon workers and can execute
that half if it remains unclaimed.

| Fresh Std comparison | Instructions M | CPU s | Elapsed s |
|---|---:|---:|---:|
| Serial scans vs current reader | +1336.55 ± 0.13 | +0.97 ± 1.29 | +5.35 ± 10.73 |
| Helper vs serial scans | +91.23 ± 0.95 | +0.75 ± 2.29 | +9.39 ± 10.18 |
| Stealing vs helper | −93.85 ± 0.49 | −0.34 ± 1.23 | −4.78 ± 3.89 |
| Stealing vs current reader | +1336.06 ± 4.83 | +0.93 ± 0.47 | −2.36 ± 6.94 |

[O2 blocks](evidence/input401-pilots.csv) rotated ABC, BCA, CAB
for each three-way comparison. A separate AB, BA, BA, AB series
compared stealing directly to `5c929ec`. It found the first proof
workers 1.48 ± 0.89 s earlier on Std. On Reachability the change
was +0.005 ± 0.053 s with 51.55 ± 1.07 million extra instructions.
Sampling every 10 ms, we used the first observation above three
threads to exclude the helper. Intervals are paired 95% Student
intervals under competing load.

**What was the reader waiting for?** In two [Proofiler traces](evidence/input401-traces.csv)
we located the reader by its ordered admission samples. Before
the first proof worker started, the helper version spent 24.500 s
waiting, including 23.831 s with the helper runnable but off CPU.
With stealing, the reader waited 0.007 s. Its partner ran for just
0.040 s. Each trace is one observation. Runnable overlap cannot
identify the wait site or predict idle-host scaling.

The [separate row counts](evidence/input401-rows.csv) explain why
we kept the original reader. Of the committed application rows in
the preview, 4,001,904 were ready and 3,868,947 needed repair on
Std. The fractions ready were 50.8% on Std, 49.6% on Cedar and
40.4% on Reachability. A useful successor would need to eliminate
work in the serial scan and ordered admission as well as the wait.

### What did the separate Zen 3 profile find?

One [Windows Mathlib replay](evidence/mathlib414-zen3.csv) used
the exact `f052539` image from the [Arena refresh](evidence/zen3-refresh.csv).
This predates the binding-path change. In a 44,461-sample CPU window,
4,992 samples landed in the context lookup, 3,467 in the graph
directory lookup and 2,045 in the application operand reader.
This ranks sites for investigation. It cannot distinguish fewer
instructions from less waiting on memory. The denominator includes
4,200 samples outside the checker image.

The parser window aligned with scheduler events. The larger CPU
window did not fully align. We used its raw leaf counts only.
Neither window contributes to the release timing series.

### Can record comparison use proposition facts already checked?

The constructor checker already classifies field sorts. In this
O2 prototype, a bit for each of the first 16 fields records whether
the checker proved its sort zero under every universe assignment.
Only nonrecursive records with one constructor and no indices qualify.
Unknown fields still use
the ordinary comparison. After comparing record types and each earlier
data field, the checker can omit the marked projections in structure
eta. It still checks every original argument.

In [four paired blocks](evidence/eta390-probes.csv), 4,096 generated
record comparisons saved 27.906 ± 0.040 million instructions
(4.542 ± 0.007%). Each reconstructed a record with a proposition,
a proof of its parameter, a proof of the earlier field, another
proposition and an implication proof. Both binaries rejected the
wrong proof and declined a separate mismatch in the later data.
Across nine related Arena checks together, the change was
−0.00083 ± 0.00090%. [Full library checks](evidence/links389-pilots.csv)
changed by −2.479 ± 0.111 million on Std and −0.025 ± 0.031 million
on Reachability. We left this mask out of production.

## Which rule bodies follow from the recursor type?

For a single inductive family, the checked recursor type already
describes one function per constructor. Lean calls these functions
the minor premises. For a constructor with no recursive fields, the
rule must take the parameters, motive and minors, bind the fields
and apply its own minor to those fields in order.

Kefir checks that prefix against the verified type, including every
domain. A field type depending on an earlier parameter may change
its de Bruijn index under the later binders. The direct check handles
an unchanged expression ID below the cutoff and the exact shift of a
single variable. A compound shift, different ID requiring comparison,
recursive field or other mismatch returns the current rule and its
successors to the generator. The scope check still runs. The
[controls](evidence/minor286-checks.csv) cover 157 distinct inputs.
The second nullary rule in the Switch fixture must select its own
minor and declare the correct type for it.

**Why stop at a different ID?** Each of 16 synthetic families has
48 fields sharing a closed domain of depth 256. Both inputs contain
two identical copies of the domain. Only the IDs on the rule's
binders change. Repeating structural comparison for each field
cost 70.820 ± 0.027 million extra instructions when the IDs differed.
An early return to the generator reduced the cost to 1.792 ± 0.016
million on the same O2 builds. The independently trained release
build saved 11.072 ± 0.009 million with identical IDs and cost
0.108 ± 0.012 million with separate IDs.

**Why restrict this to recursor rules?** We tried reusing the expected
domain for ordinary source lambdas too. This saved 32.598 ± 0.132
million instructions on Std. A [conversion control](evidence/minor286-annotations.csv)
based on Arena's subject reduction pair changed from rejection to
acceptance when the annotation omitted an intermediate type. Both
reducing the expected type and directly instantiating a dependent
function exposed the difference. The malformed bodies still failed.
This shows a change in the algorithm's verdicts. It does not establish
a soundness failure. We dropped the shortcut.

The [paired measurements](evidence/minor286-pilots.csv) use three
rotations at native O2 without LTO for the structural checks
(3941 control, 4133 structural, 4135 restricted) and lambda experiment
(4192 observes the match, 4191 uses it). The shared-domain release
test uses four pairs (4004 and 4161). Intervals are 95% Student
intervals on the paired changes. The [full Arena comparison](PERFORMANCE-TARGET.md#can-a-checked-recursor-type-save-a-second-construction)
uses the restricted rule check alone.

We also tested descending one path of a compound field type,
limiting total visits across fields to the number of binders.
Against 4135 this saved 56.513 ± 0.208 million Std instructions.
Walking the same path but sending compound types to the full
checker changed the total by +0.116 ± 0.214 million. These are
three O2 rotations of 4135, 4291 and 4292. The extension still
needs a release test.

### Can earlier scope checks overlap proof work?

A separate Std experiment checked groups of declarations in order.
In 4181, each worker could start after its group's scope checks.
In 4182, the same groups all finished before dispatch. Each group
contained up to 64 KiB of job descriptors. A [single trace per build](evidence/minor286-launch.csv)
observed all eight workers in the evaluator. The main thread used
120 ms of CPU after dispatch in 4181 and 1 ms in 4182.

Against 3941, the two variants each used 42.88 MiB more managed
capacity and saved about 17 million instructions. Comparing them
directly over the same three rotations, overlapping the groups
cost 0.430 ± 0.129 million instructions and changed elapsed time
by +0.024 ± 0.356 s. The trace verifies overlap. These runs leave
its timing effect unresolved.

## What does the constructor check already prove?

For a dependent function type to be well formed, each domain must
be a type under the preceding binders. Kefir already used this fact
for the fields of a constructor. It now uses it for the parameters
and the result as well. We compare **every** parameter with the
family's declared parameter. The first parameter requiring conversion
ends reuse, even if normalization has height zero. A nonzero reduction
path also ends reuse. Field locals retain their exact opened types,
and all scope, sort, positivity and index checks remain.

**Why keep the original substitutions?** An early version opened
only the next needed domain. On Std this saved 47.17 ± 0.16 million
instructions at native O2. Combining it with reuse of formation saved
107.60 ± 0.18 million. But opening each domain separately lost sharing.
In a family with 64 fields sharing a long suffix of binders, charged
work rose from 2,595,423 to 2,983,306 and managed peak from 3,491,704
to 4,019,576 bytes. The same two pools of types with disjoint tails
needed 4,019,576 bytes in both versions. Keeping whole substitutions
and reusing formation preserved the smaller peak and reduced the work
charge to 2,595,396.

On Std, reusing just the parameter checks saved 33.20 ± 0.13 million
instructions. Including the result saved 61.13 ± 0.21 million. The
rest of the change avoids a probe past the end of a shared rule
prefix. In isolation that saved 1,328 work units on Std with no
resolved instruction change (−0.045 ± 0.170 million). The release
build saved 52.95 ± 0.15 million overall. On 72 families with
repeated pairs of fields `x : A` and `h : P x`, release savings
were 1.829 ± 0.006 million for four fields and 1.851 ± 0.005 million
for 48. Extra fields carried no extra parameters.

**Other approaches.** In the [Std experiments](evidence/formation275-pilots.csv)
each O2 comparison uses 3941 as its control. Values are changes
in millions of user instructions. The three- and four-image trials
rotated all positions once. Intervals are paired 95% Student
half-widths with fixed images.

| Change | Image | Std |
|---|---:|---:|
| Open individual domains, with and without formation reuse | 3971, 3972 | −107.60 ± 0.18, −47.17 ± 0.16 |
| Reuse formation, parameters only, guard only | 3991–3993 | −61.13 ± 0.21, −33.20 ± 0.13, −0.05 ± 0.17 |
| Reuse a variable under the same prefix, store only | 3961, 3962 | −40.09 ± 0.13, +34.55 ± 0.23 |
| Compare paired binder bodies in syntax, discard the answers | 3981, 3982 | +2,578.11 ± 0.17, +3,104.01 ± 0.14 |
| Specialize fixed subtrees of a mixed program, reread them | 4031, 4032 | +189.36 ± 0.11, +280.81 ± 0.26 |
| Mark a closed operand, also use it, try slot zero instead | 4020–4022 | +184.63 ± 0.09, +460.91 ± 0.08, +655.95 ± 0.12 |

For mixed programs, consuming the fixed inputs saved 91.45 ± 0.25
million instructions compared with installing the program and reading
the inputs again. Preparing the program cost more than that. The same
problem appears in binder comparison. An improvement relative to a
slower control can still leave more work than the shipping checker.

**What can the exported result hide?** The [correctness controls](evidence/formation275-checks.csv)
include 36 cases at widths 4, 16 and 48. We either used identical
domain expressions, reduced the first parameter or reduced the
domain of a predicate in the second. A bad twin changes one field,
parameter or result. All nine originals passed. All 27 twins failed.
Six more cases use an index computed by a lambda. Each twin gives
it an ill-typed argument and makes the corresponding change to the
exported minor. Even a discarded argument must pass its typing check.
[One twin is now a regression test](../../tests/recursor_fields.rs).

**Do newer compilers help?** The [independent training runs](evidence/compiler277-blocks.csv)
used identical Rust inputs at `8992a11`, native O3, fat LTO and
synthetic PGO for each compiler. These are paired changes from
Rust 1.95.0 over three rotations per export, measured separately
from Arena. All arms agreed on the verdict and accounting.

| Compiler | Std instructions | CSLib instructions | CSLib CPU (s) | CSLib elapsed (s) |
|---|---:|---:|---:|---:|
| Rust 1.101.0 | +0.5892 ± 0.0004% | +0.7297 ± 0.0005% | −0.430 ± 0.366 | −0.115 ± 1.087 |
| Nightly 2026-12-10 | +0.7521 ± 0.0007% | +1.0018 ± 0.0004% | +0.019 ± 1.122 | −0.172 ± 0.869 |

Both newer compilers executed more instructions on the two libraries.
The lower CPU cost for Rust 1.101 on CSLib did not resolve into
a change in elapsed time. Keep the original toolchain for these
comparisons.

## What can the next rule or declaration reuse?

**Generated rules.** Several recursor rules start with the same
parameters, motives and minor premises. We tried closing those domains
once, then also reusing the check that opening them gives the actual
local types. Reuse ends at the first different lambda domain, local or
active type. Each constructor still has its own fields, body check and
exported rule match. The [dependent-domain test](../../src/check/environment/validation/inductives/fieldless/scheme/opened_telescope.rs)
caught a variant which resumed matching after a changed parameter.

| Std, native O2 | Change in user instructions (millions) |
|---|---:|
| Close shared domains once (3902) | −105.985 ± 0.233 |
| Also reuse the verified prefix (3901) | −262.098 ± 0.251 |
| Keep the existing universe comparison table (3912) | −184.840 ± 0.123 |
| Add one previous positive comparison to each level instance (3913) | −148.389 ± 0.178 |
| Both universe changes (3914) | −187.352 ± 0.051 |

The [pilots](evidence/rules273-pilots.csv) compare each row with 3880
at `940b242`. Three rotating blocks tested the rule variants, four
tested the universe variants. All intervals here use paired 95%
Student half-widths for fixed images. We kept the existing table.
Adding another four bytes to each instance saved little extra on Std.

In four optimized pairs, 72 families of two, eight and 24 constructors
saved 0.462 ± 0.002, 14.659 ± 0.003 and 150.297 ± 0.020 million
instructions respectively (`rulespg272`). We checked the malformed
final rule, the 64-local boundary, dependent fields and mutual
recursors. Admission now charges temporary vectors before the first
rule in a multi-constructor block. A tight storage budget can refuse
earlier. On 64 small Arena inputs the first probe beyond the
shared prefix cost one to four extra work units. A separate O2 test
skipped that probe and restored the original charges on all 64.
The release results include the probe.

**Universe comparisons.** The [snapshot](../../src/check/environment/kernel/retention.rs)
already owned the level rows, substitution table and normalization
mode. Keeping the exact answers to completed comparisons adds 32
bytes to the header and retains the charged table. A fresh graph can
reuse numeric IDs, so the table must expire with the rows. The test
reuses one ID for a new level and flips both answers.

We checked 4,096 theorems with distinct heads. With two workers,
comparing `max u v` with `max v u` repeatedly saved 54.666 ± 0.005
million instructions.
Using a fresh parameter each time saved 0.806 ± 0.004 million.
Identical operands cost 0.090 ± 0.003 million extra.
Only the repeated case reduced charged work, by 1,301,671 units.
With one worker these small declarations did not reuse the graph.
Repeating the comparison then cost 0.048 ± 0.007 million extra
instructions. Dropping the second parameter from the last comparison
still caused a rejection. These four-pair release controls compare
3901 and 3941 (`universes273` and `universesdual273`).

**What failed on Std?** At O2, deferring operands of typed applications
(3891) saved 580.796 ± 0.149 million instructions over forcing the
same suspensions immediately (3892). It still cost 2,127.989 ± 0.082
million extra instructions and 155.72 MiB more managed capacity than
3880. Comparing a forwarded argument before unfolding its definition
added 67.130 ± 0.115 million for flat calls (3921) and 31.333 ± 0.109
million when it also handled a prefix and extra arguments (3922).
The latter saved 1.588 ± 0.014 million on 2,048 generated matches,
but cost 0.622 ± 0.018 million on near misses. These used three
rotations. Selecting a field directly from an unfolded constructor
(3931) added 324.273 ± 0.091 million on Std and 69.808 ± 0.098 million
on Arena Euler in four pairs. We left these prototypes out of the
[full comparison](PERFORMANCE-TARGET.md#which-checks-can-survive-their-first-use).

## Which schema visits can we skip?

Kefir compares generated declarations with the ones in the export.
The syntax is immutable. The first visit to an ordered pair compares
its outer form and adds every required child to a worklist. Seeing
the same pair again adds no obligations. Only draining the worklist
successfully can establish a match. Failure discards the set. A pair
can now need a larger table before a mismatch. The growth tests
exercise refusal, cleanup and retry.

Identical rows can skip their descendants with one exception.
Ordinary schema checks reject metadata, including metadata below
an identical parent. The stored flag marks those parents. Nested
specialization keys admit identical metadata bytes.

| Std experiment | Change in millions of user instructions |
|---|---:|
| Remember each pair at discovery and remove completion frames | −109.59 ± 0.18 |
| Also skip eligible identical rows | −187.19 ± 0.12 |
| Defer environment links across dependent arguments | +69.31 ± 0.19 |
| Move a displaced context to its neighboring entry | +837.85 ± 0.05 |
| Move it only when that entry is vacant | +443.38 ± 0.07 |
| Skip syntax reads on hits for a closed argument prefix | +78.93 ± 0.25 |
| Skip them only for entirely closed applications | +120.18 ± 0.07 |

The [Std pilots](evidence/schema269-pilots.csv) used a common native
O2 control built from `dfd3ab6` (3830). In table order the candidate
IDs are 3852, 3851, 3841, 3860, 3861, 3871 and 3872.
Three rotating blocks tested each three-way comparison.
Four balanced pairs tested deferred links. Error bars are paired 95%
Student intervals for fixed images. Using a vacant entry lowered the
work charge by 410,882 in all three blocks, yet cost more instructions.

A closed prefix needs no local bindings. For identity universe
substitutions and original terms, its cache key is known before
looking up the syntax row. On seven-argument calls with the first
variable in the last position, using this fact saved 0.810 ± 0.001
million instructions. With the variable first it cost 0.163 ± 0.005
million. Neither version paid for itself on Std.

For the [release comparison](PERFORMANCE-TARGET.md#what-does-a-single-schema-traversal-save),
each generated file declared 72 inductive families with two, eight or
24 constructors. Across four pairs the combined schema change saved
0.609 ± 0.001, 6.415 ± 0.002 and 52.167 ± 0.020 million instructions
respectively. Each negative twin replaced the last rule with the first
branch's result. All three still rejected. The managed peak matched
on all six generated inputs. The `finite269` rows identify these
release runs by image hash. On Std alone the optimized build saved
180.50 ± 0.10 million instructions.

## What is still open?

These categories describe the evidence available for each proposal. Some
shipped changes cover only one type of call or one scheduling decision.

| Evidence | Original | Other kernels | Total |
|---|---|---|---:|
| Earlier changes on the branch | 1–4, 8, 10 | 1, 2, 10 | 9 |
| Adopted after new full-suite trials | 20 | 14, 19 | 3 |
| Other measured prototypes | 5–7, 9, 11, 15, 18, 19 | 3–9, 11, 13, 15–18, 20 | 22 |
| Scheduling and recovery under further study | 12–14, 16, 17 | 12 | 6 |

A measurement of a narrow case leaves broader versions
open. [The follow-up on real proofs](#which-decisions-change-on-real-proofs)
distinguishes running the code from changing a decision. K19 includes a comparison experiment and a
later change to theorem replay. Only the latter shipped. Several proposals affect the same work. Adding
their savings would double-count work.

## Original architecture review

| ID | What changes | Evidence and decision |
|---|---|---|
| O1 | Compile through the consumer | [Field selection](evidence/continuation-arena.csv) is in `e402a2e`. It removes a projection of an exposed constructor. The [demand tests](#which-input-must-the-consumer-read) measure additional fusion. General recursor and comparison fusion remains open. |
| O2 | Reserve a dense application span once | [Batched admission](evidence/continuation-arena.csv) shipped in `c80b292`. K3 separates that gain from parallel construction. |
| O3 | Bound worker array growth | [Keep small graphs contiguous](evidence/binders-arena.csv) and segment the suffix in `9adb0a0`. The [final prefix expansion](#can-smaller-increments-keep-direct-indexing) in `b269087` keeps the same retention weights. |
| O4 | Resume dependent record typing | [Resume from the last field](evidence/evaluator-fields.csv) in `62c8215`. The subject and verification mode must still match. |
| O5 | Preserve expensive graph state | [Selective eviction](#what-survives-a-reset) keeps the structural store and drops or filters its reconstruction index. It cannot rescue a graph whose structural store alone exceeds the quota. |
| O6 | Fuse universe summaries into admission | [Dense application trial](evidence/evaluator-pilots.csv) added 0.4271% [0.4269%, 0.4273%] on Std. The [ordered pass](#can-we-avoid-rebuilding-constants) keeps the column separate and processes runs of inline expressions. |
| O7 | Share open subterms across signature pieces | [Normalized call counts](evidence/evaluator-counts.csv) and [register trial](evidence/evaluator-pilots.csv). Remembering earlier calls added 0.2161% [0.2159%, 0.2162%] on Std. A later [verified prefix](#which-argument-checks-can-a-compiled-signature-share) reuses whole argument checks in `380d233`. |
| O8 | Store just the captured bindings | [Selected arguments](evidence/bindings-blocks.csv) shipped in `83add0d`. Private shared chains saved more instructions but increased 11 managed peaks. |
| O9 | Compare selected fields immediately | [Projection handoff](#which-terms-need-evaluation) gives conversion the two selected operands before forcing either. |
| O10 | Backfill completed alias reductions | [Suffix demands](evidence/evaluator-aliases.csv) led to `3fd3ff4`. Backfill requires successful reduction and preserves programs. |
| O11 | Skip impossible literal arithmetic | [Local-head guard](evidence/evaluator-arithmetic.csv) saved 112 ± 4 thousand instructions on the million-scale example. Its real-proof reach is uncertain. |
| O12 | Wait for the actual producers | [Two GRH dependency sets and one from Fermat](#which-producers-have-to-finish-before-a-checkpoint) cut checkpoint calls but left blocked time unresolved. |
| O13 | Co-locate overlapping cuts | [Moving the same pair in opposite directions](#can-two-overlapping-cuts-share-a-worker) changed the sign of the instruction effect on the Height Conjecture. |
| O14 | Repair independent misses concurrently | [GRH and Fermat](#do-two-private-repairs-benefit-from-running-together) both benefited from overlapping private checks. Some proofs already have cheaper splits. |
| O15 | Split one predicted heavy family | [One suffix exchange](#what-can-run-concurrently) targets the heaviest family with one owner. K13 changes only how the remaining interval is split. |
| O16 | Redistribute reservations deterministically | [Weighting the initial shares](#can-the-checker-keep-the-work-already-verified) added one Fermat miss. [Weighting two workers during repair](#how-many-workers-can-use-one-cut) helped one proof and hurt another. |
| O17 | Resume a verified prefix | [Resuming 43,499 jobs](#can-the-checker-keep-the-work-already-verified) preserved earlier work. A later repair needed space back from unused input. |
| O18 | Compress immutable application operands | [Integrated storage](#which-bytes-matter) elides one predecessor reference and preserves exact wide exceptions. |
| O19 | Share long application prefixes | [Sibling trial](#which-terms-need-evaluation) distinguishes syntax, hash and verified-type reuse. A second trial shares the physical prefix too. |
| O20 | Train on missing execution paths | [Synthetic training](#how-much-does-training-matter) varies the share of higher-order transport and polymorphic axiom formation. No Arena term enters a profile. |

## Transfers from other kernels

| ID | What changes | Evidence and decision |
|---|---|---|
| K1 | Compare with a symbolic signature first | [Direct matching](evidence/signature-blocks.csv) shipped in `3f9f222`. `bc575c1` keeps domain checks when the result needs evaluation. |
| K2 | Prefer the producer’s worker | [Singleton consumers](evidence/names-blocks.csv) shipped in `cda1627`. General transitive placement could trade reuse for longer queues. |
| K3 | Decode once into disjoint final slots | [Page experiments](#can-a-second-core-build-the-input) include serial staging, a new thread per pair, a persistent helper and larger pages. |
| K4 | Keep expensive results after repetition | [Confirmed aliases](#what-survives-a-reset) store closed, monomorphic source and destination names. A fingerprint alone never proves equality. |
| K5 | Intern a frame of arguments | [Interning a frame once](evidence/guarded-pilots.csv) saved 31.92 ± 0.14 million instructions on Std but raised the managed peak 13.53 MiB. [Repeated prefixes](evidence/bindings-share.csv) also expose costs of private chains. |
| K6 | Precompute comparison dependencies | [Per-head masks](#which-terms-need-evaluation) distinguish proof positions from arguments omitted by a definition. |
| K7 | Coordinate growth and retention | [Spill admission](#what-survives-a-reset) checks whether growth plus the next replacement would exceed the same graph budget. |
| K8 | Classify a constant's result sort | [Classification](#which-terms-need-evaluation) covers exact arity and definite sorts. Universe-dependent results keep the original check. |
| K9 | Retain syntax programs across graphs | [Relinking](evidence/signature-linking.csv) saved 142.23 ± 0.19 million instructions on CSLib and added 7.56 ± 0.40 million on Std. The balance depends on the workload. |
| K10 | Remember successful intermediate heads | [Last uncached head](evidence/expect-blocks.csv) shipped in `818f6ee`. |
| K11 | Substitute into a verified beta result | [Result experiment](#which-terms-need-evaluation) tests exact variables and flat results. Discarded arguments must still pass checking. [Direct checking trials](#what-else-could-remove-the-same-work) vary construction and sharing. [The release comparison](#which-changes-survived-optimization) also tests skipping unused operands of typed lambdas. |
| K12 | Reserve capacity before paired repairs | [Fermat](#can-admission-prevent-a-wasted-repair) exposed a pair that only fit separately. Previous job costs predicted it. Worker peaks missed it. |
| K13 | Reduce batch sizes as the queue drains | [Geometric suffixes](#what-can-run-concurrently) use the same two owners as O15. |
| K14 | Recover wide masks only on overflow | [Mask experiment](#which-bytes-matter) compares building the mask with consuming it on the same binders. |
| K15 | Separate structure from mutable memo fields | [Column experiment](#which-bytes-matter) preserves 20 + 12 bytes and the earlier growth and retirement thresholds. |
| K16 | Materialize proof-local syntax near use | [Sealed pages](#which-bytes-matter) use proof-local eligibility hints and unpack on read. The first decode still runs. |
| K17 | Return to conversion at a useful head | [Early meeting](#which-terms-need-evaluation) is separate from the shipped raw recursor guard in `4ff0085`. |
| K18 | Eliminate intermediate recursive tuples | [Projection before tuple construction](#which-terms-need-evaluation) tests the ordinary and graph evaluators independently. |
| K19 | Yield inside a long reduction | [Bounded head reduction](#how-soon-should-a-comparison-switch-sides) gives the opposite side a chance, then permits unrestricted retry. The [serial replay experiment](#when-should-a-second-evaluator-yield) applies this principle between checkers. |
| K20 | Advise selected large mappings | [Translation experiment](#which-bytes-matter) measures backing and page walks and targets Linux's direct mapping path. |

## Can a binder reuse the existing path through its environment?

We used [DuoDiscover](https://arxiv.org/pdf/2610.17184) as a guide
for organizing this round. Independent searches looked at the cost
of finding the selected bindings, keeping a temporary copy and
repeating work in compiled signatures. Each used a common checker
as a control. We crossed the promising versions in one suite run
per executable per block. Where ideas affected the same loop, we
measured their interaction.

A binder carries a bit mask of the outer variables its body reads. To
intern the binder, the checker fingerprints the selected values in
lexical order and compares every selected value on a candidate match.
The distance to the oldest binding and the number of selected bindings
are different costs. The old loop followed one parent pointer for every
position, including gaps. A worker already keeps up to 64 ancestors
in its lexical display, a small circular array of environment IDs.

We tried two ways to avoid repeated walks. One reads the display only
when it covers the request. The other extends it to the oldest selected
binding at widths of eight or more. Eight two-word bindings occupy
64 bytes, the same unit used by the existing single-variable lookup.
On an unrelated path, extending can cost a full walk. On a shared
path, the checker visits just the set bits after filling the missing
suffix. A compiled binder already has a flat argument list.

[One count on Std](evidence/ranges258-events.csv) found 3,672,983
nonempty requests, of which 1,693,423 came from compiled calls.
Of the other 1,979,560 requests, 1,167,592 spanned at least eight
positions. Those accounted for 19,453,798 of 22,919,470 positions.
The display already covered 595,459 of the wide requests.

| Native O2, four paired blocks | Change in millions of user instructions |
|---|---:|
| Std, use a warm display | −50.174 ± 0.075 |
| Std, extend when necessary | −54.968 ± 0.118 |
| Sparse, width 31 | −0.684 ± 0.001 |
| Sparse, width 63 | −1.495 ± 0.002 |
| Dense, width 31 | +0.251 ± 0.001 |

The generated rows use 2,304 binders and the extending version.
Dense bodies still read nearly every value and pay for maintaining
the display. On these controls, increasing the sparse width from
31 to 63 saved another 11.00 ± 0.03 instructions per binder per
position. Activating 30 more slots at width 31 cost 13.99 ± 0.02
instructions per binder per added slot. These are paired contrasts
within this generator.

### Which part of a binding test belongs in the header?

Each 16-byte expression row describes the outer bindings its body
may read. An exact short mask fits in one word. Otherwise the word
gives a range. Free variables and metadata rule out the short test
too. Previously, the boundary between masks and ranges ran through
a 17-bit depth field. We tried two encodings on [standalone Std](evidence/ranges257-std.csv).

| Native O3, synthetic PGO and fat LTO, three rotations | Change in millions of user instructions |
|---|---:|
| Combine the flag test and keep the previous representation | −51.416 ± 0.229 |
| Put the range marker in the high depth bit | −86.084 ± 0.231 |

The second encoding allows one bit test for all three exclusions.
Depths 65,535 and 65,536 still use a range. A marked row whose
low sixteen depth bits are zero has two possible meanings. A bound
variable has depth zero. Every other marked row with those bits has
depth 65,536 because the other leaves of depth zero never need a
range. Tests cover every legal depth and the shared code. This
change leaves application range packing and the resource limit intact.

### Does the fingerprint need a temporary array?

A separate prototype streamed selected values directly into the
fingerprint. When the directory found a possible match, the checker
read the immutable inputs again, stopping at an identical suffix.
It still compared all live positions before that suffix. A compiled
call without a match still had to build a linked environment. The
[paired comparisons](evidence/ranges258-contrasts.csv) separate this
cost from deciding which source to read.

* With a dynamic choice of source, streaming added 75.032 ± 0.081
  million instructions on Std. Specializing the two loops at compile
  time saved 81.107 ± 0.206 million against the same control.
* In three further rotations, keeping the temporary only on the
  compiled path saved 118.130 ± 0.300 million against the original
  and 37.029 ± 0.099 million against specialized streaming.
* Combining specialized streaming with the lexical display saved
  158.466 ± 0.141 million on Std in four blocks. The display alone
  saved 55.006 ± 0.116 million in those blocks.

These builds were exploratory. [Inputs, binaries and observations](evidence/ranges258-pilots.csv)
distinguish O2 from the [optimized suite comparison](PERFORMANCE-TARGET.md).
Every estimate uses a two-sided 95% paired Student interval across
blocks of fixed binaries.

### What changes when the compiler can see the source of the bindings?

[Four optimized Std blocks](evidence/ranges259-std.csv) held the
depth encoding fixed. In millions of user instructions relative to
the linked walk with a temporary array, the display alone saved
192.263 ± 0.171, removing the temporary on the linked path alone
saved 353.762 ± 0.158, and the combination saved 413.816 ± 0.111.
Those gains overlap. Adding the display *after* removing the
temporary saved 60.054 ± 0.068 million. The [full check](PERFORMANCE-TARGET.md)
tested that order too.

A compiled call can still need a linked environment. It retains
selected values with zero in the gaps until the directory answers.
For a linked call, the original chain already contains the necessary
values. Fingerprint selected positions directly. On a candidate match,
compare ordered bindings until they differ or the remaining parents
are identical. A fingerprint never establishes equality. Both paths
charge the same comparison width as before.

### Which compiler work repeated?

A compiled signature can discover that the caller supplied too few
arguments to reach its final domain. Remembering the failed arity
saved 4.116 ± 0.014 million instructions on the partial-call control.
It added 0.548 ± 0.169 million on Std. Scanning the remaining
signature first added 1.314 ± 0.076 million. Reusing a closed
operand by its source slot added 0.351 ± 0.004 million on 512 shared
signatures with eight calls each, and 42.944 ± 0.159 million on Std.
We kept the existing compiler.

### Does a longer graph attempt avoid a replay?

On the 610 kB `magma-list-pair-n21` export, we let the serial graph
attempt run up to the worker step limit. In four O2 pairs it added
25.35603 ± 0.00009 billion user instructions, 4.98 ± 0.24 seconds
elapsed and 786.00 ± 0.17 MiB of peak RSS. Charged work rose by
268,071,634. The seven-element input added 978.368 ± 0.009 million
instructions. GF3 changed by −0.018 ± 0.057 million.

[Instruction samples](evidence/ranges259-routes.csv) on the larger
case still found the ordinary evaluator. At one sample per 400,009
instructions, `eval_inner` had 4,698 samples in the control and
4,645 in the longer attempt. The latter also spent 7,924 samples in
`eval_protected` and 6,826 in `evaluate_source`. We kept the
existing limit. A sampled function includes inlined work.

On the same eight O2 inputs, remembering the last 32 short application
spines by exact expression ID in the ordinary checker increased
instructions every time. The 21-element pair cost 29.793 ± 0.005
million extra. Predecoding the bound variables as well cost
185.253 ± 0.003 million more than the original. The corresponding
Std costs were 73.899 ± 0.095 and 122.731 ± 0.101 million.
Each of these three-block comparisons preserved both ledgers.

GF3 took a different route. In one recording, 3,971 of 10,203
instruction samples landed in the big integer constructor. A separate
[count of arithmetic calls](evidence/ranges259-arithmetic.csv) saw
9,372 multiplications, including 9,260 products made by placing
disjoint copies of the short operand. The median long operand had
607,619 bits and the median number of set bits was 195. The checker
already exploits that sparsity. The count does not separate the
costs of converting, normalizing and allocating the result.

### How many repeated applications could a change of variables explain?

[McBride’s discussion of variable use](https://arxiv.org/abs/1807.04085)
suggests a test. Two terms can use the same values even when their
variables occupy different positions in the surrounding context.
Can we detect those cases cheaply enough to skip constructing one
of the terms?

An observer recorded the most recent flat application to produce a
given graph value in the same worker. It compared different source
slots of the same origin after construction. It allowed the indices
of bound operands to change if their values matched in order. It
also allowed arbitrary universe differences. This deliberately
optimistic test only collected statistics.

| Export and origin | Operands seen | Inside matching calls |
|---|---:|---:|
| Std source | 20,550,103 | 3,592,020 |
| Std template | 8,511,353 | 980,776 |
| CSLib source | 79,273,589 | 14,981,262 |
| CSLib template | 98,532,910 | 20,282,793 |

These are [counts](evidence/ranges260-counts.csv) from one run of
each library. Matching calls can nest. The right column assigns
operands to the innermost matching call first and adds any remaining
work to its ancestors. A lookup before construction has less
information. It must find the earlier source and validate the
universe substitution before reusing anything. It can also miss a
chance to store an intermediate value. The [observer checks](evidence/ranges260-checks.csv)
matched verdicts, charged work and managed peaks.

The direct test remembered one completed typed application per
bucket for the duration of an attempt. It indexed 64 buckets by
depth, capture count and universe instance. A candidate needed the
identical instance. It could differ only by application structure
that decomposed into matching pairs of subterms. A shared closed
source was sufficient for a subterm. Open variables required
identical graph IDs at their actual positions. The bounded walk
stopped after 63 visits. It never satisfied original syntax checks.
One variant (3790) performed the search and discarded the match.
The other (3791) returned the saved result on success. All three
[matched on eleven positive and eleven stale applications](evidence/ranges262-checks.csv).

| Three O2 rotations | Search only | Reuse on match |
|---|---:|---:|
| Unchanged syntax | +0.5409 ± 0.0002 | +0.467 ± 0.001 |
| Shift both variables | +19.929 ± 0.001 | −1.975 ± 0.002 |
| Permute the positions | +17.272 ± 0.002 | −1.799 ± 0.002 |
| Change the inner argument | +26.642 ± 0.002 | +8.194 ± 0.002 |
| Std | +902.751 ± 0.131 | +714.946 ± 0.083 |

Entries are changes in millions of user instructions from the
unmodified pilot. Each generated proof has 1,024 pairs. On Std
the successful matches recovered 187.804 ± 0.165 million instructions
relative to doing the lookup alone. The resulting checker used
more instructions and 3.02 MiB more managed capacity than the
original. We discarded this lookup. A subsequent experiment would
need a cheaper way to select candidates before traversing a tree.

### Is one lookup per captured variable necessary?

An [earlier experiment](PERFORMANCE-TARGET.md#which-argument-positions-does-a-compiled-binder-use)
found that appending complete frames privately saved instructions.
Its worst case duplicated a long shared prefix. We reran the
experiment on the checker that now keeps linked captures in place.

For a compiled binder whose body needs earlier arguments, we already
know the complete sequence when the binder misses. Reserve all its
links together, including zero placeholders. Partial prefixes
need no entries in the graph directory. The binder's original vacant
position stays valid. Two distinct chains may then represent the same
bindings. Only a successful exact comparison can establish a match.

| O2 alternative, original linked list as control | Std instructions, millions | Managed peak change |
|---|---:|---:|
| Append a private frame | −118.160 ± 0.040 | +7.06 MiB |
| Remember the last complete frame | −118.240 ± 0.075 | +7.66 MiB |
| Intern complete frames in the graph index | −61.419 ± 0.133 | +11.06 MiB |
| Keep 32 recently used frames by fingerprint | −109.391 ± 0.119 | +7.03 MiB |

The first three rows use four blocks and the last uses three. In the
last comparison the graph index saved 61.374 ± 0.133 million.
Interning every group had an index cost of its own. A single entry did not preserve
sharing across the calls even on the constant input. See the [paired trials](evidence/ranges258-contrasts.csv)
and [individual measurements](evidence/ranges258-pilots.csv).
The [first controls](evidence/ranges263-checks.csv) and [second set](evidence/ranges264-checks.csv)
use incorrect as well as correct final arguments.

The bounded table uses 32 entries of three words per attempt,
384 bytes in all. Each entry describes the end, length and
fingerprint of a contiguous group. The fingerprint selects a
candidate. Every element must match, even when the fingerprints
are identical. A conflict can evict an entry. The links remain
immutable and valid until the graph is released.

We tested 4,096 calls in groups of 32 per declaration using a single
proof worker. The binder domain changed at each call. Its body needed
the oldest of 24 arguments. The table shows [three release rotations](evidence/ranges265-cases.csv)
against the scalar version. Instructions are changes in millions.
Managed capacity is the change in peak live bytes for the whole
check. Repeated runs of each executable had the same charge.

| Oldest argument | Private | Table | Private bytes | Table bytes |
|---|---:|---:|---:|---:|
| Constant | −3.210 ± 0.006 | −4.706 ± 0.004 | +1,048,320 | +32,512 |
| Alternates between two values | −4.343 ± 0.004 | −4.598 ± 0.002 | +1,048,064 | +65,024 |
| Always fresh | −5.944 ± 0.006 | −5.793 ± 0.004 | 0 | 0 |
| Fresh at the start of each group | −3.109 ± 0.010 | −4.555 ± 0.011 | +1,015,808 | +32,768 |

This measures a tradeoff. When the values always change, reusing a
frame cannot pay for its lookup. With alternating values the table
avoided 983,040 bytes of extra capacity. The [optimized checks](evidence/ranges265-checks.csv)
also rejected a mismatched last argument in each pattern at widths 2
and 24. The [full suite](PERFORMANCE-TARGET.md) determines which of
these effects matters for actual exports.

## Can a universe row answer its own offset query?

A universe such as `succ (succ u)` has base `u` and offset two. On an
immutable row, the first non-successor never changes. We used the free
space in the existing 24-byte layout to store its ID, by packing three
flags into the depth word. Each successor inherits its child's base.
Subtracting the two depths cancels the entire structure below the chain,
including the depth of a parameter's name. Compaction already traces
the chain and now remaps this ID too.

### Which part of substitution costs work?

The [earlier Mathlib profile](evidence/headers243-profile.csv) pointed to
`subst_parametric` and the helpers it calls. A [separate observer](evidence/bases246-requests.csv)
counted 91,493,514 requests. Of 62,719,632 bare parameter requests,
57,588,442 hit the existing substitution table. The 12,597,298 composite
requests included 5,146,489 misses. A frequent operation need not be an
expensive miss.

These are [paired changes](evidence/bases246-comparisons.csv) in millions
of retired user instructions on Std. Negative values favor the change.
The O2 screens use three or four rotated blocks per comparison, with
two-sided 95% Student intervals for fixed images. Compare each change
to the same source (3600) in its own blocks. These are exploratory
comparisons across many candidates.

| Change | ID | Std (millions) |
|---|---:|---:|
| Separate hits from new substitutions and shortcut zero | 3631 | −21.08 ± 0.39 |
| Share each child recursively | 3632 | −103.00 ± 0.09 |
| Store canonical and raw answers together | 3634 | −11.91 ± 0.07 |
| Inline the first eight entries in both scratch maps | 3636 | −0.01 ± 0.11 |
| Skip trivial offsets and zero maxima | 3637 | −74.66 ± 0.06 |
| Scan up to sixteen formals for a bare parameter | 3638 | −1.03 ± 0.09 |
| Store the base and delete the offset map | 3639 | **−161.97 ± 0.05** |

**The recursive prototype failed a scaling test.** It saved
3.9222 ± 0.0018 billion instructions on CSLib in two reversed pairs.
But replacing `u` with `succ^d 0` under `d` nested `max(_, 0)` nodes
rebuilt offset state at every parent. Its excess work nearly quadrupled
when the depth doubled. The [witnesses](evidence/bases246-depth.csv) give
deterministic work charges for accepted and rejected inputs.

| Depth | Original | Recursive | Stored base |
|---:|---:|---:|---:|
| 256 | 1,177,661 | 2,628,214 | 1,167,847 |
| 512 | 1,229,961 | 7,033,917 | 1,216,525 |

The stored base keeps the iterative substitution walk and the exact
structural equality memo. It removes the offset traversal, its worklist
entries, map allocations, probes and cleanup. The release pair agreed
on 54 valid and invalid substitution inputs, 18 more with enough padding
to exercise parallel checking and 64 nested tests through depth 2,048.

### Which inputs distinguish the mechanisms?

In four optimized pairs, 4,096 distinct actual argument tuples with shared
maxima saved 29.604 ± 0.005 million instructions. Diamonds saved
54.363 ± 0.004 million. Plain parameter domains cost an extra
0.017 ± 0.001 million. The Std O2 screen took 53 ± 38 ms longer.
The optimized Std result was −22 ± 95 ms. Use the [full-suite result](PERFORMANCE-TARGET.md)
to judge the release.

**Three other directions remain candidates.** Combining the header
depth and flag test (3604) saved 57.35 ± 0.08 million instructions
on Std. Reusing the first changed operand's verified type after a
matching prefix (3614) saved 26.69 ± 0.15 million. Continuing directly
down the first child in the binding machine (3623) saved 54.83 ± 0.29
million. That last benefit grew with the number of constructors in an
inductive family. Four ordinary application controls each changed by
less than 0.008 million on average. Storing intermediate schema hashes
instead (3624 and 3625) increased the Std count by 78.29 ± 0.29 and
61.91 ± 0.35 million respectively. These separate screens cannot
establish a combined release gain.

### Can maximum selection use the same base?

If two bases are structurally equal, they have the same depth. A
parameter's depth depends on the components of its name, so this also
holds for equal names with different IDs. Once the bases match,
the larger total depth wins. Equal depths select the left row.
Absorption cannot change that choice. A maximum containing the other
operand would contain a proper subexpression equal to itself.

Comparing bases once saved 9.38 ± 0.08 million user instructions on Std
in the O2 build. Moving absorption ahead of the comparison saved
19.90 ± 0.18 million against the same control, but charged four extra
units on a duplicate raw maximum. Comparing depths before absorption
saved 18.26 ± 0.19 million in a separate screen. This version kept
the earlier choice of raw ID on all 129,600 ordered pairs drawn from
360 small levels, including duplicate parameter names, unnormalized
maxima and successors. The test used the preceding ordered rules as
its reference. A finite test does not cover all depths.

### Can a parent use an earlier substitution?

A memo entry here is an exact source level and universe instance
mapped to a completed raw result. A replacement can itself contain
a formal parameter. Applying substitution again to that replacement
would change the answer. The reuse test takes at most one step into
the children, then invokes the iterative walk on the entire original
expression if it lacks a result. Closed children need no entry.

We first tested the following changes relative to 3639 on CSLib.
These are three rotated O2 blocks per comparison. Capacity changes
are exact for these checks. They describe the checker's managed
budget and can differ from simultaneous resident memory.

| Change | ID | User instructions (millions) | Managed peak (MiB) |
|---|---:|---:|---:|
| Separate hits and handle more parameters on the stack | 3641 | −984.53 ± 1.00 | 0 |
| Also insert missing parameters from the parent | 3642 | −4,007.61 ± 0.71 | +3.16 |
| Reuse existing child entries without new inserts | 3643 | −1,960.73 ± 0.51 | +3.19 |

We varied the order of demand to isolate what the cache supplied.
The warm input requests parameters before the corresponding parents.
The cold input omits those separate requests. Each control constructs
4,096 tuples. In four pairs, reusing existing results (3643) saved
65.717 ± 0.012 million instructions on warm and 8.449 ± 0.011 million
on cold. Filling in missing entries (3642) changed the savings to
63.768 ± 0.012 million and 59.590 ± 0.010 million respectively.
Inserting a parameter before discovering that its sibling needs the
general walk can occupy memory without helping the parent.

### What if only an immediate parameter is missing?

A second design resolves a missing parameter into a local variable.
It uses the same bounded duplicate check as an ordinary parameter
request. It never publishes that child into the persistent map. A
third design bypasses child probes altogether, handling only
immediate parameters and closed children. The iterative walk remains
responsible for every nested construction, including allocation order.

In the [optimized screens](evidence/bases246-comparisons.csv), the first
two columns below use separate four-pair comparisons. The library
columns use three rotations of all three executables, each trained
independently. Values are changes in millions of retired instructions.
A positive number means the treatment required more work on that input.

| Treatment | Warm | Cold | Std | CSLib |
|---|---:|---:|---:|---:|
| Resolve missing parameters locally (3649 vs 3648) | +0.794 ± 0.001 | −38.873 ± 0.010 | −41.93 ± 0.14 | −1,456.54 ± 1.10 |
| Immediate parameters only (3650 vs 3649) | +21.962 ± 0.002 | +8.616 ± 0.004 | −3.49 ± 0.10 | +561.07 ± 0.71 |

Reusing existing children reduced instructions on CSLib but increased
its managed peak by 3.19 MiB against the maximum-only build. Resolving
missing parameters locally recovered 37,376 bytes of that increase.
Resolving only immediate parameters recovered the full difference.
This isolates a cost of reusing a constructed child, even with no
extra entries for missing leaves. It does not establish which later
allocation set the peak.

We rebuilt both alternatives after changing one test assertion and
trained each again. In [three new Std rotations](evidence/bases253-std.csv)
against the simpler maximum (3647), local parameter resolution plus
child reuse saved 26.66 ± 0.20 million instructions. The version
limited to immediate parameters saved 30.07 ± 0.08 million. See the
[full Arena comparison](PERFORMANCE-TARGET.md) for the selection.

The two input generators deliberately place an invalid argument at
different positions. Even tests with a shared label can have different
bytes. We ran both sets on every release executable and joined the
[208 directed checks](evidence/bases253-directed.csv) by input digest.
All eight builds agreed on 86 acceptances and 122 rejections, including
the diagnostic code. The two retrained images matched the corresponding
screening image on every work charge and managed peak. The directed
checks include 36 padded cases and 64 nested cases through depth 2,048.
These finite comparisons complement the compaction and raw-ID tests.

The [image list](evidence/bases246-images.csv) identifies all 37
executables. [Individual observations](evidence/bases246-pilots.csv)
include input and executable hashes, run order, counter coverage,
work and managed capacity. The focused comparisons use 961 launches
across 95 input panels. Whole-suite and standalone release replications
are in their own files.

## Can a helper prepare the next page?

On Std, reorganizing the header reduced instruction count. Both
ways of staging input increased it. The [pilot comparisons](evidence/pages242-pairs.csv)
start at `4fd0fde` on Intel. They use native O2 with 16 codegen units
and no LTO. The [image list](evidence/pages242-images.csv) identifies
each binary. Only the rows marked `release` use independent synthetic PGO and fat LTO.
[Separate contrasts](evidence/pages242-contrasts.csv) subtract treatments
within the same blocks.

The [earlier split](#can-a-second-core-build-the-input) rarely guessed a
boundary it could keep. We borrowed the idea of scanning the next batch
while consuming the current one from [simdjson](https://raw.githubusercontent.com/simdjson/simdjson/master/doc/iterate_many.md#threads).
The checker reads into two alternating 64 KiB buffers. The scanner finds
groups of consecutive application IDs and records their operands.
Only the checker knows whether a group starts at the next expected ID.
It validates the span, computes child metadata and publishes rows. The
first line of each page and all unrecognized records use ordinary
admission.

### Where did the extra work occur?

Each row uses three rotations of the same Std export. The table shows
extra instructions in millions, with 95% paired intervals. The last
column isolates the cost of moving the scan to a helper.

| Scan | On checker vs control | On helper vs control | Helper vs checker |
|---|---:|---:|---:|
| Try each new line (3500, 3501, 3502) | +1,234.07 ± 0.34 | +1,242.57 ± 0.63 | +8.50 ± 0.63 |
| Filter candidates with AVX2 (3523, 3503, 3504) | +1,004.70 ± 0.22 | +1,013.02 ± 0.04 | +8.32 ± 0.18 |

The AVX2 filter looks for a newline and a `p` five bytes later.
It calls the full parser on a candidate. The second control includes
the same inlining hints. Changing those hints alone saved 209.27 ± 0.17
million instructions on Std in four O2 blocks. Neither release image
had a separate `app_line` symbol. We left the hints out of the release.

On 2,048 groups of 128 **constant** records, the threaded scan added
41.394 ± 0.001 million instructions against its control. With the
filter this fell to 13.413 ± 0.002 million against its own control.
These streams contain no groups to publish. On **mixed** records the
filtered helper saved 2.44 ± 0.99 ms elapsed over serial staging in
six blocks. On Std the corresponding difference was −14 ± 206 ms.
Against the matching O2 control it was +97 ± 194 ms on Std. The
extra instructions are clear even when the elapsed effect is uncertain.

**Did the ordered checker consume what the parser produced?** A
[separate counting build](evidence/pages242-observer.csv) of the
filtered helper counted the rows published from complete groups.
Each application in the [input totals](evidence/signature-pages.csv)
counts once. The two buffers accumulated private counts through
ownership transfers. These counters were absent from the timing runs.

| Export | Applications | Published from groups |
|---|---:|---:|
| Std | 8,090,565 | 8,083,033 |
| Cedar | 11,659,666 | 11,649,128 |
| Arena Euler | 24,616,109 | 24,590,398 |
| CSLib | 33,833,919 | 33,803,610 |
| Mathlib | 91,561,354 | 91,476,328 |

The checker reused parsed operands for 99.90–99.91% of application
rows on each input. The earlier 0.37% Mathlib figure required a helper
to finish the entire expression including metadata. These count
different work. All five new runs accepted, added exactly 65,541 work
units over the reference and kept the same managed peak. The timed
and counting pilots also produced the same Std report after excluding
build and specification identity. Coverage is high enough to stop
optimizing boundary predictions for this design. Revisit the cost of
storing and consuming the groups first.

**What overlapped?** A scheduling trace initially counted the parser
as a ninth proof worker, placing the first proof at 0.004 s. We [fixed
the role assignment](https://github.com/SaveTheRbtz/kefir-proofiler/commit/a30e3ec)
and replayed the same 52,481 intervals. The first proof worker actually
ran at 3.782 s. The [overlap calculation](evidence/pages242-trace.csv), now
[built into Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/commit/71fc140),
intersects the helper's scheduled intervals with the checker's state
until that first worker starts.

| Std capture | Parser on CPU (ms) | Together on different cores | Together on SMT siblings | Checker ready | Checker waiting |
|---|---:|---:|---:|---:|---:|
| Original scan | 545 | 181 | 56 | 236 | 73 |
| Repeat | 399 | 312 | 61 | 3 | 23 |
| Filtered scan | 259 | 109 | 126 | 11 | 12 |

Each line describes one capture. The repeat shows how much the overlap
can change without changing the program. A wait interval alone gives
no evidence of which lock, file or queue caused the wait.

Both scanners matched the control's final diagnostics on [147 cases](evidence/pages242-checks.csv)
including cuts inside a record, both line endings, malformed references
and depth limits. Each added 65,541 work units on 46 accepted parallel
inputs and 160 KiB of peak managed capacity on 45 of them. The file
runner can replay a failed attempt serially. Matching final diagnostics
cannot establish where the speculative attempt first stopped. We kept
the existing decoder.

### Which part of the row can the reader use directly?

The checker needs two facts before admitting a short application.
Can each child contribute to a neutral term, and does either child
need the checked range path? The [stored header](../../src/syntax/expressions.rs)
now has the entire first key in bits 0–8. Depth occupies bits 15–31.
Taking the unsigned maximum and shifting once yields the larger encoded
depth. Lower fields can only break ties. Encoded depth selects the path.
The range path still decodes both logical depths before comparing them.

Forwarding the most recent row to the next application (3521) cost
62.64 ± 0.12 million extra instructions on Std. Changing the wide path
(3522) saved 20.97 ± 0.10 million. Comparing packed depths in the old
layout (3520) saved 16.17 ± 0.10 million in the same four blocks as a
direct header builder (3524), which saved 112.54 ± 0.22 million.
For release we retained one existing builder and changed the encoding
and maximum operation (3530).

To separate fixed process costs, we generated 20,000 and 200,000 rows
starting with the same 100 bound variables. We subtracted the small
run from the large one in each image, then divided the difference
between images by 180,000. Each [slope](evidence/headers243-rows.csv)
includes the extra input bytes, parsing, admission and exit work.

| Additional input | Release instructions per added application, change |
|---|---:|
| Previous row as function | −7.992 ± 0.017 |
| Two interleaved chains | −7.990 ± 0.009 |
| Previous row as argument | −7.992 ± 0.008 |
| One wide seed among the first 100 rows | −12.000 ± 0.013 |
| All seeds wide | −11.972 ± 0.014 |

The constant-only control saved 1.818 ± 0.001 million instructions
across four release pairs. Its gain rules out attributing the entire
[full-suite change](PERFORMANCE-TARGET.md) to application depth or table
lookups. Other consumers also read the header, and code generation
can change across trained builds.

**Did the processor retire less work?** An initial five-event panel
covered only 50% of instructions and 63% of the front-end event.
We discarded it. Four [smaller panels](evidence/headers243-events.csv)
each recorded user instructions, cycles, retirement slots and one
other event. All 192 observations had 100% PMU coverage. Each panel
used four paired blocks per input.

In the front-end panel the narrow chain retired 8.00 ± 0.06 fewer
slots per extra application and the wide chain retired 13.00 ± 0.10
fewer. Across the four panels the mean savings ranged from 7.99 to
8.17 and 12.95 to 13.01 slots respectively. The count of undelivered
front-end slots moved in
opposite directions, −3.10 ± 1.64 on the narrow chain and +13.67 ± 4.51 on the
wide one. Wide-chain cycles changed by −5.77 ± 8.28 in this panel.
These are task-local events on a busy SMT machine. They do not
establish a change in system-wide stall fractions.

### Can we recognize an old application before constructing it?

An [independent observer](evidence/pages242-producers.csv) remembered
the previous short flat call returning each graph ID. Each call carried
its own syntax, binding context, universe instance and original or
template provenance. The counts [reconcile](evidence/pages242-census.csv)
with the [earlier observer](evidence/force240-calls.csv) on both libraries.
We counted occurrences on single diagnostic runs. These are selected,
disjoint subsets of all repeats.

| Previous result | Std calls | CSLib calls |
|---|---:|---:|
| All repeats | 3,728,941 | 27,164,824 |
| Same syntax and instance, different context key but equal required slots | 260,656 | 861,431 |
| Different syntax, changed operands all bare variables | 1,027,729 | 5,543,389 |
| Both head and operands changed with at least one non-variable change | 419,941 | 9,215,029 |

A two-binding key (3510) covered only 45,092 of the equal-slot repeats
on Std. It added 496.66 ± 0.28 million instructions there. It also
failed the interrupted-descent test. Two early reads exhausted the
work allowance before the checker could mark the bucket that forces
an exact retry. We discarded this version.

Two further experiments kept that protection intact. Looking up an
ordered argument vector by resolved head and arity after resolving
operands (3512) added 783.86 ± 0.11 million instructions on Std.
Testing that vector against syntax before construction (3513) added
another 3,446.66 ± 0.21 million in the same three blocks.

The early test saved 1.101 ± 0.005 million on shifted binders, cost
2.011 ± 0.004 million when a real operand changed and cost 2.496 ±
0.001 million when two paths converged. Even a 16-argument control
that bypassed both mechanisms saved 4.3 ± 0.7 ms of CPU time between
those binaries. That change is close to the apparent savings on all
three short controls. It would be unsafe to credit the timing result
to reuse. We kept the original application constructor.

## When is it cheaper to keep the application?

A [worker trace](evidence/slab238-pebs.csv) repeatedly sampled
`eval_new` and `flat_call`. We followed the application through
argument checking and any later reuse. In the [census](evidence/force240-summary.csv)
a [short flat call](evidence/force240-calls.csv) resolves its operands and interns the result. On
Mathlib 58,685,884 of 103,028,558 such template calls returned an
existing ID. They still resolved 195,765,085 operands.

A [second count](evidence/force240-edges.csv) starts from the resulting graph. Of 210,236,359 logical
operand positions on template-only constant applications, 62,327,590
had no observed read after construction. Counting distinct operands
within each worker graph, the fraction falls from 29.65% to 19.56%.
An ID reused elsewhere may still be essential. Neither count measures
how many operand expressions could be left unchecked. The [diagnostic](evidence/force240-graph.csv)
matched verdicts, charges and the [earlier row counts](evidence/graph3330-rows.csv)
on all five libraries.

**What happens when a second consumer arrives?** These
[paired screens](evidence/pilot240-pairs.csv) used native O2 and 16
code generation units. Entries are changes in millions of user
instructions ± 95% Student half-widths. The last column always
checks the entire Std export. Each row compares two controlled
workloads with that same intervention. The signature controls use three blocks,
the chain controls and Std use four. Each comparison uses fixed binaries.

| Change | One use | Shared or revisited | Std |
|---|---:|---:|---:|
| Delay the type between two matching signatures (3410) | −1.851 ± 0.002 | +2.316 ± 0.006 | +47.45 ± 0.04 |
| Also remember that the producer passed (3412) | −1.319 ± 0.002 | +0.303 ± 0.005 | +167.75 ± 0.20 |
| Check through an unused last binder (3421) | −14.489 ± 0.001 | +14.311 ± 0.002 | +113.44 ± 0.20 |
| Check all unused positions and memoize verified types (3423) | −10.676 ± 0.002 | −0.184 ± 0.002 | +460.61 ± 0.11 |

The first two experiments use 4,096 calls with four operands. The
last two use 512 chains of depth 64. In a third shape, two paths
converge within each chain. The last two treatments gave +22.312 ±
0.002 and −8.261 ± 0.003 million there. They differ in both coverage
and memoization. On Std the latter lowered managed peak by 31.98 MiB
and work charges by 2,406,443 in every block. This is a concrete case
where both deterministic ledgers favor the more expensive program.

**Can the signature answer more questions?** On Std 3,160,892 of
4,365,752 [checks](evidence/force240-checks.csv) of a first or single-word domain already had the
exact verified type. Batching those comparisons (3431) saved
0.913 ± 0.001 million on a generated chain of exact matches but
added 0.5124 ± 0.0005 million when conversion was necessary and
3.43 ± 0.14 million on Std. The existing checker already handles
these hits cheaply. Ending a program at its first uncompiled domain
(3404) or interpreting just that domain (3405) also added instructions
on Std, 13.96 ± 0.13 and 10.11 ± 0.17 million in three blocks.

**What can two universe substitutions share?** In a separate
[shadow table](evidence/support240-misses.csv) a worker looked for
the same source and captured values with identical actual levels for
the one to four parameters used. Among 42,817,745 CSLib template
misses with a nonzero substitution it found 4,758,538 matches across
different substitutions. In 4,734,013 cases the ordinary evaluation
returned the same graph ID. The observer never supplied a value.

Keeping the reader's summary through checking and using a narrower
key for a single parameter (3402) saved 10.09 ± 0.01 million on
the generated two-parameter case with one unused parameter. On
CSLib it added 4,489.73 ± 1.24 million instructions and 91.01 MiB
of managed capacity in three pairs. This treatment changes lookups,
storage and retention together. The census alone cannot predict its
effect.

A smaller change (3441) reused the parameter list that the checker
had already validated for this very call. It saved 18.02 ± 0.11
million instructions on Std and 504.80 ± 0.94 million on CSLib.
Work charges and managed peaks matched the control on both libraries.
This is the change we took to the release comparison.

### Does a second storage location help?

We changed two unrelated lookups. Four Std blocks per comparison
gave the following changes in millions of instructions.

* Adding one unused 32-bit slot per constant (3450) increased record
  size from 64 to 68 bytes, managed peak by 0.75 MiB and instructions by
  19.56 ± 0.22 million. Relative to that larger layout, using the slot
  to find a previously resolved constant with no universe arguments (3451)
  cost another 4.47 ± 0.14 million. Including one and two parameters
  (3452) cost 15.19 ± 0.11 million over the same layout.
* After a successful equality check, the larger ID can store the first
  result in a spare word if it represents an application. Trying the
  other side when only it is an application
  (3460) added 23.31 ± 0.22 million. Also trying it on a conflict
  (3461) saved 2.44 ± 0.24 million, or 0.0070 ± 0.0007%, with
  0.17 MiB more managed capacity. Moving the miss handler out of line
  alone (3462) added 8.43 ± 0.16 million.

All hints require exact identity checks. The two-sided version retains
the comparison premise in both directions. Its instruction saving on
Std remains small and its elapsed interval includes zero.

## Where can an application disappear?

A type inference counter alone makes the opportunity look much larger
than it is. We followed each graph row from publication to retirement
on [five fresh checks](evidence/graph3330-demand.csv). Mathlib created
101,030,169 applications. Of those, 68,269,052 had no successful direct
type derivation. Only 9,112,005 of those also had no visit through the
node or memo accessors. A comparison can succeed by
identity alone. None of these counts establishes that a row is dead.

The observer travels with its owning graph across declarations. A graph
reset or a different worker starts a new identity space. On retirement
we count each row once, including rows from unfinished attempts. Direct
argument checks, provisional types and successful conversions are
separate [events](evidence/graph3330-events.csv). An accessor visit can
come from interning or writing a memo. Conversely, comparing equal IDs
can avoid both accessors. A row seeing only a single verification could
still be an operand that supplied a checked result.

| Export | Applications | No direct derivation | Also no accessor visit | One verification with no observed reuse |
|---|---:|---:|---:|---:|
| Std | 7,292,687 | 4,572,743 | 293,517 | 818,949 |
| Cedar | 9,306,023 | 5,537,300 | 375,433 | 1,247,152 |
| CSLib | 34,096,542 | 21,828,069 | 2,567,385 | 3,230,127 |
| Arena Euler | 19,003,096 | 11,794,610 | 1,277,983 | 1,846,254 |
| Mathlib | 101,030,169 | 68,269,052 | 9,112,005 | 6,780,612 |

Of Mathlib's applications, [45,163,645](evidence/graph3330-rows.csv)
had a constant head and came back from template reads but never from
an original read. They accounted for 210,236,359 logical operands.
Of those applications 29.7 million were themselves operands. Thus
the derivation count alone cannot tell us which rows to omit.
Instead we tried to remove work at a consumer that knows which
arguments it needs.

### Which input must the consumer read?

When a checked substitution reveals a lambda, its body can certify
that a particular argument is irrelevant. The proof is local. The
binding mask must be exact and slot zero must be absent, including
from the domains of later binders. An unknown mask requires the
ordinary read. Unconsumed operands still apply to the result.
Original expressions must preserve and check even discarded inputs.

The [small comparisons](evidence/pilot232-screens.csv) below use
native O2 with 16 code generation units. Each number is a paired
change from the same Rust control in millions of user instructions
with a 95% Student half-width. These intervals measure repeat runs
of the same binaries. They exclude variation from training and
code generation. The release tests use separate builds.

| Intervention | Std | Blocks |
|---|---:|---:|
| Read an operand when its binder needs it | −97.89 ± 0.07 | 3 |
| Discover unused slots first, then keep the old read order | −56.10 ± 0.11 | 4 |
| Consume exposed lambdas until the remaining suffix is empty or the head changes | −46.92 ± 0.17 | 3 |
| Force a final compiled projection on an explicit normal form request | −64.88 ± 0.07 | 4 |
| Fold dependent Pi levels directly | +5.78 ± 0.21 | 4 |
| Use checked arguments in place of a Pi environment | +94.45 ± 0.12 | 3 |
| Check an original application under a lambda directly | +246.59 ± 0.08 | 4 |
| Reserve a closed context key | +70.71 ± 0.09 | 4 |
| Also probe before reading original syntax | +551.61 ± 0.14 | 4 |
| Also probe before reading templates | +758.49 ± 0.05 | 4 |

Two controls help explain why the first result does not justify
the third. In a generated proof with 512 sites and 48 wrappers on
a discarded argument, reading only demanded operands saved
15.788 ± 0.001 million instructions. Changing the body to require
the argument gave +0.002 ± 0.002 million. Both malformed versions
were rejected. In another proof, returning the same identity
function at 128 different call sites made a repeated suffix
available for reuse. Skipping its application removed a useful
memo key. At depth 128, independent suffixes saved 14.389 ± 0.001
million instructions. Repeating a suffix cost 2.540 ± 0.002
million more. The extra work charge rose from 8,380 to 83,056 to
1,113,280 as depth grew from 8 to 32 to 128.

### Is the cost in finding a row or computing its key?

Giving additional graph nodes a direct slot after their newest
child saved storage but added instructions. On Std the variant for
variables, synthetic functions, lets, projections and ascriptions
added 85.82 ± 0.08 million. The one for captured lambdas and Pis
added 296.32 ± 0.16 million. Folding each application operand once
and including arity before the final mix saved
122.40 ± 0.14 million. It preserves the same owner and still
checks every matching candidate by head, length and ordered operands.

[Probe counts](evidence/groups232-hash.csv) on Std, Cedar and CSLib
separate placement from computation. A group contains eight tags
and eight IDs. These are census counts from one run per build on
each input. The counters were absent from timed builds.

| Application directory | Previous | Single fold |
|---|---:|---:|
| Lookups | 50,973,122 | 50,973,122 |
| Groups per lookup | 1.038265 | 1.038061 |
| At least eight groups | 6,999 | 7,145 |
| At least sixteen groups | 117 | 92 |
| Maximum groups | 33 | 24 |
| False tag matches | 33 | 37 |
| Extra charged argument scans in the directory | 0 | 0 |

The mean changed by 0.0002 groups per lookup. The two tail measures
moved in opposite directions. We found no evidence for a general
reduction in clustering. These counts do not bound the cost of a
deliberately colliding input. The planted-collision test requires a
permutation of the same operands to miss even with the exact same
fingerprint.

### Why did a smaller index raise the peak?

The alternative constant index stored an invertible permutation of
the full 32-bit key in its tag. Its O2 prototype saved 42.62 ± 0.18
million instructions on Std. The production candidate separated the
counters and restored the original minimum allocation. With PGO and
fat LTO this version [added 50.01 ± 0.17 million](evidence/canon232-std.csv).
Both implementation and compilation changed, so we cannot attribute
the reversal to the compiler alone.

Across [four full pairs](evidence/canon232-blocks.csv) it saved
0.3592 ± 0.0012 billion instructions out of 913.5530 ± 0.0026.
The paired changes in elapsed time (+1.19 ± 4.65 seconds), child
CPU (−2.35 ± 12.61 seconds) and peak RSS (−0.047 ± 0.415 GiB)
were unresolved. [Per-export counts](evidence/canon232-exports.csv)
show savings of 417.69 ± 1.21 million on Mathlib and 203.75 ± 0.63
million on CSLib. Arena Euler added 138.78 ± 0.20 million.

[Managed peaks](evidence/canon232-charges.csv) fell on 54 exports
and rose only on Mathlib. The only work charges that changed were
Mathlib and CSLib. A smaller table also changes how much of a graph
fits under its retention ceiling. To isolate this effect, a separate
diagnostic kept charging the actual allocations but used the old
table weight in the retention decision.

| [Single checks](evidence/carry232-weight.csv) | Work change | Managed peak change |
|---|---:|---:|
| Mathlib, new weight | −10,568,275 | +4.62 MiB |
| Mathlib, old weight | 0 | −5.38 MiB |
| CSLib, new weight | −78,171 | −4.02 MiB |
| CSLib, old weight | 0 | −8.88 MiB |

Restoring the previous weight recovered the original work charge
exactly. This control establishes an effect on work charged. It
does not separate all the causes of the instruction change. We kept
the existing constant index given the small overall saving, the
regressions on several libraries and the increase in the largest
managed peak.

### Which worker set the peak?

Reading typed operands on demand reduced charged work on both
Std and Cedar. Their managed peaks rose 1.85 and 23.67 MiB.
We recorded [each worker's peak](evidence/high232-workers.csv),
the declaration active then, and its capacity at entry, before
the allocation and after it. The sum of eight worker peaks plus
the parent's reservation matched each reported peak. These are
budget values. Workers can physically peak at different times.

Cedar's worker 2 accounted for +24.70 MiB. The new peak was 18
jobs later in its queue. The worker already had 24.65 MiB more
live capacity at entry to the new peak job. The allocation that
set the peak shrank from 64 MiB to 32 KiB because the expensive
growth had already happened earlier in the same job.

| Cedar, worker 2 | Control | Read on demand |
|---|---:|---:|
| Job | 74,981 | 74,999 |
| Rows at entry | 2,097,075 | 2,096,780 |
| Rows at exit | 2,097,201 | 2,097,286 |
| Rows beyond the 64 MiB boundary | 49 | 134 |
| Row capacity at exit | 128 MiB | 128 MiB |

### Can a typed application remember its syntax across substitutions?

A separate O2 test kept the head and up to 13 source operands in a
64-byte entry, keyed by the entire source ID. No evaluated value or
judgment entered the table. We allocated 4,096 entries only after
the direct context table reached its maximum size. Every use still
resolved the current bindings and universes.

On Std, writing those entries without consulting them added
217.84 ± 0.07 million instructions. Reading them reduced that penalty
to 64.48 ± 0.04 million. Predecoding bound variables as well brought
it down to 52.33 ± 0.08 million. On CSLib that last version added
1,012.12 ± 0.26 million in two reversed blocks. Both the cost of
populating the table and the cost of consuming it belong in the
comparison. The experiment used capacity that also counted toward
retention, so it measures the complete policy.

### Which changes survived optimization?

All four [release builds](evidence/scale236-blocks.csv) used native
O3, independent synthetic PGO, fat LTO and the same allocator and
automatic worker settings. A is the Rust source at `380d233`.
B changes the fingerprint (`6acb150`), C reads typed arguments
on demand and D combines both. The four blocks ran ABDC, BCAD,
CDBA and DACB. Every run matched 162 accepts and 116 rejects.
Values are paired changes from A with 95% Student half-widths.

| Release change | Std (million instructions) | Arena (billion instructions) | Arena elapsed (s) |
|---|---:|---:|---:|
| B, fingerprint | −65.05 ± 0.25 | −1.7337 ± 0.0018 | −0.44 ± 10.55 |
| C, read on demand | +19.88 ± 0.19 | +1.5916 ± 0.0026 | +1.60 ± 4.91 |
| D, both | −44.86 ± 0.24 | −0.1295 ± 0.0044 | −0.35 ± 11.06 |

The fingerprint helped under both evaluation orders. Adding it to C
saved 1.7210 ± 0.0026 billion instructions. The interaction, computed
as D − B − C + A in each block, was +12.61 ± 1.09 million.
On the discard fixture the optimized C still saved 11.352 ± 0.004
million instructions. It added 0.258 ± 0.002 million when the
argument was needed. On the whole suite it saved 26,355,372
logical work units while executing more instructions. We kept B.

All work charges and managed peaks matched between A and B.
[C](evidence/scale236-C-charges.csv) and [D](evidence/scale236-D-charges.csv)
each changed accounting for 99 exports compared with A. Their
managed peaks matched each other. The only differences between
C and D were three work units on Mathlib and twelve on CSLib.
[Separate counters](evidence/groups232-beta.csv) reproduced those
differences exactly. In C, matching tags led to extra comparisons
of three operands on Mathlib and twelve on CSLib. In D those
counts were zero. The checks of adjacent graph rows charged
identical amounts. A fingerprint can affect the cost of resolving
a collision, even though a match still requires all the operands.

The single-argument version of lambda fusion restored the original
work charge on repeated suffixes at depth 128. On Std this narrower
rule cost 32.05 ± 0.19 million more instructions in three O2 blocks.
Directly folding the sorts of a telescope of 48 Pis also had a
sharing cost. On 512 sites with distinct inner telescopes it saved
67.687 ± 0.002 million instructions. Reusing the same telescope
added 22.525 million (95% half-width below 0.001 million) in four
pairs. Both builds declined the malformed variants with
`support.semantic`. Neither of these declines counts as a rejection.

### Can smaller increments keep direct indexing?

The two peak jobs on Cedar crossed the last contiguous doubling
by fewer than 150 rows. The first trial moved the segment boundary
from 128 MiB to 64 MiB, using 16 MiB segments. A second trial
charged that actual capacity to the retention heuristic too.
A third moved the boundary all the way to 16 MiB. The first and
third kept pricing every retained graph at its original logical
power of two. This preserves the work charge even when the array
layout changes.

| Cedar, four O2 blocks | Million instructions | Managed MiB | Work charge |
|---|---:|---:|---:|
| Segments after 64 MiB, original weights | +110.52 ± 0.18 | −144.00 | 0 |
| Segments after 64 MiB, new weights | +106.62 ± 0.24 | −127.56 | −26,167 |
| Segments after 16 MiB, original weights | +2,085.87 ± 0.17 | −176.00 | 0 |

Keeping the same prefix and giving the last doubling a single
intermediate capacity improved the trade. A 64 MiB array grows to
80 MiB. If the declaration needs more than that, it finishes the
original doubling to 128 MiB. The prefix still has one index
operation and the existing suffix still grows by segments. The
extra copy, even if every growth moves the array, is smaller than
the final prefix. Cumulative copying remains below twice the
reserved capacity. Smaller prefixes that would gain no space keep
their original growth sequence.

On Cedar without the fingerprint change, four paired O2 comparisons
gave the same 144 MiB saving with +2.26 ± 0.19 million instructions
and no change in work. [Four release pairs](evidence/slab238-blocks.csv)
with the new fingerprint measured this expansion alone. The cost
was +4.05 ± 2.40 million instructions out of 911.82 billion, or
+0.000444% ± 0.000264%. [Standalone Std](evidence/slab238-std.csv)
added 0.158 ± 0.155 million instructions. The [per-export totals](evidence/slab238-exports.csv)
include checks that never reach this growth boundary. The new
retention calculation is present for those checks too.

The [only managed peak changes](evidence/slab238-charges.csv)
were −144 MiB on Cedar and −48 MiB on Arena Euler. All work charges
matched. We looked separately at [RSS by process](evidence/slab238-resident.csv)
by sampling Linux VmRSS every 100 ms. The sampled peaks changed by
+30 ± 116 MiB on Cedar and +8 ± 135 MiB on Arena Euler. The peak
sum across all active processes changed by +0.047 ± 0.451 GiB.
An untouched part of a reserved array need never become resident.
The capacity savings give the checker additional budget headroom.
A reduction in physical memory remains unproven.

Background CPU service changed by +103 ± 444 seconds between
arms. The time change of +14.86 ± 57.30 seconds and child CPU
change of +16.95 ± 34.34 seconds do not resolve the effect on
either clock. We repeated the [complete comparison](PERFORMANCE-TARGET.md)
against the original control, including both changes.

### Does the memory result persist when each export runs alone?

The [peak snapshots](evidence/slab238-overlap.csv) of concurrent
checkers can include different inputs in each arm. We ran Cedar
and Arena Euler one at a time, in four further AB, BA, BA, AB
pairs per input. Both sides used the same fingerprint. This time
we measured the child's Linux `ru_maxrss` high water mark.
The [standalone comparisons](evidence/pilot232-screens.csv)
are the two rows marked `private239`.

| Export | Managed peak (MiB) | Peak RSS (MiB) | Million instructions | Elapsed (s) |
|---|---:|---:|---:|---:|
| Cedar | −144 | +5.98 ± 31.69 | +0.286 ± 0.102 | −0.142 ± 0.646 |
| Arena Euler | −48 | −7.75 ± 42.22 | +0.259 ± 0.337 | −0.046 ± 0.062 |

The budget savings repeated in every pair with identical logical
work. Neither RSS interval excludes zero. That leaves the physical
effect of this change unresolved, including whether it contributed
to the higher concurrent peak in the combined comparison.

## Which argument checks can a compiled signature share?

Consider applying two functions of type `∀ A B : Prop, A → B → A`.
Each receives a proposition `A`, a proposition `B` and two proofs. If
the second call changes `B`, its last proof must establish the new
proposition. Repeated proof IDs alone cannot justify skipping that check.

The [program](../../src/check/environment/kernel/dag/program.rs) can
use a simpler rule. A compiled Pi belongs to an exact graph type. Keep
the offset of its last verified argument list. From left to right, as
long as the graph IDs match, the earlier arguments that instantiate
each domain match too. Resume checking at the first differing operand.
Finish all domains and the result before publishing the offset. A nested
invocation can replace it. Failure cannot publish a partial check.
Conversion-only lookups never write it. The graph owns both the code and
its immutable edges, so the offset expires when the graph does.

### What paid for the lookup?

We varied which earlier judgments the signature could reuse and
measured the [same Std input](evidence/prefix230-screens.csv). These
are changes in millions of user instructions, with two-sided 95% Student
intervals across four O2 blocks per comparison.

| State saved per program | What the next call reuses | Std change |
|---|---|---:|
| Span and result | Prefix and compatible result | −165.71 ± 0.21 |
| Span | Prefix alone | −162.49 ± 0.08 |
| Span and result | Compatible result alone | +47.72 ± 0.12 |
| Per-domain masks, span and result | Arguments whose dependencies match | +69.94 ± 0.18 |
| Same masks and writes | No hits consumed | +426.26 ± 0.14 |

The last two rows use a separate rotation against the same control.
They show why the more precise approach lost. It could skip checks
across a gap in the arguments, but maintaining and probing its masks
cost more than the work it avoided. The one-word version has a limit
too. Across four release pairs of generated proofs with 2,048 calls,
it saved 0.297 ± 0.004 million instructions with a shared prefix,
added 0.283 ± 0.001 million with a gap and added 0.348 ± 0.002 million
when the intermediate arguments changed. All three families rejected
the variants with an invalid proof or a stale dependency.

The [three-way full comparison](evidence/prefix230-blocks.csv) used
`edbdcb7` as A. B added the span and result, saving 1.5475 ± 0.0047
billion instructions. It raised eleven managed peaks, including 19.41
MiB on Mathlib. C instead skipped allocation of the binding traversal
and result vectors when the validated root was already unchanged. It
kept all 278 managed peaks and saved 80.9 ± 1.3 million instructions.
The 206,930 fewer charged work units correspond to 103,465 pairs of
avoided vector growths. The [work and peak records](evidence/prefix230-charges.csv)
list only changed exports.

The final comparison (`span228`, `31a39c5` versus `380d233`) isolates adding
one word per Pi program to C. It saved 1.7129 ± 0.0013 billion instructions across
the suite. Actual process residency and the checker's capacity
accounting moved differently. Peak simultaneous RSS fell by
0.181 ± 0.124 GiB. Managed peaks rose on nine exports, most on CSLib
(+11.93 MiB), and fell on five. Work charges rose on 100 exports and
fell on two. Even a hit pays for the lookup and all potential argument
comparisons. Each arm reproduced its charges in every block.

### Can a compiled check finish with the type it already inferred?

Of 49,931 [Proofiler samples](evidence/consume468-samples.csv) of worker
instructions, 12,950 fell in `eval_new` and 4,116 in `derive_uncached`,
including their inlined code. One full run at `fab8489`
sampled every 13,000,009 user instructions and 18,000,041 user cycles.
A [separate counter build](evidence/consume468-census.csv) counted
2,696,354 flat argument domains that needed construction on Mathlib.
In 2,612,481 cases the program already had the verified intrinsic type.

[The program](../../src/check/environment/kernel/dag/program.rs)
now passes that type directly to conversion. A domain can still require
a lambda to be checked against it. An expectation for the result cannot
serve as an argument's type. A provisional type still requires verification.

| [Std experiment](evidence/consume468-std.csv) | Arm | Change in million instructions |
|---|---|---:|
| Use the verified argument type directly | 462 B | −21.979 ± 0.202 |
| Change the direct cache to return a sentinel and specialize its key | 462 C | +61.983 ± 0.204 |
| Also consult completed term equations in B | 462 D | −27.037 ± 0.186 |
| Emit variable operands without a recursive compiler frame | 465 B | −11.446 ± 0.096 |
| Forward arguments through the last compiled call | 465 C | −46.908 ± 0.056 |
| Resume an unfinished signature from its last complete prefix | 465 D | +25.376 ± 0.033 |

Both groups use the same A control and four rotations (ABDC, BCAD,
CDBA, DACB). We ran 462 B on [all 278 exports](evidence/check466-exports.csv).
It preserved every work charge and managed peak. The extra equation
lookup changed both on Std and needs a separate whole-suite check.

| [Fresh Arena checks](evidence/check466-runs.csv) | `fab8489` | Direct conversion | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 815.4434 ± 0.0013 | 815.0911 ± 0.0016 | −0.3523 ± 0.0016 |
| Elapsed (s) | 95.20 ± 3.59 | 104.04 ± 30.35 | +8.84 ± 32.43 |
| CPU (s) | 511.77 ± 6.48 | 511.31 ± 7.09 | −0.47 ± 12.60 |
| Peak RSS (GiB) | 5.831 ± 0.518 | 5.620 ± 1.235 | −0.211 ± 1.673 |
| Median RSS (GiB) | 3.863 ± 0.248 | 3.795 ± 0.102 | −0.068 ± 0.323 |

Four blocks ran AB, BA, BA, AB with 162 accepts and 116 rejects
per run. Both series used native O3, synthetic PGO, fat LTO, tuned
mimalloc and automatic proof teams on eight Intel Linux CPUs. Three
foreground and five idle file slots served the pinned 3.1 exports.
Intervals are two-sided 95% Student half-widths for fixed executables.
Host work including concurrent builds ranged from 179 to 537 CPU-seconds.
The change in instructions is clear. Elapsed time and simultaneous
RSS remain uncertain.

### How much does the compiler save on its own?

A [Mathlib counter run](evidence/consume468-census.csv) found 105,718,925
visits to the substitution compiler, including 59,558,562 variable
references. A variable needs one operand word. Emit it in the caller,
charge the visit and logical step, and keep the recursion guard around
compound terms and closed evaluation. The compiler can pass the
already fetched row to the closed evaluator.

We also tried forwarding remaining arguments into the final compiled
application. This avoids interning an intermediate call. A lambda must
consume its original arguments first, and every source argument still
requires checking. Forwarding helped Std but lost on the full suite.
The [second series](evidence/leaf473-exports.csv) isolates the compiler change.
The first three rows below show successive changes. The fourth row
starts again from the control, and the fifth builds on the fourth.

| Change | Billion user instructions | Elapsed (s) | CPU (s) | Peak RSS (GiB) | Median RSS (GiB) |
|---|---:|---:|---:|---:|---:|
| Forward arguments | +0.3815 ± 0.0012 | +7.36 ± 17.09 | +2.76 ± 5.02 | +0.313 ± 0.426 | −0.051 ± 0.244 |
| Add the compiler change | −0.8279 ± 0.0025 | −7.46 ± 30.98 | +8.23 ± 9.79 | +0.153 ± 0.155 | +0.187 ± 0.327 |
| Size teams by file bytes | −2.4690 ± 0.0013 | +18.31 ± 53.74 | −8.53 ± 16.17 | −0.044 ± 0.184 | +0.551 ± 0.635 |
| Compiler alone | −0.8291 ± 0.0013 | −12.04 ± 30.97 | −6.03 ± 42.24 | −0.205 ± 0.537 | −0.060 ± 0.667 |
| Split other foreground slots evenly | +1.1209 ± 0.0020 | +4.70 ± 24.03 | +3.43 ± 41.74 | +0.336 ± 0.136 | +0.289 ± 0.237 |

The compiler alone saved 871.24 ± 1.78 million instructions on Mathlib
and 323.01 ± 0.60 million on CSLib. Across `perf/`, the total
rose by 261.84 ± 0.08 million, including 122.36 ± 0.01 million on
`magma-list-pair-n21` and 81.18 ± 0.01 million on `ite-taken-branch-bad`.
Work charges and managed peaks matched on all 278.
The [four Std pairs](evidence/leaf473-std.csv) gave −11.397 ± 0.083 million instructions.

We kept only the compiler change from these trials. Both scheduling
policies left the largest file at full width. One used
the ceiling of CPU count times file size divided by the largest size,
with at least two workers for eligible files (8 MiB or more). The other
allowed one CPU for the largest reader and divided the remaining seven
by two, rounding up to four workers per other foreground slot.
Neither changed standalone checking.
[Time from Mathlib finishing to the last file](evidence/schedule476.csv)
changed by +15.02 ± 29.05 s for the first policy. Mathlib finished last
in all six runs of the second policy and its control.
A smaller aggregate instruction count can still leave one file running
after all the others finish.

Both series start at `768ac58`. In the [first](evidence/tail470-runs.csv)
the [per-export columns](evidence/tail470-exports.csv) follow A control,
B forwarding, C both changes and D proportional teams with C. Orders
were ABDC, BCAD, CDBA, DACB. [Std](evidence/tail470-std.csv) used
ABC, BCA, CAB. The [second](evidence/leaf473-runs.csv) uses ABC, BCA,
CAB with A control, B compiler alone and C evenly split teams with B.
Each run checked all 278 fresh exports, with 162 accepts and 116 rejects.
Settings match the direct conversion test above. Changes use paired
two-sided 95% Student intervals. These are contended samples with
20 to 647 CPU-seconds of other host work per run.

### How fast are the two changes together?

We ran [four direct pairs](evidence/direct479-runs.csv) in AB, BA, AB, BA order
on eight logical Intel CPUs. Both images used the same optimized build
settings as above. We checked the fresh 278-export suite without
`perf`, sampling, tracing or competing builds. We left background
activity uncontrolled. Other processes used 0.11 to 0.20 CPUs on average
during individual runs.
Mathlib finished last in all eight runs. Both images reproduced the
verdicts, work and managed peaks of their counter runs. The tables
report two-sided 95% Student half-widths for fixed binaries.

| Direct run | `fab8489` | `75feaa4` | Paired change |
|---|---:|---:|---:|
| Full suite (s) | 63.92 ± 1.13 | 63.95 ± 2.00 | +0.04 ± 2.33 |
| Mathlib (s) | 63.92 ± 1.13 | 63.95 ± 2.00 | +0.04 ± 2.33 |
| Std (s) | 5.566 ± 1.543 | 6.209 ± 3.166 | +0.643 ± 3.844 |
| CPU (s) | 475.14 ± 7.34 | 474.42 ± 9.28 | −0.73 ± 7.30 |
| Other host work (CPUs) | 0.13 ± 0.06 | 0.16 ± 0.08 | +0.03 ± 0.07 |

We could not resolve a wall-time change. Separate counter runs gave
815.4434 ± 0.0013 billion user instructions
[before](evidence/check466-runs.csv) and 814.2627 ± 0.0013 billion
[after](evidence/leaf473-runs.csv). Those endpoints come from different
series. The paired experiments above isolate each change.

At the measured processing rate, even perfect use of eight CPUs would
take 59.30 ± 1.16 s for the new build. Its average occupancy was
7.42 ± 0.15 CPUs. The [three counter runs](evidence/schedule476.csv)
also recorded 25.81 ± 2.00 CPU-seconds in Mathlib before the first full
team appeared. This uses the last process sample before observing all
eight workers, with a sampling gap of at most 0.11 s at that transition.
Bringing the suite below ten seconds requires reducing work both before
that launch and across all checks.

### Does a smaller evaluator call save instructions?

Among 12,977 instruction samples attributed to `eval_new` across all
threads, 1,577 had an explicit operand addressed through
the stack pointer. Some such references are local arrays or addresses.
They cannot all be attributed to register spills. We tried passing
only the capture on a cache miss and recomputing the lookup key
after recursion. Separately, we kept application construction in
the hot function and moved all other syntax to a separate function.

| [Std](evidence/machine474-std.csv) | `eval_new` bytes | Stack reserve (bytes) | Δ million instructions | Δ CPU (s) | Δ peak RSS (MiB) | Δ managed peak (MiB) |
|---|---:|---:|---:|---:|---:|---:|
| Baseline | 40,977 | 392 / 376 | — | — | — | — |
| Pass the capture | 41,649 | 408 / 360 | +260.416 ± 0.125 | +0.922 ± 2.152 | +39.03 ± 151.70 | +0.00 ± 0.00 |
| Separate non-applications | 13,877 | 216 / 184 | +24.154 ± 0.089 | +0.610 ± 1.461 | +0.18 ± 118.29 | +0.00 ± 0.00 |
| Combine both | 14,081 | 216 / 184 | +292.680 ± 0.123 | +1.121 ± 2.339 | +46.95 ± 121.69 | +0.00 ± 0.00 |

[Machine code](evidence/machine474-layout.csv) reports symbol lengths
and stack space reserved by each prologue, excluding register pushes.
Moving the non-application cases out of line put 26,872 bytes in two
helpers. The first row is the standalone compiler change. The four
orders were ABDC, BCAD, CDBA, DACB with the same optimized settings and paired
95% intervals as above. Each image had its own synthetic training run.

A [separate retraining check](evidence/repeat471-std.csv) built the
combined forwarding and compiler prototype twice, removing a redundant
pair of braces in the second source. The images differed. Four Std pairs
gave +0.014 ± 0.097 million instructions. This controls one case and
does not measure training variability across the whole suite.

### Can repeated applications or more retained state pay for themselves?

The [pilot builds](evidence/structure478-pilot.csv) used the Rust sources
at `fab8489`, native O2, 16 code generation units and no PGO or LTO.
A is the unmodified pilot. The other rows follow trial order B, C and
D where applicable. Std used ABDC, BCAD, CDBA, DACB with eight workers.
Cedar used ABC, BCA, CAB at each width. The final eight-worker B trial
overlapped setup for the next build by about one second.

| Export × workers | Change | Δ million instructions | Δ elapsed (s) | Δ peak RSS (MiB) | Δ managed (MiB) |
|---|---|---:|---:|---:|---:|
| Std | Record a pattern | +118.596 ± 0.071 | −0.061 ± 0.343 | −0.18 ± 16.89 | +0.00 ± 0.00 |
| Std | Recover variable positions | +70.266 ± 0.131 | −0.150 ± 0.161 | +2.24 ± 6.19 | +0.00 ± 0.00 |
| Std | Batch available bindings | +21.320 ± 0.128 | −0.106 ± 0.312 | +0.60 ± 17.50 | +0.00 ± 0.00 |
| Cedar × 2 | Credit the cost of past work | −1263.749 ± 0.237 | −0.188 ± 0.036 | +210.50 ± 5.09 | +277.53 ± 0.00 |
| Cedar × 2 | Ignore the growth estimate | −1267.087 ± 0.170 | −0.161 ± 0.413 | +207.86 ± 11.40 | +277.53 ± 0.00 |
| Cedar × 8 | Credit the cost of past work | −88.027 ± 0.314 | −0.026 ± 0.332 | +0.43 ± 29.74 | +25.26 ± 0.00 |
| Cedar × 8 | Ignore the growth estimate | −91.304 ± 0.115 | −0.060 ± 0.353 | +11.23 ± 76.86 | +25.26 ± 0.00 |

On Std, we marked applications of a constant to distinct bound variables
with a spare header bit. Adjacent exact capture masks then reveal each
variable position by XOR. Reading the bindings from a cached array of local
values recovered much of the cost of marking. Even the fastest variant
used more instructions and raised the work meter by 726 units.

On Cedar, the control includes the largest estimated next table growth
when pricing a retained graph. B discounted this estimate by one
four-byte index slot for every logical step spent in successful
attempts since the graph was created. C removed the estimate.
Both continued to charge every allocation against the actual budget.

### Does the retention policy help across the suite?

We retested both policies with eight workers and synthetic PGO
against `75feaa4` in three rotations (ABC, BCA, CAB). Each
[full run](evidence/price480-runs.csv) produced the expected 162 accepts
and 116 rejects. Work and managed peaks were deterministic within
each build. Relative to the current policy, those figures changed
on the same five exports with and without credit. Both
alternatives gave identical work and managed peaks for each export.

| Relative to the current policy | Billion user instructions | Elapsed (s) | CPU (s) | Peak RSS (GiB) | Median RSS (GiB) |
|---|---:|---:|---:|---:|---:|
| B with credit | −4.7779 ± 0.0024 | −1.13 ± 4.79 | −10.39 ± 20.85 | +1.984 ± 0.630 | +0.319 ± 0.175 |
| C without the estimate | −4.8973 ± 0.0017 | −2.08 ± 3.66 | −17.40 ± 25.44 | +1.952 ± 0.599 | +0.327 ± 0.067 |

| [Export](evidence/price480-exports.csv) | B Δ million instructions | B Δ managed MiB | C Δ million instructions | C Δ managed MiB |
|---|---:|---:|---:|---:|
| std | +1.31 ± 0.17 | +0.00 | −7.20 ± 0.25 | +0.00 |
| cedar | −75.29 ± 0.28 | +25.26 | −87.18 ± 0.20 | +25.26 |
| con-leche | −76.99 ± 0.08 | +1.87 | −79.97 ± 0.16 | +1.87 |
| navier-stokes-euler | −283.03 ± 0.45 | +76.06 | −293.32 ± 0.36 | +76.06 |
| cslib | −3113.09 ± 0.52 | +1041.61 | −3139.83 ± 0.48 | +1041.61 |
| mathlib | −1231.50 ± 2.45 | +1091.17 | −1283.29 ± 1.57 | +1091.17 |

In a [separate Std test](evidence/price480-std.csv), B changed the
instruction count by +1.172 ± 0.218 million and C by −7.312 ± 0.234 million.

We kept the current policy. C reduced instructions by about 0.60% and
raised peak RSS from 5.61 ± 0.40 to 7.56 ± 0.27 GiB, a paired increase
of 34.9 ± 12.9%. The elapsed interval includes zero. Crediting total
past work provided no evidence of selecting more useful graphs. Finding
the specific results needed again after eviction remains an open problem.

### Can the generator itself explain a slowdown?

The 2,048-call proofs begin with eight MiB of spaces to meet the
parallel file threshold. With the shared prefix, the new binary used
24.99 ± 1.79 million extra user cycles in a follow-up. The same padding
before a header and a single bound variable reproduced the increase
(+26.41 ± 4.01 million cycles). The unpadded header changed by
+0.003 ± 0.027 million cycles. A proof-free input isolates the cost from
signature reuse. It does not identify the instruction responsible.

We increased the call count to 32,768 so even the unpadded files
qualified for parallel checking. Four pairs gave these results with
two proof threads. A positive number means the new build did more work.

| [Generated case](evidence/prefix230-screens.csv) | User instructions (millions) | User cycles (millions) |
|---|---:|---:|
| Shared prefix | −4.776 ± 0.001 | −2.44 ± 0.87 |
| Shared prefix with padding | −4.776 ± 0.002 | +20.33 ± 6.02 |
| Changing arguments | +5.580 ± 0.001 | +5.77 ± 20.36 |
| Changing arguments with padding | +5.579 ± 0.002 | +23.55 ± 19.11 |

### Did predicting the end of the record help?

For dense applications the expected ID tells us how many decimal
digits usually precede the newline. We tried using that fact to avoid
a delimiter search. Every candidate still had to pass the full grammar
and reference checks. On Std, the O2 build saved 247.46 ± 0.10 million
instructions. Adding an inline hint alone saved 280.38 ± 0.19 million.
With independent PGO and fat LTO, prediction **added** 37.01 ± 0.12
million. Inlining alone saved 11.69 ± 0.07 million on the optimized Std
screen. We left both changes out of the checker. The inline hint has
only local evidence, and prediction increased work across all three
largest exports.

The first four full pairs (`distance223`) took 1.87 ± 1.29 seconds less
with prediction. We ran the same binaries in the opposite order
(`mirror229`). That estimate was −0.05 ± 3.94 seconds. Combining the eight
paired differences gave −0.96 ± 1.64 seconds, +0.8236 ± 0.0019 billion
instructions and +5.39 ± 4.39 billion user cycles. The time saving
remains uncertain. Both binaries reproduced every work charge and
managed peak.

Other [screens](evidence/prefix230-screens.csv) also varied the constant
index, digit gathering and capture keys. On Std the scalar index (3262)
saved 41.75 ± 0.06 million instructions and the SIMD index (3263) saved
32.15 ± 0.10 million in four O2 blocks. Both lowered the managed peak by
1.50 MiB. Neither has release confirmation. Packing two captured values
(3270 and 3271) saved work on an intentionally shared tree but added
283.66 ± 0.18 and 274.10 ± 0.15 million instructions on Std in three
O2 blocks. Sharing on the generated case did not transfer.

## Can we avoid rebuilding constants?

The reader records which universe parameters occur in a piece of syntax. The evaluator substitutes particular levels for them. We
changed each separately and checked the combination.

**The reader can propagate most summaries from two earlier rows.**
An application uses its function and argument. An inline binder uses
its domain and body. Both can join the corresponding masks directly.
An expression without parameters needs a zero mask. We reserve space
and charge the whole range before filling it in order. The general
decoder still handles external operands, levels and unusual rows.
On error only the completed prefix remains visible.

**The evaluator can reuse an existing constant.** We compared a new
per-worker table with the graph's existing index. The direct table
holds 16,384 entries of 16 bytes once the worker has a context table
of at least that size. Both implementations require an exact match.
The [retention control](#what-does-an-evaluator-miss-actually-cost)
explains why the extra table changes costs beyond the lookup itself.

### Did the optimized builds agree with the small experiments?

| Change | All 278 (billion instructions) | Mathlib (billion instructions) | Elapsed (s) | Peak RSS (GiB) |
|---|---:|---:|---:|---:|
| [Extra table alone](evidence/calls218-blocks.csv) | −0.3843 ± 0.0026 | −0.3287 ± 0.0043 | +1.45 ± 3.57 | +0.201 ± 0.826 |
| [Ordered summaries vs. table alone](evidence/calls218-blocks.csv) | −2.5570 ± 0.0033 | −1.2275 ± 0.0013 | −1.33 ± 6.58 | −0.084 ± 1.037 |
| [Add operand loop to both](evidence/operands220-blocks.csv) | +9.3124 ± 0.0020 | +5.7650 ± 0.0020 | −1.09 ± 7.18 | +0.079 ± 0.071 |
| [Ordered summaries alone](evidence/variants221-blocks.csv) | −2.3281 ± 0.0023 | −1.0673 ± 0.0023 | −1.20 ± 8.97 | +0.010 ± 0.710 |
| [Add inline table to ordered summaries](evidence/variants221-blocks.csv) | −3.1743 ± 0.0015 | −2.1548 ± 0.0014 | +2.82 ± 9.23 | +0.183 ± 0.594 |
| [Use graph index with ordered summaries](evidence/variants221-blocks.csv) | −1.5538 ± 0.0021 | −1.0372 ± 0.0013 | −0.10 ± 8.07 | +0.152 ± 0.683 |

Each row gives a mean paired change ± 95% Student interval. The first
two rows share three rotations (ABC, BCA, CAB). The third uses four
pairs (AB, BA, BA, AB). The final three share four rotations (ABDC,
BCAD, CDBA, DACB). All use native O3, fat LTO, tuned mimalloc and
separate synthetic PGO training for each image. Every run checked
all [278 fresh exports](evidence/forty-inputs.csv) with eight logical
CPUs and matched 162 accepts and 116 rejects. Each interval concerns
one comparison between fixed binaries. It excludes training variance
and does not correct for selecting among several experiments.

| Study | A | B | C | D |
|---|---|---|---|---|
| [First three rotations](evidence/calls218-exports.csv) | `4d32962` | Extra table | Table and ordered summaries | |
| [Operand loop](evidence/operands220-exports.csv) | Previous C | A with new loop | | |
| [Final four rotations](evidence/variants221-exports.csv) | `4d32962` | Ordered summaries | B and extra table, forced inline | B and existing index |

The direct table increased [43 managed peaks](evidence/calls218-charges.csv),
including Mathlib by 8.59 MiB. It saved just 138.87 ± 1.24 million
instructions on CSLib, against 2,866.481 ± 2.180 million in the pilot.
On [standalone Std](evidence/calls218-std.csv), one early measurement
overlapped binary inspection. A [fresh repeat](evidence/calls218-std-repeat.csv)
of all three rotations gave +17.18 ± 0.06 million for the table
and −125.82 ± 0.14 million for the summaries with that table.

The operand loop added 283.57 ± 0.10 million instructions on
[optimized Std](evidence/operands220-std.csv). The full run added
5.7650 ± 0.0020 billion on Mathlib alone. We discarded that version.

We kept the ordered pass and the existing graph index. Together they
preserved the work and managed peaks of every control. Forcing the
extra table lookup inline eliminated a call in one specialization.
That variant saved an additional 1.6205 ± 0.0025 billion
instructions over the graph index. Its elapsed difference was
+2.92 ± 11.16 seconds. The extra table changed retention decisions
and increased the same 43 peaks. We chose the smaller implementation
with unchanged memory accounting.

### What does an evaluator miss actually cost?

We followed the [preceding memory profile](evidence/replay210-pebs.csv)
with a [retired instruction profile](evidence/calls218-profile.csv) on
the same Mathlib export and the same optimized binary. The first worker
sample splits 40,984 samples before launch from 256,911 after it.
The two specializations of `eval_new` and their inlined callees accounted
for 73,947 of the later samples. Sampling used `instructions:upp` with
period 1,538,011. One recording locates work. It cannot give an
elapsed-time interval or assign stall cycles to a source line.

An evaluation request can miss in the syntax table, recover in an exact
table, or build a value. Even when it builds a value, interning may find
an existing graph row. [Two independent observers](evidence/calls218-census.csv)
counted constant requests by checked templates with nonzero universe
substitution IDs. These include identity mappings. Both reproduced each
control verdict, work charge and peak managed capacity.

| Export | Reads | Direct misses | Interning attempts | Existing rows | Existing with 1–2 levels |
|---|---:|---:|---:|---:|---:|
| Std | 1,422,498 | 206,618 | 205,863 | 173,201 | 155,519 |
| CSLib | 27,054,930 | 12,262,745 | 12,137,420 | 9,823,111 | 8,614,743 |
| Mathlib | 103,761,099 | 37,103,105 | 36,478,346 | 29,560,307 | 24,395,302 |

For example, two calls can disagree about a third universe while
invoking the same two-universe constant. The graph can look up that
constant by its declaration and the two canonical actual levels before
building either a substitution record or a graph node. The caller still
needs a visible declaration, the right arity, a valid substitution and
every typing judgment. An ordered pair may include zero. Swapping the
arguments can change the answer.

**Which part paid?** These [CSLib screens](evidence/calls218-pilots.csv)
are differences from the same starting source with O2, native code,
16 codegen units and no LTO. Each comparison used two blocks in
opposite order. Intervals are paired 95% Student intervals in millions
of user instructions for these binaries. They exclude variation across
rebuilds. Use the [release measurements](PERFORMANCE-TARGET.md)
to decide what to ship.

| Mechanism | Change (million instructions) | Change in managed peak (MiB) |
|---|---:|---:|
| Unroll one and two levels, keep both interning steps | −164.345 ± 6.000 | 0 |
| Look up finished constants for nonzero substitutions | −2,432.916 ± 3.331 | +0.008 |
| Include original occurrences and zero substitutions | −2,866.481 ± 2.180 | +0.008 |
| Use the graph index for nonzero substitutions | −1,625.600 ± 2.339 | 0 |
| Use the graph index for all short instances | −1,992.548 ± 3.692 | 0 |
| Remember parameter slots after decoding each level | +20.474 ± 1.074 | +3.05 |
| Try those slots before decoding | −319.469 ± 1.673 | +3.05 |
| Also omit the equivalent general map entry | −533.594 ± 0.419 | +3.42 |

The [separate counter build](evidence/calls218-cache.csv) probed
only after the directory existed. It included all eligible origins,
unlike the first two observers. Hits were 207,243 / 350,425 on Std,
7,870,406 / 12,531,941 on CSLib and 22,626,861 / 34,401,639 on
Mathlib. The valid and invalid single- and two-universe controls all
had over 6,000 hits apiece. Their three-universe twins made zero probes.
All three incorrect final arguments were rejected.

**Why did a 256 KiB table per worker sometimes cost more than 2 MiB?**
We recorded each graph above its retention quota and each final
refusal. Then we repeated the run, omitting the table from the quota
comparison alone. The allocation, initialization work and all ordinary
budget checks still applied. The [control](evidence/calls218-policy.csv)
reproduced all 172 Mathlib decisions and all 32 CSLib decisions,
including the excess in bytes. Managed capacity increased by
2,097,344 bytes in each case. Only initialization added work.

With the new weights, the *number* of refusals stayed the same.
Their positions changed at 20 of 37 Mathlib refusals and two of eight
CSLib refusals. Compared with the frozen decisions, the checker
charged an extra 5,128,846 and 35,132 work units, respectively.
The peak increased by 9,007,413 bytes over baseline on Mathlib and
8,384 bytes on CSLib. These are deterministic accounting values.
A hit rate alone cannot predict total cost. The existing graph index
offers another control. It can compare the declaration, the formal
parameters and all substituted levels in order without a second table.

### What else could remove the same work?

The following comparisons use the same [pilot ledger](evidence/calls218-pilots.csv).
Every ± is a two-sided 95% Student interval on differences within blocks.
Each small result needs a full release check before being treated as a
suite improvement.

* **O6, ordered universe summaries.** An initialized, bounds-checked
  output slice saved 101.744 ± 0.176 million Std instructions. Writing
  directly into spare capacity saved 105.535 ± 0.099 million in the
  same three rotations. Both had identical checker charges. The safe
  slice keeps ordered dependencies and restores the completed prefix
  on error. The earlier trial of producing summaries during input
  admission increased Std instructions.
* **K3, reading standalone constants.** Three rotations on Std saved
  28.706 ± 0.161 million instructions when the specialized scanner
  retained scratch copies and 43.328 ± 0.210 million with direct
  publication. The scanner still adds another path for input errors.
  Storing an extra flag on application rows to avoid reading a constant
  head added 226.878 ± 0.348 million, including flag construction.
* **K11, checking operands without constructing them.** Compiling
  omitted positions helped a generated tree of 1,024 dependent calls.
  On Std the compiled path added 222.270 ± 0.133 million instructions
  against the same binary in control mode, even though the managed
  peak fell 5.25 MiB. Four rotations included a lambda variant and
  invalid arguments in discarded positions.
* **Joint lambda checking.** In three Std rotations, checking each
  nested lambda directly against the corresponding Pi saved
  153.865 ± 0.347 million instructions. Limiting this to the first
  eligible walk saved 62.683 ± 0.226 million. At depth and fan-out
  128 with shared tails, the two variants added 9.034 ± 0.001 and
  0.090 ± 0.001 million respectively over four rotations. With
  independent tails, the guarded path saved 11.747 ± 0.001 million.
  Sharing changes the direction of the effect.
* **Application operands.** Four Std rotations saved 344.158 ± 0.077
  million instructions by hoisting the source bounds, 80.229 ± 0.086 million
  by separating closed operands and 468.893 ± 0.148 million together.
  The optimized build reversed the sign. Across both specializations
  of `eval_new`, the [static call count](evidence/calls218-code.csv) for `read` fell from 13
  to 11 in the pilot. It stayed at 10 in both release builds. This
  demonstrates different code generation. It does not identify
  the additional dynamic work.

## Can a second core build the input?

Each experimental arm writes into unpublished slots in the native store. The second page
can read the published prefix and its own earlier rows. A dependency on the
first page defers completion until the ordered pass. The reader verifies
the boundary before exposing any new rows. The serial control uses the
same staging and validation, so subtracting it isolates the helper.

On 1,048,576 independent applications in three blocks, serial staging
added 27.820 ± 0.002 million instructions. A scoped thread per pair raised
the total penalty to 89.71 ± 0.12 million. When the second page depended on
the first, the penalty reached 109.56 ± 0.15 million. Even runs too short
to dispatch paid 8.457 ± 0.002 million extra instructions.

On Std a persistent helper added 158.29 ± 1.22 million instructions
relative to production logic at the same optimization level. Its serial
staging control added 188.87 ± 0.13 million. Optimizing the handoff alone
would miss a substantial cost in the reader.

A larger split based on the midpoint of the input window cut the extra
work to 78.01 ± 0.18 million instructions on Std. It added 0.161 ± 0.143 s
in four pairs. These trials covered consecutive applications. The next
opportunity is a split that uses boundaries the decoder needs anyway.
Counting records solely to hand off work costs too much on short runs.

We added a [separate observer](evidence/forty-pages.csv) to the midpoint
variant. Each row in the right span went into its final slot. If the
left reader encountered a different record type before the predicted
boundary, it could keep its own valid prefix but had to discard the
speculative right span. At an aligned boundary, some right rows still
needed the ordered pass to finish their child metadata.

| Input | Splits tried | Aligned | Right decoded | Right admitted | Complete before repair and kept |
|---|---:|---:|---:|---:|---:|
| Independent fixture | 741 | 741 | 426,373 | 426,373 | 426,373 |
| Cross-page fixture | 743 | 743 | 426,176 | 426,176 | 30,171 |
| Std | 3,030 | 122 | 246,487 | 17,115 | 7,886 |
| Mathlib | 29,748 | 1,693 | 2,207,262 | 514,843 | 334,895 |

These are counts in one diagnostic run per input. Both library checks
kept their original verdict, work and managed peak. Dividing the last
column by [all application rows](evidence/signature-pages.csv) gives
0.10% on Std and 0.37% on Mathlib. Some remaining rows benefited from
parallel parsing alone. The [earlier mixed-page replay](evidence/signature-pages.csv)
allowed all expression kinds and assumed known boundaries. A next
experiment should establish valid boundaries across mixed record types
and measure that cost before dispatching a helper.

The [generated controls](evidence/forty-controls.csv) include a fully local right page, a cross-page
dependency, short runs and mixed rows. Forward references, duplicate
IDs, a malformed overlap and a support boundary returned the same first
diagnostic under every variant.

## Which bytes matter?

Splitting the first allocation and each spill into two vectors kept charged
work fixed. Across four pairs the split added 148.30 ± 0.09 million
instructions on Std and 5.95 ± 0.04 million on Reachability. The Std
change in peak RSS was +13.5 ± 6.6 MiB. Elapsed time changed by
−0.13 ± 0.34 seconds. The fraction of user cycles with a load page walk
active rose by 0.247 ± 0.035 percentage points. These cycles can overlap
useful work.

Three runs of the optimized control on Std found 1,121 ± 62 MiB of
anonymous huge pages at the largest sampled resident set. Load page walks
were active on 0.222 ± 0.011% of user cycles. Linux already used the
`always` policy. A first allocator probe saw zero eligible calls. The
[CLI allocator](../../src/large_blocks.rs) maps blocks starting at 2 MiB
itself. The second trial applies advice to whole 2 MiB-aligned mappings of
4–32 MiB after mapping or moving them. Advising just the interior can
split a mapping that the next resize needs to move.

A diagnostic confirmed 124 successful calls to `madvise` on Std. In
four separate timed pairs, advice changed page-walk activity by
+0.012 ± 0.021 percentage points, instructions by +0.01 ± 0.19 million
and peak RSS by −8.3 ± 23.1 MiB. This result depends on host policy.

### How much does packing actually save?

The reader packed sealed 65,536-row blocks after validation. An application
with one child at the preceding slot and one 31-bit operand took 12 bytes
instead of 16. Each 32 rows needed 8 bytes for offset and rank. Other rows
remained full width. The checker returned unused whole pages to Linux and
reconstructed omitted operands on read. Logical storage charges stayed
fixed. A separate variant used a reverse scan to find proof-local rows.
The eager control paid for that same scan and immediately unpacked them.

| Std, four pairs versus ordinary rows | Extra instructions (billions) | Elapsed change (s) | Peak RSS change (MiB) |
|---|---:|---:|---:|
| All eligible pages | 3.5070 ± 0.0001 | +0.417 ± 0.043 | −18.0 ± 8.4 |
| Proof-local, unpack immediately | 4.4575 ± 0.0001 | +0.777 ± 0.044 | +2.7 ± 7.6 |
| Proof-local, unpack at use | 6.0202 ± 0.0002 | +0.840 ± 0.110 | −16.8 ± 3.6 |

The input already reached its initial uncompressed size before packing.
A useful successor would have to avoid creating the original pages in
the first place. A payload estimate alone cannot
predict peak RSS.

### Which bindings does a wide body actually read?

The narrow path already knows its capture mask. On overflow, K14 computed
the existing exact source plan and used it when all free positions fit in
one word. A binder consumes bit zero. A candidate can only share a result
if the binder kind, domain, body, universe instance and **all** referenced
values agree. A hash match only selects a candidate. Free locals, metadata,
unrecoverable plans and larger masks retained full environment identity.

On Std, building the mask and discarding the answer added
232.13 ± 0.17 million instructions and 51.08 MiB of managed capacity.
Using it saved 1,306.08 ± 0.26 million instructions and 100.63 MiB
relative to the original O2 build. A regression test changed each distant endpoint separately. Either
change required a new binder. Changing an unused binding in between
did not affect identity.

Would a conservative range do? Comparing every position between the
two extremes added 268.86 ± 0.13 million instructions on Std in three
blocks. It lost opportunities to reuse a binder that differed only at
unused positions.

With optimized builds the [standalone Std result](evidence/overflow-std.csv)
for exact masks was −935.92 ± 0.10 million instructions and
−0.163 ± 0.153 s. The [four full-suite pairs](evidence/overflow-blocks.csv)
changed the decision.

| Exact masks vs. original | Paired change |
|---|---:|
| Mathlib user instructions (billions) | +1.5559 ± 0.0018 |
| All 278 user instructions (billions) | −0.2170 ± 0.0025 |
| Elapsed (s) | +1.37 ± 6.46 |
| Peak suite RSS (GiB) | −0.050 ± 0.739 |

The [per-export counts](evidence/overflow-exports.csv) show offsets even
among large libraries. [Managed peaks](evidence/overflow-charges.csv)
rose on 14 exports, most on con-leche (+361.43 MiB) and Arena Euler
(+304.42 MiB). Std was the only one with a lower peak. On Mathlib the
checker charged 176 million fewer work units and executed more
instructions. Work charges bound checking costs. They are a poor speed
estimate here.

To isolate the cost of retaining new plans, we ran four blocks on Std and
con-leche at O2. The existing table stores four words even for plans that
fit in one. The last two variants below never inserted into that table.
The last variant could also recover an uncached mask, limiting new visits
to the length of the binding chain.

| Policy vs. original | Std (million instructions) | con-leche (million instructions) | Managed peak change, Std / con-leche (MiB) |
|---|---:|---:|---:|
| Keep exact plans | −1,306.02 ± 0.06 | −841.82 ± 0.11 | −100.63 / +361.43 |
| Only use existing plans | −21.10 ± 0.17 | +26.37 ± 0.31 | −31.79 / −0.28 |
| Recover without storing | +731.05 ± 0.11 | +4,792.44 ± 0.32 | −135.25 / −158.17 |

A fourth policy kept **one complete word per direct-mapped slot** in
the worker's graph. Each 12-byte slot stores its full source ID and mask.
A collision only evicts a cached result. The recursive calculation still
propagates all four words, since crossing a binder can shift bit 64 into
bit 63. The limit on new visits still applies.

| Three O2 blocks vs. original | Std (million instructions) | con-leche (million instructions) | Managed peak change, Std / con-leche (MiB) |
|---|---:|---:|---:|
| 4,096 slots, 48 KiB | −1,133.77 ± 0.05 | +564.51 ± 0.28 | −149.76 / −184.44 |
| 65,536 slots, 768 KiB | −1,396.77 ± 0.11 | −557.29 ± 0.28 | −158.02 / −216.91 |

The larger window improved both pilot cases. The smaller one missed
enough reuse on con-leche to cost more than the original. These two
sizes test how much the result depends on retention. They do not identify
an optimal size.

### Did the first mask policy transfer to Zen 3?

We [checked the unbounded plan variant separately](evidence/overflow-zen3.csv)
on Windows. Version 3071 is an experimental source tree. We verified the
archives, native binary receipts and input identities on both sides.
Both used the original synthetic training mix. The figures are paired
changes from four balanced blocks on the Ryzen 9 5900X. The cap on
one proof leaves all 24 logical CPUs available to the suite.

| Policy or input | Elapsed (s) | Instructions (billions) | Peak working set (GiB) |
|---|---:|---:|---:|
| Arena, automatic teams | +0.197 ± 0.357 | −0.721 ± 0.773 | −0.032 ± 0.278 |
| Arena, eight workers per proof | +0.245 ± 0.210 | +0.237 ± 0.506 | +0.055 ± 0.319 |
| Navier–Stokes, automatic | −0.385 ± 0.190 | +9.201 ± 0.446 | −0.636 ± 0.171 |

On this prototype alone, automatic teams used 4.991 ± 0.217 more CPUs
on average than capped teams. They finished Arena 2.020 ± 0.441 s sooner,
with 28.892 ± 0.286 billion more instructions and 2.636 ± 0.356 GiB more
peak memory. Both the proof and the available parallelism affected the
trade. The prototype never shipped. The bounded implementation below
needs its own Windows measurement.

### What survived the full test?

The bounded table uses the low 16 bits to select a slot and the complete
ID to check it. We reserve 768 KiB per graph on demand. If there is too
little work or space for that first allocation, use the full environment.
The new mask walk can explore at most one uncached wide node per position
in the binding range. A miss can forgo sharing. It cannot certify a partial
plan.

With the revised PGO training on both sides, [four balanced
pairs](evidence/localmask-blocks.csv) saved **4.2033 ± 0.0034 billion
instructions** across all 278 exports. The paired elapsed change was
−1.71 ± 8.99 s and the peak suite RSS change was +0.307 ± 0.451 GiB.
[Standalone Std](evidence/localmask-std.csv) changed by −1111.47 ± 0.10
million instructions. The table below uses the [in-suite counts](evidence/localmask-exports.csv).
All eight runs matched 162 accepts and 116 rejects.

| Input | Change in million instructions | Change in peak managed MiB |
|---|---:|---:|
| Std | −1111.34 ± 0.06 | −158.02 |
| con-leche | +60.57 ± 0.32 | −216.91 |
| Mathlib | −1208.74 ± 2.54 | −49.55 |
| CSLib | −596.16 ± 0.74 | −6.51 |
| Arena Euler | −624.19 ± 0.17 | −23.96 |
| Cedar | −455.85 ± 0.19 | −92.08 |
| Init | −316.25 ± 0.23 | −13.86 |
| Reachability | +13.77 ± 0.03 | +3.77 |
| magma-string-n4 | +9.82 ± 0.02 | +2.16 |
| magma-string-pair-n9 | +9.91 ± 0.03 | +2.19 |
| grind-ring-5 | +4.49 ± 0.01 | +2.25 |

The [accounting changes](evidence/localmask-charges.csv) repeated exactly.
Another 32 exports needed 24 more bytes for a vector header. No other
peaks changed. We kept this version for the aggregate instruction
saving and the lower capacity on seven libraries. In particular, less
storage on con-leche came with a small instruction cost in this build.
These results leave the effect on elapsed time uncertain.

### Can adjacent arguments share a context lookup?

[Sampled instructions and surrounding assembly](evidence/operand209-addresses.csv)
identify a direct lookup in [Contexts](../../src/check/environment/kernel/dag.rs).
The code multiplies the capture by the same constant used to choose a
bucket, selects a 16-byte row, then compares the source and capture together.
That identifies the lookup. It leaves open whether a caller can avoid it.

We kept the last source ID and its result while reading arguments of one
call. Adjacent identical arguments in that call have the same environment
and universe instance. Reusing a completed read preserves the arguments
in their original positions. The [four O2 pairs](evidence/operand209-screen.csv)
used the same pre-change source as the other O2 screens.

| Input | Million instructions | Elapsed (s) | Work units | Peak managed MiB |
|---|---:|---:|---:|---:|
| Std | +79.644 ± 0.084 | +0.0598 ± 0.2770 | −2,180,468 | −0.12 |
| Reachability | +1.046 ± 0.019 | +0.0216 ± 0.0416 | −192,187 | −0.05 |
| args-before-unfold | +0.008 ± 0.001 | −0.0005 ± 0.0005 | +0 | +0.00 |
| proj-applied-struct-bad | −0.005 ± 0.004 | −0.0497 ± 0.1903 | −35 | +0.00 |
| proj-applied-struct | +0.007 ± 0.003 | +0.0002 ± 0.0010 | −42 | +0.00 |

Work charges fell on both libraries. Retired instructions rose. The extra
comparison on every operand cost more than it saved on those inputs.
We left the loop unchanged.

## Which terms need evaluation?

Two beta variants reused the checked type when the result was exactly the
bound variable or a flat application whose other operands predated the
variable. They agreed on 1,758 generated cases, with changes in accounting
on 74. Neither resolved an instruction saving on the three Arena ladder
and application tests. On Std they added 18.47 ± 0.09 and 24.84 ± 0.12
million instructions respectively in three blocks.

For a list of length 128, the tuple shortcut saved 0.326 ± 0.002 million
instructions in the ordinary checker and 0.756 ± 0.004 million on the
padded input that activates graph checking. On `magma-list-pair-n21`,
the ordinary variant reduced charged work by 296,630 units yet added
26.969 ± 0.006 million instructions. The graph-only variant showed no
resolved saving on that small unpadded export.

A [separate trace](evidence/forty-tuples.csv) counted saturated four-argument pair constructions.
The ordinary run went from 129 inserts to two, the graph run from 145 to
18. Both skipped 127. The recursion itself still ran. Changing the result
to an incorrect one was rejected in both paths.

Skipping proof positions using a previously matched proposition added
89.80 ± 0.07 million instructions on Std. Skipping unused arguments after
propagating domain dependencies backward added 85.29 ± 0.06 million.
For fully applied heads, distinguishing definite sorts from unknown ones
saved 3.37 ± 0.12 million and raised managed capacity by 95 KiB.
An independent test derived the classification when a single inductive
family entered the environment. On the proof fixture the projection
shortcut saved 28 ± 6 thousand instructions. The classification must
leave universe-dependent results unresolved.

With 64 siblings applied to 256 arguments, sharing prefix syntax, the
incremental hash and the verified prefix type saved 5.340 ± 0.001 million
instructions. At width 16 the saving was 0.159 ± 0.002 million. On Std
the same combination added 3.84 ± 0.27 million. The checks include
a wrong prefix, a wrong last argument and a failure of the dependency
between them.

One more variant physically shared the prefix. It kept an inline last
operand and compared every operand when looking up a call, regardless
of where the call was split. For the width-256 input, enabling the
second representation while continuing to write flat calls added
7.89 ± 1.61 thousand instructions. Using it then saved 26.96 ± 2.94
thousand. On Std, supporting both layouts added 669.83 ± 0.11 **million**
instructions. Switching on prefix sharing in that same binary changed
the count by −0.04 ± 0.13 million. Supporting a second format on ordinary
calls cost much more than the copies it could avoid.

### How soon should a comparison switch sides?

The two projection cases used a 1,024-step fold. One exposed the same
calculation in two fields. The other compared a selected field with an
unevaluated peer. The head comparison and the ordinary fallback both
check the actual terms. The yielded comparison gives control to the
other side after a local limit. The normal resource budgets still apply.

With two projections, handing the selected fields to conversion saved
2.718 ± 0.003 million instructions. With one projection, stopping at the
unforced peer saved 2.706 ± 0.003 million. On an alias, yielding inside
the reduction added 32 ± 3 thousand instructions at length 64 but saved
4.612 ± 0.003 million at length 4,096. On Std the three policies added 9.52 ± 0.37, 94.91 ± 0.04 and 72.70 ± 0.11 million
instructions respectively. The projection and both incorrect variants
kept their expected verdicts.

### When should a second evaluator yield?

The three expensive rejections in the [compiler experiment](#does-the-training-effect-survive-a-rebuild)
opened another way to apply K19. After the graph gave up, a second
positive-only check could spend millions of steps without settling the
question. A failure of either attempt supplies no evidence of a mismatch.

We ran [four policies](evidence/replay203-controls.csv) once each on five
short proofs, with tracing enabled. Mode 0 retained both positive
attempts. Mode 1 bounded the second on all theorems. Mode 2 skipped the
positive checker. Mode 3 bounded the second after a graph abort. Mode 2
turned two valid proofs into reduction-path declines. The two other
variants reproduced the five reference reports apart from accounting and
build identity. We discarded mode 2.

The optimized experiment narrows mode 3 to a serial monomorphic theorem
with work headroom. If the graph aborts, the second attempt gets the same
16,384-step speculation window. If it also aborts without a pending
quotient retry, the ordinary checker can try the original declaration
under its existing probe deadline. A completed judgment requires
successful cleanup. An inconclusive probe with a clean rollback restores
the full positive attempt in a fresh session, skipping the graph.
If the retry also fails to prove the theorem, the full witness and
ordinary checker remain available. All consumed work stays charged. Resource and cleanup errors
remain terminal.

[Four standalone pairs per input](evidence/replay203-probes.csv) used
the optimized builds. The two instruction columns show means.
Times and peak RSS are paired changes. The controls include the
valid counterparts and the extra literal fallback.

| Input | Before (million instructions) | After (million instructions) | Elapsed (s) | Peak RSS (MiB) |
|---|---:|---:|---:|---:|
| proj-applied-struct | 17.319 ± 0.006 | 17.326 ± 0.004 | −0.0012 ± 0.0034 | +0.06 ± 0.20 |
| proj-applied-struct-bad | 5399.253 ± 0.004 | 22.238 ± 0.005 | −1.1450 ± 0.0978 | −391.87 ± 0.08 |
| proj-applied-struct-arg-bad | 5391.108 ± 0.002 | 22.503 ± 0.001 | −1.1779 ± 0.1200 | −391.77 ± 0.19 |
| unfold-before-literal | 16.907 ± 0.001 | 16.913 ± 0.001 | 0.0000 ± 0.0007 | +0.00 ± 0.00 |
| unfold-before-literal-fallback | 17.420 ± 0.001 | 17.426 ± 0.001 | +0.0000 ± 0.0002 | +0.00 ± 0.00 |
| unfold-before-literal-bad | 5392.609 ± 0.001 | 17.644 ± 0.004 | −1.1138 ± 0.0231 | −391.58 ± 0.16 |

Across [four full-suite pairs](evidence/replay203-blocks.csv), the three
rejections changed by −16.1205875 ± 0.0000037 billion instructions combined. The
[other 275 exports](evidence/replay203-exports.csv) changed by 4088.02 ± 1.39
million. [Standalone Std](evidence/replay203-std.csv) changed by
+9.34 ± 0.05 million. Mathlib changed by
+69.73 ± 1.40 million and the GF3 matrix product by
+0.058 ± 0.027 million.
We observed [repeatable accounting changes](evidence/replay203-charges.csv)
on 18 inputs. The complete suite changed by −12.0326 ± 0.0014
billion instructions, −0.59 ± 8.02 s elapsed and +0.120 ± 0.397 GiB
peak RSS. All eight runs matched the same 162 accepts and 116 rejects.

The short window reduced the aggregate count but started too many
new trials. In [a separate run](evidence/replay207-costs.csv) of the
18 affected exports under the original policy we counted 115 aborted
graph attempts. The next positive attempt succeeded 38 times within
16,384 steps and another 73 times within 1,048,576 steps. One success
took 4,097,728 steps. The three misses took just over 28 million each.
These are evaluator steps from an O2 observer, separate from the PMU
counts. This is a selected set of inputs.

Copying itself can be expensive. We [generated a binary tree](evidence/replay203-depth.csv)
of proofs of P, combining leaves in pairs until one proof remained.
Distinct paths through two opaque unary functions supplied the leaves.
The invalid variant changed the last leaf to a proof of Q. For 32,768
valid leaves, the short window raised work charges from 11,300,893 to
20,365,295. The inference deadline is checked **after** copying.
The copy can exceed it on its own.

### How much time should a replay get?

We used the existing ordinary probe allowance of 1,048,576 work units as
the next positive evaluator's initial allowance after a graph abort.
It yields only after crossing that new deadline. A stack or other local
abort before that point keeps the previous behavior. This gives both
attempts the same nominal work allowance. It bounds neither elapsed time
nor the total cost of the copy. The actual work limit stays in force.

We [repeated the tree control](evidence/replay208-depth.csv) and extended
it to 262,144 leaves. The two observers add logging at the handoff,
restart and resumed miss. They ran separately from the timing builds.
Each had the same charges as its release counterpart. The numbers below
describe the valid trees. All invalid twins were rejected.

| Leaves | Original work | Short window | Longer window | Restart after ordinary trial |
|---:|---:|---:|---:|---|
| 512 | 1,281,343 | 1,281,343 | 1,281,343 | No |
| 2,048 | 1,755,671 | 1,755,671 | 1,755,671 | No |
| 8,192 | 3,646,486 | 5,925,409 | 3,646,486 | No |
| 16,384 | 6,176,035 | 10,705,713 | 6,176,035 | No |
| 32,768 | 11,300,893 | 20,365,295 | 11,300,893 | No |
| 131,072 | 42,625,679 | — | 42,625,679 | No |
| 262,144 | 67,757,956 | — | 107,666,561 | Yes |

We used the same control build and fresh [four-pair comparisons](evidence/replay208-blocks.csv).
The [six standalone controls](evidence/replay208-probes.csv) retained
their full reports apart from identity and accounting. The [per-export
counts](evidence/replay208-exports.csv) separate the three rejection
cases from the remaining 275.

| Longer window vs. original | Paired change |
|---|---:|
| Three rejections in the suite (billion instructions) | −15.5460198 ± 0.0000061 |
| Other 275 exports (million instructions) | +229.74 ± 3.62 |
| [Standalone Std](evidence/replay208-std.csv) (million instructions) | +10.62 ± 0.08 |
| Mathlib (million instructions) | +78.50 ± 3.15 |
| GF3 (million instructions) | −0.223 ± 0.516 |
| Beta ladder (million instructions) | +30.096 ± 0.002 |
| All 278 (billion instructions) | −15.3163 ± 0.0036 |
| Elapsed (s) | −1.62 ± 4.32 |
| Peak suite RSS (GiB) | −0.022 ± 0.383 |

[Work or managed capacity](evidence/replay208-charges.csv) changed on
12 exports. All eight runs agreed on every verdict, including
116 rejections.

### What if the checker is still making progress?

A larger tree exposed the same cost even with a longer window. At 262,144 leaves, the
ordinary trial and subsequent restart added 39,908,605 charged units
on the valid proof. The wrong last argument added 39,397,825 relative
to its own baseline. In both cases the trial copied the whole tree
before the first inference checkpoint.

We reused the kernel's progress review. On a graph abort in an eligible
serial theorem, schedule the first review one ordinary probe allowance
later. Count completed inferences only at a review. New checked entries
earn a longer window. Without progress the ordinary probe gets its turn.
A missed probe must retire successfully before starting a fresh session.
The existing mandatory caps and terminal errors still apply. This
changes scheduling and charges. It cannot decide equality.

The [pilot at `-O2`](evidence/progress210-pilot.csv), [optimized checker and
separate diagnostic](evidence/progress210-controls.csv) agreed on outcomes
and accounting for all 18 selected exports and 14 generated trees. Neither
of the largest trees needed a restart. Each paid for a scan of 458,752
slots, adding 0.68% work on the valid case and 0.35% on the invalid case.
The smaller trees retained their original charges. A large input with
little inference progress can still trigger a copy that exceeds the
nominal allowance.

[Isolated rechecks](evidence/replay210-probes.csv) used fresh processes.
The three negative inputs are the two invalid applied projections and
`unfold-before-literal-bad`. For the full run we used [four fresh
pairs](evidence/replay210-blocks.csv) with the same control as in both
fixed-window experiments. Each of the eight runs agreed on 162 accepts
and 116 rejections.

| Progress review vs. original | Paired change |
|---|---:|
| Three rejections in the suite (billion instructions) | −14.9385117 ± 0.0000067 |
| [Other 275 exports](evidence/replay210-exports.csv) (million instructions) | +187.13 ± 2.82 |
| [Standalone Std](evidence/replay210-std.csv) (million instructions) | +9.62 ± 0.15 |
| Mathlib (million instructions) | +83.10 ± 1.83 |
| Beta ladder (million instructions) | +0.111 ± 0.003 |
| GF3 (million instructions) | +0.214 ± 0.461 |
| All 278 (billion instructions) | −14.7514 ± 0.0028 |
| Elapsed (s) | −1.62 ± 3.78 |
| Peak suite RSS (GiB) | −0.094 ± 0.260 |

[Work or capacity changed](evidence/replay210-charges.csv) on 4
exports. The large reductions in instructions are confined to rejections.
The experiment gives little reason to expect a similar gain on large
valid libraries.

The same three rejections reduced their managed peaks by 296.75 MiB
each. The only other accounting change was 7,182 extra work units on
the beta ladder, with unchanged capacity. The table below compares the
six isolated checks with the same control as the first replay test.
The two instruction columns give means. Time and peak RSS use paired
changes. Each row uses four pairs.

| Input | Before (million instructions) | After (million instructions) | Elapsed (s) | Peak RSS (MiB) |
|---|---:|---:|---:|---:|
| proj-applied-struct | 17.318 ± 0.004 | 17.323 ± 0.000 | −0.0011 ± 0.0038 | +0.06 ± 0.20 |
| proj-applied-struct-bad | 5399.254 ± 0.004 | 416.222 ± 0.004 | −0.9799 ± 0.0210 | −365.56 ± 0.12 |
| proj-applied-struct-arg-bad | 5391.107 ± 0.002 | 416.709 ± 0.006 | −1.0665 ± 0.1978 | −365.53 ± 0.11 |
| unfold-before-literal | 16.908 ± 0.001 | 16.913 ± 0.001 | 0.0000 ± 0.0004 | +0.00 ± 0.00 |
| unfold-before-literal-fallback | 17.420 ± 0.001 | 17.426 ± 0.001 | +0.0000 ± 0.0003 | +0.00 ± 0.00 |
| unfold-before-literal-bad | 5392.609 ± 0.001 | 411.532 ± 0.001 | −1.0501 ± 0.0525 | −365.49 ± 0.26 |

## What survives a reset?

The [earlier diagnostic](evidence/signature-recurrence.csv) found only five
cross-graph recurrences of identical closed source and result pairs with a
previous cost of at least 1,024 steps on Mathlib. It misses generated
values without a source witness. The new experiments therefore test two
different ways to retain results. One keeps graph-local IDs valid by
carrying their owning store forward. The other rebuilds a result from
committed names in a fresh graph.

With two Std workers, keeping structural identities and discarding just
the source lookup index cost 50.87 ± 0.18 million extra instructions
and 72.7 ± 13.1 MiB more peak RSS. Rebuilding a smaller index with
entries for computed results or programs cost 64.88 ± 0.32 million and
72.0 ± 2.0 MiB. Both increased charged work. Retaining more graph state
can lose the lookups that made reuse cheap.

At the 512 MiB graph retention threshold the guard against growing the
lookup table changed neither work nor capacity on Std. With the default
20 MiB threshold the same guard reduced peak managed capacity by 0.94 MiB
and added 228.16 ± 0.64 million instructions. The decision only suppressed
growth if the next replacement would exceed the threshold. Smaller tables
can increase reconstruction enough to outweigh the allocation avoided.

A worker-local table recorded closed constant reductions of at least
64 steps after the same source and destination appeared in two committed
declarations. It resolved both names under the current frontier before
reuse. With a forced reset after each declaration, projection through
64 aliases saved 10.548 ± 0.001 million instructions. With 256 aliases
it saved 39.374 ± 0.002 million. On Std with normal retention the table
added 2.34 ± 0.05 million.

## What can run concurrently?

Three 3SUM blocks compared two-lane assignments with the original family
planner. One suffix exchange changed elapsed time by −1.90 ± 4.73 s,
instructions by +327.95 ± 0.67 million and peak RSS by +168 ± 162 MiB.
Geometric subdivision changed them by −0.62 ± 7.37 s, +441.83 ± 0.53 million
and +224 ± 84 MiB. The elapsed intervals include both directions.

The [3SUM worker trace](evidence/forty-workers.csv) shows why a smaller
last batch did little. In one recording per variant, the fourth worker
used 6.63 CPU-seconds before the exchange and 6.58 afterward. No other
worker reached 4.73 in either recording. Trace timings locate the tail.
The paired runs above estimate the effect.

### Which decisions change on real proofs?

The Intel trials start from `75a35e5`, with eight logical CPUs, the
standard 16 GiB managed limit and automatic teams. The studies below
identify the extracted dependency sets separately from full files.
All thresholds stayed at their normal values. A diagnostic build counted
events separately from the optimized Arena comparison.

**O16 · Unequal reservations.** The first wave on the pinned Arena suite
assigned 1,444,142 jobs across 11 exports. All 88 workers finished their
jobs. None needed a repair or a restart. The other 267 exports never
formed a proof team. These 278 checks can show the cost of planning.
They cannot estimate the benefit of changing a checkpoint or a repair.

The [worker observations](evidence/reservations423-workers.csv) give
the available pool, both allowances, worker peak and charged work. For
job `i`, subtract the previous job's `expr_end + 32 × ordinal` from its
own, starting at zero. Sum these differences by assigned worker. Divide
the remaining storage in proportion to these sums, rounding each share
down. Leave work limits, owners and order alone. The extra scan cost one
charged unit per job and worker. All 88 allowances changed. No worker's
peak or work changed. Maximum use rose from 23.248% to 23.258%.

Keep equal shares on this evidence. Four [full-suite pairs](evidence/reservations423-runs.csv)
compared equal (A) with weighted (B), using fixed native O3, fat LTO,
synthetic PGO binaries without the diagnostic counters. Changes are
paired means ± two-sided 95% Student half-widths. Every run matched
162 accepts and 116 rejects. The [per-export counts](evidence/reservations423-exports.csv)
sum to each run's user instructions.

| Scope | Change in millions of instructions |
|---|---:|
| Mathlib | +25.29 ± 1.17 |
| All 11 team checks, including Mathlib | +55.23 ± 1.75 |
| Other 267 checks | −0.04 ± 0.05 |
| Full Arena | +55.19 ± 1.74 |

The suite went from 815.509 to 815.564 billion instructions. Elapsed
time changed by −1.49 ± 2.37 s with perf and other work on the host.
The last pair overlapped decompression. These are shared-host measurements.
Sampled simultaneous peak RSS fell by 0.358 ± 0.257 GiB and median RSS
changed by −0.062 ± 0.345 GiB. Processes can peak at different times.
Every individual managed peak stayed identical, so the RSS observation
alone cannot establish a smaller working set per proof.

#### What exhausted the Fermat workers?

**Keep arithmetic results in binary.** Three interrupted workers were
checking Fermat declarations 990,645, 990,647 and 990,649. Each had run
out of space with a previous graph, retired it and then exhausted its
share of the work budget on the cold attempt. This suggested testing
the size of the charge and the cost of the operation independently.

Take the original theorem and its dependencies from the
[MIT export](windows/mit-solutions.csv), keeping declaration order,
including bodies and the first 320 declarations for implicit primitive
context. Renumber the references. Each extraction checks 412 declarations,
so it exercises serial arithmetic without the large file's worker pressure.
A separate observer recorded [charges of at least 100 million units](evidence/fermat439-charge.csv)
at the decimal arithmetic and output formatting sites. Together those
sites accounted for 97.64–99.07% of total work charged. The percentages
bound the contribution to the work ledger. They do not measure CPU time.

The kernel used to format a computed number as decimal digits and parse
it again for the next operation. Reuse the existing binary path when
machine arithmetic cannot produce the result. Keep values through the
2,016-bit scalar formatter boundary with the graph. Larger results still
use bounded, replayable storage. Modular reduction can borrow a computed
operand after resolving all its arguments, even if the exponent is large.

[Four paired runs](evidence/fermat439-local.csv) on eight Intel logical
CPUs used two fixed native O3, fat LTO, synthetic PGO images with
automatic workers and tuned mimalloc. The control was A and the binary
path B. Order was AB, BA, BA, AB. These are paired means ± two-sided
95% Student half-widths. Each pair summed instructions and wall time
across the three separate processes and took the largest peak. All
24 reports accepted the same declarations and assumptions for each input.

| Three Fermat extracts | A | B | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 44.0361 | 33.9235 | −10.1126 ± 0.0009 |
| Charged work (trillions) | 79.086 | 51.074 | −28.012 |
| Largest managed peak (MiB) | 545.56 | 533.56 | −11.99 |
| Largest process RSS (MiB) | 417.5 | 386.3 | −31.2 ± 4.1 |
| Elapsed (s) | 42.0 | 26.3 | −15.8 ± 28.4 |

Work and managed capacity repeated exactly. All three extracts saved
instructions individually, with a combined reduction of 22.964 ± 0.002%.
The effect on [all 278 Arena exports](evidence/fermat439-runs.csv)
was much smaller. User instructions fell by 62.74 ± 4.01 million
(0.00769 ± 0.00049%). The GF3 matrix product alone saved 44.30 ± 0.30
million. Suite elapsed changed by −31.8 ± 108.5 s, sampled simultaneous
peak RSS by +0.36 ± 0.65 GiB and user cycles by +1.19 ± 2.55%.
Std used 2.07 ± 1.69% more cycles in these four pairs despite fewer
instructions.

We [rebuilt and retrained both images](evidence/fermat449-rebuild.csv)
independently, then ran four pairs per input in BA, AB, AB, BA order.
The control reproduced the same executable bytes. The candidate changed.
All 40 reports matched their expected verdicts, work and capacity.
The three Fermat extracts together saved 22.963 ± 0.002% of instructions,
7.81 ± 3.17 s elapsed and 32.04 ± 0.07 MiB of peak RSS. GF3 saved
44.39 ± 0.02 million instructions. Std saved 1.01 ± 0.13 million but
again used more cycles on average (+2.00 ± 2.23%). A small cycle cost on
Std remains plausible. Each interval describes one pair of images.
Two training rounds give little information about variation across builds.

The [per-export ledger](evidence/fermat439-exports.csv) includes each
input's charges and instructions. All runs matched 162 accepts and
116 rejects. The host was shared with other investigations, including
Fermat. Use the suite for the instruction comparison. Its elapsed
interval is too wide to infer a production time change.

**Does the saving survive a real caller?** The [Rubin–Silverberg
solution](evidence/fermat451-4916.csv) at ordinal 990,676 depends on
all three proofs. The dependency set has 15,299 declarations including the solution.
The first two images above checked it four times each in AB, BA, BA, AB
order. All eight accepted. Instructions fell from 75.169 to 44.074
billion (−41.3670 ± 0.0014%), CPU service by 19.25 ± 5.85 s and elapsed
by 11.19 ± 3.58 s. Peak RSS changed by −37 ± 178 MiB. A separate
diagnostic found no interrupted worker even on the old arithmetic.
Extracting the solution left each worker 2.14 GB, enough to finish
without a cold retry. Keep the full file for the recovery experiment.

#### Can the checker keep the work already verified?

**O17 · Yes, if the later repairs fit.** The full Fermat export has
37,764,476,885 bytes, 665,142,093 records and 1,044,230 declarations.
[These runs](evidence/fermat443-runs.csv) use native Intel O2 observers
with the standard 16 GiB limit, automatic workers, tuned mimalloc,
`--single-pass` and `--axiom-policy=allow-all-declared-axioms`.
All eight workers ran against the original declaration frontiers.
Every run read the entire file. No limit was lowered to cause a miss.

The [original timeline](evidence/fermat432-waves.csv) shows two distinct
costs. From 709.73 to 1,346.36 seconds the process used 615.41 CPU-seconds
with one worker left. Three workers had stopped early. The
checker then restarted serially. By the 90-minute diagnostic timeout
the process had read another 27.55 GB and used 3,143 more CPU-seconds.
The read counts are differences in Linux `rchar`, including cached reads.
There was no verdict. `--single-pass` bypasses the pre-scan but permits
the serial retry.

In the recovery experiment each interrupted worker returns the first
unfinished job, its charges and its outstanding misses. After the join
the checker charges all attempts, including abandoned graphs. It rescans
each interrupted worker's assignments and checks the remaining jobs in
order with fresh private state and the remaining parent budget. Then it
merges the misses and visits unresolved jobs in reverse file order. Any
obligation still lacking a positive judgment triggers the existing serial
path. The larger worker records cost 64 extra bytes across the team.

[Worker charges](evidence/fermat443-workers.csv) and [resumed jobs](evidence/fermat443-resume.csv)
distinguish jobs reached from jobs verified. In the weighted run, the
initial 823,709 decisions included 112 unresolved proofs. The checker
kept 823,597 successes and resumed 43,276, 220 and 3 jobs. That covers
all 867,208 jobs with one new miss. On [repair](evidence/fermat443-retry.csv)
26 of 113, the ordinary checker needed 1,310,720,000 bytes to grow a
table. Only 903,866,712 remained. Resuming alone still led to a restart.
The run stopped there, before repeating the serial pass.

**Did unequal allowances help?** A second run of the same observer
(`pairs`) used equal shares. It included the [private repair
comparisons](#do-two-private-repairs-benefit-from-running-together) on
disposable state after the first wave. The checker still resumed each
interrupted worker and checked the original misses. Compare the first
wave before the private comparisons.

| First wave | Equal | Weighted |
|---|---:|---:|
| Bytes per worker | 682,898,890 | 637,423,034–728,885,454 |
| Retired graphs on storage refusal | 80 | 84 |
| Misses after exhausting storage on a cold graph | 34 | 35 |
| Total jobs still needing repair | 111 | 112 |
| Work limits reached | 3 | 3 |

The [list of unresolved jobs](evidence/fermat459-misses.csv) reproduces
the original 111 with equal shares. Each also missed with weighting.
Lane 4 lost 45,475,856 bytes and added declaration 855,271 to the list.
In this file, a blank means no recorded first-wave miss. Storage takes
precedence over the high-work label. Both policies stopped on the same
three declarations, resumed the same 43,499 jobs, added one new miss
and ultimately refused the same table growth at 886,819. Keep equal
shares. The scan also cost 867,216 work units.

**Free unused input before the next repair.** Repeat the weighted run
with one change. Each time the streaming decoder rewinds, give back whole
16 MiB expression chunks beyond the new end. No future repair can reference
those later rows. The same first-wave and suffix ledgers now led to
a successful check. On entry to the same repair, 138 chunks had been
returned, adding 2.156 GiB of headroom. The five-worker split still
failed. The ordinary checker finished that job. All 87 subsequent
repairs passed too. Both runs peaked at 17,147,524,295 managed bytes.
The difference was when capacity became available.

The first 26 repair targets matched in order. Extra space also changed
how much work earlier attempts performed. For example, the split of
887,855 succeeded after reclamation and previously needed an ordinary
retry. Across all 113 repairs, 95 splits succeeded and 18 proofs passed
through the ordinary path. Available capacity increased at 65 of the
112 transitions and never fell between sampled repair starts.

| Full-file observer | Unfinished jobs resumed | Repairs attempted | Outcome |
|---|---:|---:|---|
| Original (`base`) | 0 | 0 | Replayed serially, stopped after 90 minutes total |
| Resume (`pairs`) | 43,499 | 26 | Stopped at restart |
| Resume and vary initial reservations (`weighted`) | 43,499 | 26 | Stopped at restart |
| Also return input chunks (`trim`) | 43,499 | 113 | Accepted all declarations |
| Binary arithmetic, equal initial shares, reclamation and [two-worker rule](#how-many-workers-can-use-one-cut) (`join`) | 0 | 112 | Accepted all declarations |

Each row is one diagnostic run. Blank fields denote unavailable
measurements. The final samples in the two successful runs were at
4,070 and 3,613 s. They used different algorithms under different
loads. These observations support a recovery mechanism but cannot
estimate a time saving. Keep the [arithmetic](#what-exhausted-the-fermat-workers)
and [storage changes](#can-an-earlier-repair-use-the-memory-of-later-proofs)
that let the regular checker finish without extra recovery state.
The suffix experiment covers workers that exhaust their work allowance.
It cannot restore a prefix after an earlier parser failure.

#### Can an earlier repair use the memory of later proofs?

**Yes. Return whole expression chunks as the checker rewinds.**
After joining every reader, the checker visits outstanding proofs in
descending order. Each proof can see only the declarations that precede
it. As the decoder restores a shorter prefix, the discarded suffix
becomes unreachable. Keeping its backing store used to count against
the next repair's budget.

Return 16 MiB chunks at this boundary only. Preserve the first chunk
and the partially occupied one. Linux shrinks the anonymous mapping,
64-bit Windows decommits the suffix and the portable implementation
drops whole chunks. Renumbered stores keep their fixed reservation.
Check both ledgers first and release capacity only after the storage
operation succeeds. Short-lived scratch rollbacks still reuse space.

[Two production binaries](evidence/fermat458-full.csv) checked the
same 37,764,476,885-byte Fermat export. Both used binary arithmetic,
the original scheduler, native O3, synthetic PGO, fat LTO, tuned
mimalloc, eight Intel logical CPUs and the standard 16 GiB budget.
Both used `--single-pass --axiom-policy=allow-all-declared-axioms`.
The streaming option bypasses the serial pre-scan. A failed parallel
attempt can still restart the input.

* A retained the suffix. The monitor stopped it as soon as Linux
  `rchar` exceeded the file size by 8 MiB. At that sample it had read
  13,836,713 extra bytes. The run produced no verdict.
* B released the suffix. It accepted **1,044,230 declarations**
  in one pass, with 665,142,093 records and a managed peak of
  17,148,085,648 bytes. The verdict, resource profile, declaration
  count and three reported assumptions matched two separate diagnostic
  runs. The CSV hashes the sorted JSON report after excluding build,
  specification and accounting.

The processes started together on a shared host. Each ran once.
B used 11.347 trillion user instructions, 2,300.2 s elapsed and
13.46 GiB peak RSS. A's measurements stop partway through a
different path. We cannot estimate a speedup or a peak RSS saving
from the pair.

The [Proofiler timeline for B](evidence/fermat458-waves.csv) still
shows a long tail. Between 1,212.59 and 1,586.47 s, the process used
371.78 CPU-seconds, almost exactly one logical CPU. These half-second
samples group intervals by thread count. They show process service
but cannot distinguish workers waiting for dependencies from workers
that have already exited by CPU time alone.

[Four full Arena pairs](evidence/fermat456-runs.csv) compared these
same binaries in AB, BA, BA, AB order. All eight runs matched 162 accepts,
116 rejects and the [individual work and capacity charges](evidence/fermat456-exports.csv).
User instructions went from 815.44316 to 815.44348 billion
(+0.32 ± 3.12 million). On the shared host elapsed changed by
−0.81 ± 8.53 s, CPU service by +4.53 ± 6.82 s and sampled simultaneous
peak RSS by +0.38 ± 1.24 GiB. These paired 95% Student intervals include
zero throughout. The reason to keep the change is completing Fermat
under the existing limit.

**Did the same source pass on Windows?** On Zen 3, [one complete
run](evidence/zen3-fermat.json) of `a848fc8` accepted the identical input
with 24 logical CPUs, the Windows system allocator, synthetic PGO,
fat LTO and the same 16 GiB limit. The checker read 37,764,476,885
bytes. Its report matched Linux on the verdict, declaration and record
counts, resource profile and all three assumed axioms. The managed
peak left **1,522,574 bytes** of headroom. Peak working set was 14.27 GiB.

The run took 798.49 s, 2,800.11 CPU-seconds and 11.868 trillion
instructions. That is 3.51 active logical CPUs on average. The
counter totals alone cannot tell us which dependencies limited
parallelism. Both [earlier Windows images](evidence/zen3-refresh.csv)
declined for storage after 1,042,834 declarations. Neither included
the arithmetic or storage changes. This is a single successful run
with no matched time comparison or confidence interval.

#### Did the Fermat changes affect Arena time?

Compare `75a35e5` (A) with `a848fc8` (B) to include both the arithmetic
and the storage change. Each of [36 fresh runs](evidence/fermat458-runs.csv)
checked all 278 exports directly on eight Intel logical CPUs. No profiler,
counter wrapper, trace or memory sampler ran during these checks. All
10,008 results matched their expected verdicts and their own revision's
charges from the metered runs. Mathlib finished last every time.

| Host load | A (s) | B (s) | Paired elapsed change (s) | Paired CPU change (CPU-s) |
|---|---:|---:|---:|---:|
| Ambient | 65.35 ± 6.59 | 63.41 ± 0.53 | −1.94 ± 6.92 | −3.49 ± 21.16 |
| Quiet | 62.69 ± 1.58 | 62.83 ± 3.80 | +0.14 ± 4.31 | −1.31 ± 29.00 |
| One CPU competitor | 69.76 ± 4.21 | 68.88 ± 3.45 | −0.89 ± 6.29 | −5.43 ± 40.34 |

Each row describes four execution pairs on identical executable hashes
per revision. Intervals are 95% Student half-widths. The ambient series
used AB, BA, AB, BA. Keep the busy first baseline run, which averaged
0.63 unrelated CPUs. For the two controlled populations we used the
[load checks](acceptance.py) before and during each run. One preflight
was busy. Three batches of four runs exceeded 0.20 unrelated CPUs.
The [preflight records](evidence/fermat460-preflight.csv) identify these
excluded batches and their repeats, suffixed `r`. Each repeat used the
same binaries, pair order and thresholds after a 15-second pause.

**How much does retraining change this conclusion?** We built both
revisions twice from scratch, reversing build and population order. The
[four synthetic profiles](evidence/fermat460-builds.csv) were distinct.
Each build reproduced its revision's original native O3, fat LTO binary.
Average the two reversed pairs per build and compare the two build
pairs. The elapsed changes become +0.14 ± 22.33 s when quiet and
−0.89 ± 23.95 s with the competitor. This estimate has one degree of
freedom. Neither analysis resolves a speedup. The repetitions give
no information about different machine code.

One quiet run of B finished in 59.38 s. The four averaged 466.05 ± 24.92
CPU-seconds, using 7.42 ± 0.05 of eight logical CPUs. At that service
cost even perfect occupancy would take 58.26 ± 3.12 s. Ten seconds
allows 80 CPU-seconds. None of the Arena workers needed the recovery
path in the [first-wave observations](evidence/reservations423-workers.csv).
Reducing ordinary checking work on the large libraries remains the
priority for Arena.

#### How many workers can use one cut?

**O16 · Look at the work on each side before dividing the budget.**
Fermat declaration 886,819 has a single cut in the original plan.
The five workers repeat part of the same traversal. In an
[isolated check of the theorem and its dependencies](evidence/fermat448-sides.csv),
four workers each used at least 1.42 GB and the fifth used 2.77 GB.
Cap the plan at two workers after planning, leaving the original cut,
grain and equal division of the available budget intact. Both workers
now do more work individually, but their sum falls.

Four AB, BA, BA, AB pairs used one native O2 observer on the shared
Intel host. A used five workers and B two. All eight accepted the same
48,262 declarations. The whole-file metrics below cover the extraction.

| Metric | Five workers | Two workers | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 191.763 | 156.296 | −35.4672 ± 0.0005 |
| Worker peaks summed (GB) | 8.519 | 6.571 | −1.948 |
| Process peak RSS (MiB) | 4,120 | 3,075 | −1,045 ± 43 |
| CPU service (s) | 105.84 | 78.61 | −27.23 ± 14.74 |
| Time in the split (s) | 52.99 | 49.31 | −3.69 ± 13.51 |
| Elapsed (s) | 67.67 | 62.22 | −5.45 ± 14.84 |

The two private peaks were 2.12 and 4.45 GB. The sum is a deterministic
reservation cost. They need not be resident at the same instant. IDs
change on extraction, so the full-file check must establish whether the
same split and memory imbalance occur there.

The full Fermat check then used the standard 16 GiB budget, binary
arithmetic, equal initial allowances and reclamation of unused input
chunks. No worker needed to resume. All 112 unresolved proofs were
checked. The full-file observations combine several interventions.
They show which reservations fit. Use the matched pairs above for
the effect of changing worker count alone.

For a single cut without resizing, let V be the visited rows and G the
planner's existing minimum cut size. When V > G, give the cut owner
one grain and divide the rest evenly. The weights are V + G and V − G,
with denominator 2V. Work stays evenly divided. Of [67 two-worker
attempts](evidence/fermat443-teams.csv), 63 succeeded. In just one success
did a worker need more than half the pool. On 886,819 the owner needed
4.46 GB from a 7.78 GB pool and received 4.84 GB. On 857,423, however,
the smaller share was 12,649,461 bytes and the next allocation required
13,001,440 bytes in total. That split had succeeded in a separate
full run using equal two-way shares on the same proof. All four
unsuccessful splits still passed ordinary checking.
Keep the existing split rule. Cut size alone is an unreliable forecast
of memory demand.

#### Can two overlapping cuts share a worker?

**O13 · A real move saved instructions and delayed a join.** On the
[Height Conjecture export](windows/mit-solutions.csv) the first wave
missed just one of 201,350 jobs. Declaration 213,110 reached the normal
step limit and the checker split it over eight workers. All arms finished
the full 225,268 declarations. A separate [Proofiler recording](evidence/height426-waves.csv)
of the optimized checker shows the second team consuming 3.21 CPU-s in
1.13 s. This is a single observation with the same verdict and accounting
as the diagnostic control.

The [initial split pass](evidence/height425-cuts.csv) found four independent
cuts in 1,294 visited rows. The last two shared 149 of the smaller cut's
357 rows. The original two-cut experiment required at least half, so
it left the schedule unchanged. Inspecting all six pairs exposed a
different opportunity. The first two shared 145 of 289 rows. This is an
exploratory choice on the same proof.

Reconstruct the pairs from the compact, unrenumbered export. Supply the
first slot from [the planner](../../src/check/environment/kernel/parallel.rs)
(the larger of the previous job's expression end and one past the type),
body slot and initial worker count. [The script](cut_overlap.py) propagates
cut membership through the DAG once. Its lane numbers precede application
flattening. Confirm moves in the checker.

```sh
python3 -B scripts/bench/cut_overlap.py HeightConjectureProved.solution.ndjson \
  --first 75988062 --body 75989387 --workers 8
```

Three [rotating blocks](evidence/partitions425.csv) compared no scan (A),
scanning the first two cuts (B) and moving the second onto the first
worker (C). These are fresh full-file diagnostics using the same native
O2 binary, perf and the original 16 GiB budget. The second block overlapped
decompression. Each scan cost 653 charged units. Each move changed one
executed site. The split's busiest worker already owned the fourth cut.
Its charged work rose from 136.09 to 228.03 million even as the split
total fell from 399.93 to 382.79 million.

| Paired change ± 95% Student half-width | User instructions (millions) | Split elapsed (ms) | File elapsed (s) |
|---|---:|---:|---:|
| Scan alone, B − A | +0.28 ± 0.74 | +83 ± 342 | −1.81 ± 6.86 |
| Move after scan, C − B | −1,012.56 ± 0.50 | +407 ± 150 | +2.77 ± 7.85 |
| Both, C − A | −1,012.27 ± 1.17 | +490 ± 436 | +0.97 ± 1.91 |

**Direction matters.** The [reverse trial](evidence/partitions427.csv)
moved the first cut onto the second. Four fresh AC, CA, CA, AC pairs
ran with a separate O2 build during other Fermat work on the host.
Relative to its own control, this **added 946.25 ± 0.78 million**
instructions and **743 ± 239 ms** to the split. Full-file time changed
by +1.27 ± 7.66 s. The busiest worker's charge rose from 136.09 to
159.38 million units. Across both studies the full-file managed peak
stayed at 5,252,975,120 bytes. Compare changes within each study, since
the machine loads differed.

The script counts each reachable row once per worker across all four
cuts. The original placement totals 1,229 such visits. Moving the second
cut to the first worker brings that to 1,080. Moving the first to the
second leaves 1,229 because it loses sharing with the fourth. Neither
the pair's shared fraction nor the total syntax count predicts the cost
of the resulting judgments. Keep the original assignment. A useful move
also has to shorten the work left on the busiest lane.

#### Which producers have to finish before a checkpoint?

**O12 · Count calls and time blocked separately.** Six targets in
[the original GRH export](windows/collect.py) provided natural
misses. For each target, take the transitive closure of referenced
constants, declaration groups and syntax, including the original proof
bodies. Keep file order and renumber IDs. No step limit was lowered.
Every closure formed a team, missed one to three jobs and passed after
repair in the initial survey. The [runs](evidence/grh440-runs.csv) identify
each closure by original declaration number, byte count and SHA-256.
They cover those dependencies, not an entire GRH run.

The Zen 3 trials used one 24-thread O2 observer (znver3, Rust 1.95) at 96 GiB. The
initial survey has no timed pairs. Each follow-up used four fresh,
order-balanced blocks per comparison. Intervals describe repeat runs
of this diagnostic image. The observer recorded wall time and logical
charges, without hardware instruction counts or process RSS. Two short
status polls overlapped the first blocks on 832,214 and 962,302.

At a review, the baseline waits for each producer to pass the traversal
position. The single-producer variant narrows a wait only if every
pending premise came from one worker. The tracking control records the
last ticket needed from each producer and still waits on everyone.
The mixed variant uses those same tickets to wait only for the producers
actually read. Missing tracking state leaves the original barrier in
place. All variants retain binding and split waits, wakeups on failure
and a final join. Compare mixed with tracking to isolate the wait itself.

| GRH target | Reviews | Calls, tracked → mixed | Blocked calls | Change in blocked seconds | Change in elapsed seconds |
|---|---:|---:|---:|---:|---:|
| 832,214 | 39 | 936 → 514 | 32 → 28 | −0.013 ± 0.072 | +0.027 ± 0.085 |
| 829,555 | 795 | 19,080 → 2,511 | 985.75 → 569.50 | −0.83 ± 4.75 | +0.17 ± 0.59 |

All 39 reviews on 832,214 had multiple producers. Tracking used 2,880
bytes and 601 work units. Narrowing the barrier left 36,727 binding
calls and 576 split calls untouched. Including tracking, the difference
from the original was +0.017 ± 0.065 seconds.

The larger check had 184 single-producer and 611 mixed reviews. Narrowing
only the first group reduced calls to 14,848. Narrowing both eliminated
86.8% of calls but left nearly the same total time waiting across workers
(652.87 versus 652.04 seconds), all 70,329 binding calls and all 24 split
calls. From the original algorithm, elapsed time changed by +0.10 ± 0.35 s.
Keep the existing barrier. Neither workload shows an elapsed gain or a
resolved reduction in aggregate blocked time.

An [Intel check of Fermat declaration 1,042,835](evidence/checkpoint431.csv)
and its dependencies reached both kinds of review. One read from a
single worker and one from three. Across four rotating blocks, the
original (A), single-producer (B), tracking (C) and mixed (D) variants
made 16, 9, 16 and 4 calls respectively. Both C and D blocked on just
one call per run. All 152 binding calls remained. D minus C changed
aggregate checkpoint wait by −0.51 ± 1.31 s and elapsed by −0.39 ± 1.78 s.
Including the cost of tracking (D minus A), instructions changed by
−0.02 ± 0.40 million, elapsed by +1.38 ± 5.44 s and peak RSS by
+12.9 ± 82.9 MiB. All 16 runs of this O2 observer accepted the same
22,954 declarations. Tracking cost 448 bytes and 73 work units.

#### Do two private repairs benefit from running together?

**O14 and K12 · Separate the effect of a cold retry, a helper thread
and a changed memory split.** GRH target 962,302 had three misses and
no useful subdivision in the original split pass. Two workers on lanes
13 and 14 supplied the first eligible pair in lane order. Each repair
used its own graph, level state, original visibility frontier and budget.
Each success discharged only its own job. Job 962,301 still went through ordered
repair. A private miss leaves its original obligation pending.

Four [paired variants](evidence/grh440-pairs.csv) repaired 962,288 and
962,302. The total reservation and the work split stayed fixed. Inline
ran both on the calling thread. Join started a helper but waited before
starting the other repair. Pair overlapped the two. Admission used prior
worker peaks to divide storage before starting the pair. All 16 pairs
passed without fallback. Each closure had identical semantic output.

| Change | Private repair interval (s) | Entire closure (s) |
|---|---:|---:|
| Join − inline | +0.040 ± 0.109 | +0.129 ± 0.149 |
| Pair − join | −2.479 ± 0.104 | −2.504 ± 0.181 |
| Pair − inline | −2.439 ± 0.052 | −2.375 ± 0.115 |
| Admission − pair | −0.026 ± 0.108 | −0.028 ± 0.191 |

Inline took 33.398 ± 0.145 s and pair 31.023 ± 0.156 s. Excluding the
first block gave −2.373 ± 0.220 s for pair minus inline. All four private
variants charged 11,829,396,074 units and peaked at 3,404,255,350 managed
bytes. The original used 12,193,673,933 units and 3,004,383,966 bytes.

A separate [confirmation against the original repair algorithm](evidence/grh440-control.csv)
ran four pairs in AB, BA, BA, AB order without the status polls. The
original took 34.43 ± 0.27 s and the pair 31.08 ± 0.20 s, a change of
**−3.36 ± 0.40 s**. The private checks saved 364,277,859 charged units
and cost 381.35 MiB more managed capacity. This confirms an improvement
for this closure. Making it the default would also expose cases where
the split checker could have finished the two jobs cheaply.

Admission reserved each prediction, then split the remaining pool equally,
moving 92,885,944 bytes between the two workers. The measured peaks were
497,368,344 and 2,698,651,368 bytes against forecasts of 511,365,320
and 325,593,432. The second forecast was low by a factor of 8.29. There
was room for both even with equal shares. Fermat supplied the missing
case where the two jobs only fit separately.

**Does overlap help on a second machine and a different proof?**
At the actual eight-worker Fermat join, [compare the same four
modes](evidence/repairs430.csv). In lane order, newest first per lane,
take two misses that exhausted storage even with a cold graph. Separately,
take two other misses whose attempted work reached the existing
`MAX_STEPS` threshold. The latter label (`step`) describes the selection
rule. It does not establish the reason for the miss.

Both pairs came from lane 1. Each attempt checked the original declaration
frontier with fresh private state. Use the frozen checker for the storage
pair, and permit the serial repair path for the other pair. The code
path stayed fixed within each comparison. All 32 attempts succeeded.
The diagnostic discarded every result and ledger before resuming the
file, so all four jobs still needed verification.

| Fermat declarations | Inline (s) | Overlapped (s) | Overlap minus inline (s) | Overlap minus immediate join (s) |
|---|---:|---:|---:|---:|
| 966,796 and 649,029 | 5.210 | 3.596 | −1.614 ± 0.074 | −1.614 ± 0.057 |
| 987,886 and 961,495 | 6.249 | 3.716 | −2.532 ± 0.350 | −2.334 ± 0.050 |

Four rotating blocks in one Intel O2 observer used ABDC, BCAD, CDBA,
DACB order. A ran inline, B joined immediately, C overlapped the checks,
and D added admission. The counters covered the parent and helpers.
C minus B changed user instructions by +0.001 ± 0.037 million on
29.121 billion and −0.004 ± 0.026 million on 22.856 billion. The sums
of the private peaks were 1,718,601,000 and 1,350,849,304 bytes in
every arm. Each job had the same 682,847,228-byte forecast. D made
the same split as C. Three of the four jobs exceeded their forecasts.

These intervals cover two repairs each. The regular checker can also
split a proof internally. For example, a split of 966,796 succeeded
in the full check, charging 83,745,221 units for the split versus
282,727,604 for that private retry. A policy that always paired cold
retries would bypass this opportunity. Keep measuring the original
path through the final judgment before changing the default.

#### Can admission prevent a wasted repair?

**K12 · The memory forecast determines whether the guard can fire.**
The eight Fermat workers had at most 682,898,890 bytes each. Even
counting the largest share twice gives just 1.37 GB against 5.46 GB
available after joining. A policy using the original workers' peaks
would admit every possible pair on this input. Those peaks measure
what fit before a miss.

To test whether better estimates would change that decision, use the
[recorded peaks of two-worker repairs](evidence/fermat443-teams.csv)
from a previous full check of the same file. Estimate each job by adding
its two worker peaks. This omits planning and private environment costs.
Of 63 successful repairs, 62 estimates fit the original pool individually.
Among those 62, three of 1,891 possible pairs exceeded the pool. These
are possible combinations. The scheduler never tried all 1,891 pairs.

A [fresh full-file diagnostic](evidence/fermat455-admission.csv) tested
one such pair and a smaller adjacent pair at the actual join. None of
the four jobs had passed the initial check. Arm A used the peak of the
worker that missed each job. B used the estimates above. Reserve both
predictions and halve any spare capacity. If the sum exceeds the pool,
start neither job concurrently. Retry every unresolved job alone in
reverse file order with the whole pool. Both arms used identical splits
inside each repair. No judgment was reused across attempts.

| Original declarations | A, worker peaks | B, previous repairs | Change in billions of instructions | Elapsed change (s) |
|---|---|---|---:|---:|
| 887,855 and 874,052 | Both needed retries | Declined the pair, both passed alone | −51.3237 ± 0.0002 | −33.05 ± 65.25 |
| 887,135 and 887,133 | Both passed together | Both passed together | +0.00001 ± 0.00007 | −0.13 ± 0.35 |

The first two jobs used 3,182,580,577 and 3,364,338,681 bytes alone.
Each fits the 5,463,189,968-byte pool. The pair does not. Avoiding
the two failed attempts saved 1,772,942,899 work units. Peak managed
use in each arm was the same, 3,364,338,681 bytes. The smaller pair
peaked at 1,457,858,694 bytes in both arms.

Each row covers four AB, BA, BA, AB blocks in one native O2 process.
The counters include the helper threads and all retries. The first
block overlapped heavier load. Each arm used a disposable ledger,
and the diagnostic stopped after the two comparisons without issuing
a whole-file verdict. The earlier run supplied numbers only for this
experiment. The instruction saving excludes the cost of obtaining
them. A fresh checker still needs a reliable estimate from its current
input before enabling this policy.

### When do scheduling and recovery change the outcome?

The [forced cases](evidence/forty-repairs.csv) use one native O3 test
binary. Each process checks the same input multiple times. The table
gives **per-process** paired changes. There were three rotating blocks
for the cut experiments, four balanced pairs elsewhere. RSS includes
the test harness. Each arm verified the selected route.

| Change | Checks per process | Instructions (millions) | Elapsed (ms) | Peak RSS (MiB) |
|---|---:|---:|---:|---:|
| Wait for the producers of each ticket | 64 | +0.05 ± 0.15 | −2.8 ± 4.7 | 0 |
| Detect overlap without using it | 32 | +70.52 ± 0.01 | +10.5 ± 2.3 | 0 |
| Detect overlap and co-locate two cuts | 32 | −4.46 ± 0.01 | +4.5 ± 2.3 | 0 |
| Co-location rule on disjoint input | 32 | −0.003 ± 0.013 | −0.1 ± 6.7 | 0 |
| Repair two misses in private graphs | 16 | −145.69 ± 0.01 | −16.9 ± 6.2 | +3.35 ± 0.46 |
| Divide initial storage by planned work | 16 | −81.83 ± 0.01 | −70.7 ± 2.2 | −6.44 ± 0.14 |
| Admit repairs by their prior peaks | 16 | −145.69 ± 0.01 | −13.5 ± 11.5 | +3.73 ± 0.38 |
| Resume after a failed miss-list append | 16 | −761.49 ± 0.01 | −99.5 ± 23.6 | +0.01 ± 0.27 |
| Resume after a failed frontier extension | 16 | −730.17 ± 0.01 | −85.0 ± 6.1 | −2.17 ± 0.30 |

The three-lane checkpoint test forced early reviews. It changed the
expected number of wait calls per process from 1,536 to 512. A wait
can find its producer ready. The reduction in calls did not establish a
time saving. Final joins and error wakeups still apply.

In the overlap case, 2,047 of the smaller cut's 2,048 rows occurred in
the larger one. Co-location cut CPU time by 39.1 ± 6.5 ms but lengthened
the critical path. The disjoint case still had two cuts. Only one visited the observed
subterm. The first pass found no sign of sharing and skipped both
extra traversals.

The repair fixture used two differently sized declarations. A 1,773,782-byte
pool split evenly sent the larger job through a retry. Weighting by 2,181
and 8,225 units avoided that retry at the same cap. For cold repairs
the prior peaks came from a previous check of the very same input.
This tests admission given accurate estimates. Estimates can be wrong,
so each attempt retained its hard limit. A separate control fit either
job alone and refused the pair. The two repair rows overlap and must
not be added.

### Did parallel execution itself help?

A [second executable](evidence/forty-repair-control.csv) separated the
change in evaluator state from the change in scheduling. Each of the three
cold variants used exactly 1,827,098 charged units and 2,445,350 managed
bytes per check. Each timed process made 16 checks, in four balanced blocks.

| Treatment vs. control | Instructions (millions) | Elapsed (ms) | Peak RSS (MiB) |
|---|---:|---:|---:|
| B − A · Cold serial vs. ordinary replay | −146.795 ± 0.002 | −24.71 ± 18.29 | −1.19 ± 0.19 |
| D − C · Overlap vs. immediately join the same helper | +0.012 ± 0.002 | −14.19 ± 4.08 | +2.87 ± 0.18 |
| D − B · Overlap vs. cold serial with no helper | +1.101 ± 0.005 | +1.93 ± 5.29 | +4.87 ± 0.11 |

A fresh evaluator saved instructions even without the helper. Overlap
helped when both arms already paid for a thread. Relative to running both
cold checks inline, the extra thread increased memory and the timing
interval included zero. Larger independent repairs could reverse that
trade. Compare against serial private evaluators on the same proof first.

### What can be recovered?

Recovery kept a snapshot and the first unfinished lane position. It
visited missing work in reverse order and required an empty outstanding
set before success. A wrong first or second proof still produced the
serial error. This applies only at the two tested worker allocations.
There is no evidence here that either caused the Fermat decline or that
these timings generalize to GRH.

## How much does training matter?

A Proofiler recording of the optimized control contained 50,487 CPU
samples with an identifiable Kefir symbol. For each symbol, we asked
whether a training run ever reached it. We weighted the answer by the
symbol's share of the Arena samples. This can locate missing functions.
It does not measure branch coverage or the profile's usefulness to LLVM.

Each candidate trained on synthetic inputs alone. The extra declarations
chained 2–16 local functions, alternating between two universes. At each
step one spelling applied the function through a polymorphic definition.
The other spelled it directly or used a lambda. A predicate on the result
made the checker compare the spellings. About one in three new declarations was
an axiom exercising signature formation. All versions kept the same
invalid-file control and checked the expected training exits.

| Training arm | Original rounds | New declarations after the helper | Valid input bytes | Arena samples covered |
|---|---:|---:|---:|---:|
| A | 2,048 | 0 | 20,661,761 | 70.0 ± 1.9% |
| B | 1,536 | 2,048 | 21,790,469 | 78.8 ± 1.0% |
| C | 512 | 6,144 | 20,409,798 | 82.1 ± 4.0% |

The [training profiles](evidence/forty-sampling.csv) come from the same
uninstrumented control, once serially and once with automatic workers,
in three rotating blocks. For each block we calculated expected coverage
at a common sample count of 2,097. For a symbol observed `k` times in `n`
samples, the chance of missing it is `choose(n−k, 2097) / choose(n, 2097)`.
Intervals describe repeated training profiles conditional on one Arena
recording. Actual training included both files under both worker policies.

| Paired change from A | Std (million instructions) | Mathlib (billion) | All 278 (billion) | Elapsed (s) | Peak RSS (GiB) |
|---|---:|---:|---:|---:|---:|
| B | −190.55 ± 0.16 | −3.6416 ± 0.0050 | −6.8728 ± 0.0052 | −0.29 ± 14.47 | −0.046 ± 1.230 |
| C | −114.62 ± 0.12 | −1.2234 ± 0.0034 | −3.6001 ± 0.0026 | −0.50 ± 5.55 | +0.075 ± 0.214 |

The [three rotating blocks](evidence/gaptraining-blocks.csv) used three
optimized images and identical Rust source. The [standalone Std runs](evidence/gaptraining-std.csv)
and [per-export totals](evidence/gaptraining-exports.csv) are separate.
B reduced the mean instruction count on 270 exports. Coverage alone
would have suggested C. Both mixes changed training length and code
layout too, so overlap cannot explain the gain on its own.

### Does the training effect survive a rebuild?

We simplified the generator, verified identical training bytes, then
trained both configurations again. The control reproduced the same
executable. The new image changed. All four [balanced pairs](evidence/retrained-blocks.csv)
favored the new image by instruction count. On average it executed
fewer instructions on 269 of 278 exports. All eight runs agreed on 162
accepts and 116 rejects. Every export had identical work charges and
peak managed bytes across builds.

| Confirmation | Paired change |
|---|---:|
| [Standalone Std](evidence/retrained-std.csv), million instructions | −190.64 ± 0.19 |
| [Mathlib](evidence/retrained-exports.csv), billion instructions | −3.6405 ± 0.0017 |
| CSLib, billion instructions | −1.2018 ± 0.0005 |
| Arena Euler, billion instructions | −0.5205 ± 0.0002 |
| Cedar, million instructions | −448.29 ± 0.28 |
| Reachability, million instructions | −102.72 ± 0.06 |
| All 278, billion instructions | −6.8720 ± 0.0021 |
| Elapsed (s) | +1.94 ± 4.68 |
| Peak suite RSS (GiB) | −0.236 ± 0.337 |

The intervals describe repeated checks within each pair of builds.
They exclude variation across compiler versions, CPUs and independently
trained binaries. We kept the smaller change to training. It leaves
the checker, its resource rules and the invalid training input unchanged.

The gains were uneven. The two negative applied projections and
`unfold-before-literal-bad` together cost **139.69 ± 0.01 million more**
instructions against a control mean of 16.043 billion. The positive
projection changed by −0.297 ± 0.003
million and the GF3 matrix check by −1.952 ± 0.503
million. These cases are included in the suite totals. See [the replay
experiment](#when-should-a-second-evaluator-yield) for the follow-up.

## How to read the evidence

We used the [parallel experiment process](PERFORMANCE-DISCOVERY.md) to
separate independent implementation trials from the measurements that
needed exclusive use of the counters.

The full Intel comparisons use the pinned 278-export suite on eight logical
CPUs. Each process checks its original bytes. There are no prepared
library summaries or cached verdicts. GRH and the large Navier–Stokes proof run only on
Windows. The 3SUM input came from the same Zen 3 corpus. It runs here
as a separate test outside Arena.

The [997 pilot measurements across 33 studies](evidence/forty-pilots.csv)
identify the source, executable, input, order, verdict, charged work, managed peak, wall time, CPU time,
resident peak and user PMU measurements. The `version` column names the
change. A is the reference within one study and case. Read `order` left to
right within each block. Subtract A from the other arms **within a block**.
The interval is the sample mean plus or minus the two-sided Student
critical value times the standard error of the paired differences.
We did not adjust pilot intervals for multiple comparisons. A small effect selected from many
screens needs independent confirmation.

The new pilot binaries used native Rust O2, 16 codegen units, no LTO, short graph
hashes and the large graph cache unless noted. The paging baseline marked
`release` used O3, fat LTO and synthetic PGO. Every pilot used the same
tuned mimalloc at run time. Trials with one executable varied a setup
switch. Comparing different executables can also include code layout.
Blank sampled memory columns mean the probe was off or the process ended
before a sample. Load walk activity divides `dtlb_load_misses.walk_active:u`
by `cycles:u`. The `peak_kib` of one process and the sum of concurrent
resident samples on the suite answer different questions.

In the [control data](evidence/forty-controls.csv), the report digest
excludes build, specification, resource profile and accounting. For
example, the parser cases that exit 3 must agree on the input error,
including its location.

In the repair data, the nine event counts are successful initial jobs,
recorded misses, append refusals, frontier refusals, reverse visits,
successful cold checks, whole-file retries, worker storage refusals and
visits to original declaration verification. The detail vector records
two weights, two lane limits, two observed peaks, two cold peaks, the
requested pool and two prior estimates. Fixture-specific caps are
experimental controls. They are unsuitable as production constants.

To reproduce a paired change from the tables, run this in the repository
root. This selects the four structural layout pairs on Std. Change the
study, case and arm to inspect another trial.

```sh
PYTHONPATH=scripts/bench python3 -B - <<'PY'
from collections import defaultdict
import csv
from variation import sample

pairs = defaultdict(dict)
with open("scripts/bench/evidence/forty-pilots.csv") as f:
    for row in csv.DictReader(f):
        if (row["study"], row["case"]) == ("K15-columns", "std"):
            pairs[row["block"]][row["arm"]] = int(row["user_instructions"])
assert len(pairs) == 4
print(sample([(p["B"] - p["A"]) / 1e6 for p in pairs.values()]))
PY
```
