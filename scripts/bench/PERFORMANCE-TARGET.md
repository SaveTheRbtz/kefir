# What would get Intel Arena under ten seconds?

On `2535a1b`, [514 fresh checks](README.md#current-arena-suite) took
**56.56 ± 1.46 seconds** without a profiler or memory sampler.
The checker used 405.37 ± 3.35 CPU-seconds and averaged 7.17 ± 0.14 busy
logical CPUs. At that processing rate even perfect use of all eight CPUs
would take **50.67 ± 0.42 seconds**. The ten-second target requires
80.26 ± 0.16% less CPU time at full occupancy.

Mathlib, CSLib and Arena Euler used 527.5193 ± 0.0002 billion instructions
together, 73.040430 ± 0.000037% of the total. Mathlib finished last in all
[four counter runs](evidence/arena-514-formals-runs.csv). Its workers first
appeared after 31.83 ± 1.29 s. By then Mathlib had consumed
26.15 ± 0.74 CPU-seconds. It ran alone for the final 17.98 ± 0.65 s.

In [one Proofiler trace](evidence/arena-514-formals-phases.csv), the Mathlib
checker ran for 25.56 s before dispatch and spent 5.25 s
ready to run. Its eight workers each used 21.11–23.89 CPU-seconds.
Across the suite the four physical cores supplied 105.44–109.03 CPU-seconds
each, counting both hardware threads. While other exports were still running,
Mathlib workers accumulated 35.27 s of [runnable time](evidence/arena-514-formals-ready.csv),
including 25.44 s when all eight CPUs were running checkers.
After the other exports finished, the corresponding totals were
7.45 s and 0.00 s. These are sums across workers.
They overlap and cannot be subtracted from elapsed time.

On those workers, `eval_new` and its inlined code accounted for
6,767 of 21,476 instruction samples (31.5%) and
6,290 of 19,894 cycle samples. This identifies a place to study
repeated substitutions. It gives no estimate of how much can be removed.

## Which lookups can the checker skip?

We ran each pair of executables in the orders AB, BA, BA and AB.
Each run started 514 fresh processes. The table gives B minus A over
four pairs with two-sided 95% Student intervals. The intervals describe
the measured binaries with native O3, synthetic PGO, fat LTO and mimalloc.

| Change | Mathlib (G) | CSLib (G) | All instructions (G) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Lookup order alone, control](evidence/arena-514-display-order-runs.csv) | −0.5439 ± 0.0011 | −0.1315 ± 0.0003 | −0.8746 ± 0.0015 | −1.34 ± 8.36 | −0.08 ± 0.30 |
| [Lookup order and reset](evidence/arena-514-display-runs.csv) | −0.5428 ± 0.0015 | −0.1313 ± 0.0004 | −0.8729 ± 0.0021 | 1.68 ± 5.19 | 0.01 ± 0.95 |
| [Universe parameters](evidence/arena-514-formals-runs.csv) | −0.3088 ± 0.0015 | −0.1534 ± 0.0003 | −0.5691 ± 0.0018 | 1.03 ± 2.56 | 0.46 ± 0.44 |

G means billions of retired user instructions. In the first two pairs
of builds, A is `812b181`. A variable lookup can use a binding already
present in the [lexical display](../../src/check/environment/kernel/dag/heap.rs).
A miss still checks the numeric bound. Both paths charge the full
logical distance for a valid lookup. The [control](evidence/arena-514-display-order-exports.csv)
changes the order alone. A regression test showed that after resuming
the same evaluator, resetting the root alone let an empty scope return
a parent from the previous graph. The release (`798d7e3`) clears the
cached depth as well. All [verdicts, work charges and managed peaks](evidence/arena-514-display-exports.csv)
matched the baseline. The 54 stress tests together used
0.265 ± 0.016 million more instructions.

The final comparison starts at `798d7e3`. The [universe summary](../../src/syntax/levels/helpers/substitution/scope.rs)
assigns each canonical name one bit. If the number of bits equals the
number of parameters, each name must be known and distinct. The checker
can verify covered roots without allocating a duplicate table. It checks
closedness in order and returns to the ordered walk at the first uncovered
root to preserve which error comes first. Tests include distinct wire IDs for
the same name, repeated untracked names and competing invalid roots.

In `2535a1b`, [charged work](evidence/arena-514-formals-exports.csv)
fell on 19 inputs and stayed constant on the rest. That saved
32,857,090 work units. All managed peaks stayed constant.
The 54 stress tests together used 4.065 ± 0.129 million more instructions.
All published results matched. An incomplete summary can still add work
before the ordered walk, which can matter near a resource limit.

The increase in [simultaneous RSS](evidence/arena-514-formals-resident.csv)
was 0.458 ± 0.439 GiB. The process checking `perf/magma-list-pair-n21`
contributed to three of the four peaks on the new build and none on the
previous one. At the respective peak timestamps its contribution rose by
0.417 ± 0.443 GiB. Subtracting that process at *every* sample and finding
each maximum again leaves a difference of 0.041 ± 0.203 GiB. This locates
the overlap. The experiment cannot tell how the other processes would
have run in its absence.

A separate [Std experiment](evidence/arena-514-display-frontend.csv)
used four pairs of user-mode hardware counter groups per build. With
the change to binding lookup, the estimated frontend share went from
29.59 ± 0.41% to 29.18 ± 0.24% of slots. Retiring went from 36.84 ± 0.43%
to 36.78 ± 0.21%. For this four-wide Intel core we divided undelivered
and retired slots by twice the cycles times (1 + single-thread ticks /
reference ticks). The tick ratio comes from the adjacent run of the
same image. This approximation assumes similar sibling activity between
runs. It cannot separate backend stalls from speculation losses.

### What happens when the checker tries to skip building a proof?

In the [earlier Mathlib worker profile](evidence/arena-514-traversal-phases.csv)
we classified the two `eval_new` bodies by following their calls from
the original declaration. Of 6,372 cycle samples in this function,
4,242 landed in the code for substituting into typed expressions.
After skipping nested calls to the same function, [1,978 of those
samples](evidence/arena-514-display-callers.csv) had `open_body` as
the nearest visible caller and 1,670 had `derive_uncached`. This makes
repeated instantiation inside checking a better target than the
initial read alone. Inlining limits how precisely these samples can
identify the operation responsible.

Following the [source comparison in Lean-meat](https://github.com/adelardw/lean-meat/blob/d06de69aa3ba8db4e4be0b826d1610c677e81aea/src/walk.rs#L1028-L1066),
we tried checking an application against its expected type after opening
matching binders. A match still requires checking every argument. On a
miss, the first version checked the entire application as usual. The
second kept earlier judgments and checked the unresolved argument against
its instantiated domain.

[Two mirrored blocks per pilot](evidence/arena-514-display-screens.csv)
used native O2 builds of `812b181`. Each cell gives the relative change
in retired user instructions against its own control, with a 95% Student
interval. These small screens measure fixed images. The full-suite comparisons
above used separately trained release builds.

| Trial | Std | CSLib |
| --- | ---: | ---: |
| Restart at the application | 1.1189 ± 0.0040% | 1.2565 ± 0.0004% |
| Keep the checked prefix | 2.3450 ± 0.0022% | 2.1863 ± 0.0018% |
| Look for reusable domains after a changed argument | 0.0993 ± 0.0009% | 0.1107 ± 0.0014% |
| Also reuse matching domain judgments | 0.0608 ± 0.0003% | 0.0703 ± 0.0013% |
| Prove distinct formal names by counting bits | −0.1481 ± 0.0014% | −0.1766 ± 0.0008% |
| Group the two valid identity-substitution cases | −0.0266 ± 0.0013% | −0.1548 ± 0.0009% |

For the last row, only a typed identity substitution may reuse an original
expression. An earlier prototype could return the vacant marker as a
value on an empty lookup in the private API. A regression test caught it.
The measured version in the table checks for vacancy. It remains a pilot.

A [diagnostic build](evidence/arena-514-display-demand.csv) ran the
ordinary check even after success. The 3,874 matches on Std accounted
for only 0.026% of ordinary steps in the measured proof bodies. On
CSLib, 11,835 matches accounted for 0.034%. Trying the direct path
already used more steps than checking those bodies normally.
[Four blocks of generated cases](evidence/arena-514-display-synthetic.csv)
also favored the control. At eight nested calls the two versions added
7.917 ± 0.002% and 8.034 ± 0.001% instructions. The three builds agreed
on [64 checks](evidence/arena-514-display-fixtures.csv), including
16 accepts, 12 rejections and 36 semantic declines. Declines supply no
evidence of successful checking.

A separate experiment shared `f #i` across binder depths when `f`
was closed over term variables and the selected binding was identical.
Recording the eligible operand cost 0.3896 ± 0.0005% more
instructions on Std. Using the new key raised the total increase to
0.7547 ± 0.0025%. We kept the original representation.

## Where did the checker save instructions?

We compared [three executables in four blocks](evidence/arena-514-traversal-runs.csv).
A was `a71a382`. B (`98fb4ce`) reuses short binding paths. C (`812b181`)
also batches the raw-universe traversal. The four blocks ran in the
orders ACB, BCA, BCA and ACB. Each run started 514 fresh checks.
The builds used native O3, synthetic PGO, fat LTO,
mimalloc and eight proof workers on the same Intel host.

| Paired change | Mathlib (G) | CSLib (G) | All instructions (G) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Binding paths, B − A | −0.9885 ± 0.0005 | −0.2652 ± 0.0005 | −1.5012 ± 0.0008 | 0.07 ± 3.08 | −0.07 ± 0.12 |
| Universe traversal, C − B | −0.7473 ± 0.0013 | −0.4018 ± 0.0005 | −1.1484 ± 0.0004 | −0.32 ± 2.55 | 0.42 ± 0.55 |
| Combined, C − A | −1.7358 ± 0.0016 | −0.6670 ± 0.0004 | −2.6496 ± 0.0010 | −0.25 ± 0.80 | 0.35 ± 0.53 |

G denotes billions of retired user instructions. Intervals
are two-sided 95% Student intervals over paired differences.
All [514 verdicts, work charges and managed peaks](evidence/arena-514-traversal-exports.csv)
matched across the three builds. The [RSS samples](evidence/arena-514-traversal-sampling.csv)
measure concurrent residency. The two changes together saved
**0.3648 ± 0.0001%** of user instructions. The timing intervals include
zero. The 54 stress tests together used 2.88 ± 0.84 million more
instructions. The confidence intervals describe repeated runs of
these three binaries. They do not capture variation from retraining.

**Binding paths.** Reading a distant local variable leaves a sequence
of parent links in a worker’s [lexical display](../../src/check/environment/kernel/dag.rs).
The next expression may need only the environment a few links up.
When the root and depth match, that parent is already available. A
short miss still follows the original links. The empty parent can
end a path but cannot supply a variable. Each lookup still pays its
full logical distance.

**Universe traversal.** Some exported levels require special handling
after substitution. The [reachability check](../../src/check/environment/raw_universe.rs)
looks for a path from the current declaration to such a level or to
a marked declaration. Applications and many binders supply two
children directly. The checker visits consecutive pairs in queue order,
reserving enough work and space for two new children per visit. It stops
before a different shape, a capacity boundary or an out-of-order child.
The original loop handles the
first remaining row, including any error and rollback.

A [separate counting build](evidence/arena-514-traversal-counts.csv) recorded these
events on individual exports. Short lookups skip one through seven
bindings. Each paired row contributes two child references, including
duplicates. Std did not need raw-universe traversal.

| Export | Short hits / lookups | Parent links avoided | Paired rows / rows visited |
| --- | ---: | ---: | ---: |
| Std | 3,070,579 / 7,386,041 | 10,516,459 | — |
| CSLib | 16,015,563 / 37,729,414 | 59,978,006 | 14,567,646 / 15,067,570 |
| Mathlib | 59,370,604 / 131,816,132 | 217,156,724 | 26,693,344 / 27,482,215 |

<details>
<summary>Which explanation did the controls support?</summary>

A [one-byte change](evidence/arena-514-traversal-activation.csv) switched on the
raw-universe walk in a synthetic proof. Both inputs use 32,768 leaves
and 65,534 applications in a balanced tree. An unused level is either
`imax(u, 0)` or `imax(u, 1)`. Subtracting inactive from active within
each of six reversed pairs gives 4,635,283 ± 782 extra instructions with
the original loop and 3,470,317 ± 1,688 with batching. That saves
17.777 ± 0.035 instructions per application on this tree. The comparison
used native O2 binaries and identical accounting within each input.

Separate [native O2 trials](evidence/arena-514-traversal-screens.csv) kept whole
template applications in a worker-local table. One form held syntax
and variable positions. A second reused graph values independent of the
local bindings and universe substitution. The last linked values under
one exact universe instance, trading one operand slot for its key.
Each cell shows the percent change in retired user instructions for
two reversed pairs against the unmodified O2 checker. The intervals
describe repeated execution of each fixed build.

| Trial | Std | CSLib |
| --- | ---: | ---: |
| Remember syntax and variable positions | 0.1159 ± 0.0005% | 0.1099 ± 0.0016% |
| Reuse closed operands | −0.1791 ± 0.0007% | 0.0697 ± 0.0013% |
| Link under an exact universe instance | −0.3085 ± 0.0007% | 0.1719 ± 0.0019% |

The instance key helped most on Std but cost the most on CSLib. We
left these tables out. Filling the lexical display ahead of demand
also cost extra instructions on Std (0.4198 ± 0.0004%,
including short path reuse).

We also tested returning a cached variable before checking the numeric
bound on the chain. Against C, this changed instructions by
−0.0533 ± 0.0006% on Std
and −0.1121 ± 0.0023% on CSLib
in two reversed pairs with PGO. These trials cover only those two
exports and are excluded from the 514-check result.

A separate O2 trial skipped rechecking a lambda’s domain only if it
was the identical graph value as the domain of an already formed
function type. This changed instructions by −0.0900 ± 0.0012%
on Std and −0.0353 ± 0.0026% on CSLib, with managed
peaks rising by 48,496 and 5,552,912 bytes respectively. The two pairs
measure performance on those inputs. This trial would also need a
review of formation guarantees at every call site before adoption.

</details>

<details>
<summary>Earlier worker overlap on a71a382</summary>

In the [earlier trace](evidence/arena-514-supports-phases.csv), Mathlib workers spent 34.84 CPU-seconds ready to run.
Three incomplete thread exits leave at most 27.08 ms of unobserved CPU time.

[Splitting the worker timeline](evidence/arena-514-supports-ready.csv) at the end
of the last other export explains much of the ready time. The eight
workers overlapped other exports for 9.13 seconds, compared with 2.83 s
in the [previous trace](evidence/arena-514-fields-phases.csv). Summed
across workers, 33.68 of 34.84 ready seconds fell in the overlap.
For 29.71 of those seconds all eight logical CPUs were running Kefir.
After the overlap, ready time was 1.16 seconds versus 0.98 s previously.
These two traces illustrate how other exports affect the wait. They
cannot isolate a scheduling change.

Before dispatch, Mathlib’s checker spent 25.57 seconds
running and 4.34 seconds runnable. Of 2,867 cycle
samples in that interval, 501 landed in `check_here`
and 750 in `publish_dense_run`. After dispatch, `eval_new`
accounted for 6,929 of 21,528 Mathlib worker instruction samples
(32.2%), including inlined code.

</details>

## What does a collision cost?

A declaration must account for every universe parameter in its type and
value. Kefir stores this information in two bytes per expression. Sets
that fit in 15 bits go directly in the summary. A set requiring higher
bits gets an index into a table of immutable 128-bit masks. When two
masks mapped to the same slot, the second expression lost its summary.
Its parents could lose theirs too. The checker then had to walk the syntax.

The [lookup](../../src/syntax/levels/helpers/substitution/scope.rs)
now tries the other three masks in the same 64-byte group on a collision.
It compares the full mask and never overwrites a different one. A full
group still triggers the ordered check. The last group has three usable
slots because the highest code means unknown.

On [all 514 inputs](evidence/arena-514-supports-exports.csv) the two builds used
identical managed peaks. Charged work dropped by 43,020,597 units on six
inputs, including 39,053,789 on Mathlib. It stayed unchanged on the other
508. The [four paired runs](evidence/arena-514-supports-runs.csv) compared `9be461d`
(A) with `a71a382` (B), in AB, BA, BA, AB order. We rebuilt and retrained
[both binaries independently](evidence/arena-514-supports-rebuilds.csv) and repeated
AB, BA. Each row gives the mean B − A with its own 95% paired Student
interval. These intervals describe variation between runs of fixed
binaries. Two builds per revision give limited evidence about training
variation.

The second build of `a71a382` reproduced the first binary byte for byte.
On `9be461d`, 2,467 of 2,730,782 bytes in the executable’s `.text`
section differed between builds. The rebuild receipts include hashes
of the training files and merged profiles. The original builds did
not retain the profile hashes.

| Build | Mathlib (billion instructions) | All 514 (billion instructions) | CPU (s) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| First | −1.4344 ± 0.0017 | −1.5756 ± 0.0022 | −4.32 ± 10.75 | −3.00 ± 5.56 | 0.08 ± 0.45 |
| Retrained | −1.4335 ± 0.0023 | −1.5750 ± 0.0026 | 3.61 ± 55.97 | 0.57 ± 2.27 | 0.09 ± 0.13 |

Giving each build pair equal weight changes the suite total by
−1.5753 ± 0.0035 billion instructions and elapsed time by
−1.22 ± 22.69 s. These 95% intervals use two independent
training pairs as the units of observation. Both series ran on a
shared host. Neither is a controlled idle measurement.

## Where does the evaluator repeat work?

[Two diagnostic builds](evidence/arena-514-supports-counts.csv) counted context
misses for application expressions. Consider open original syntax without
an exact single-variable mask, including rows with only a range. On CSLib,
9,815,596 of 19,655,801 misses returned a graph value that already existed.
On Std it was 2,792,081 of 5,688,111. A miss includes a probe that the
secondary directory satisfied.

For each result we recorded the preceding completed miss that returned
that value in that graph. On CSLib, 6,361,780 repeats changed the source
row and binding mask while keeping the same universe key. Only 112,972
repeated the entire key. Identical results alone cannot authorize reuse.
The measurements include every successful miss and count nested work
separately. The counters agreed across builds and reproduced the original
work charges. The second build added 192 managed bytes for vector headers.
The auxiliary history is outside the budget, so these runs supply no
estimate of production memory use.

[bee-lean](https://github.com/ma4ypic4y/bee-lean/blob/f3e7ba68015e963e8763ff8588c1ba03f7034f42/src/alike.rs#L1-L28)
uses a structural match together with a mapping that preserves variable
types and local definitions. The corresponding question for Kefir is
whether a cheaper check can preserve just one completed judgment under
such a mapping. A reused result still has to satisfy the new expectation.
Searching for a uniform shift of the variables at each eligible source
miss changed Std instructions by 6.3945 ± 0.0020%.

[Native O2 trials](evidence/arena-514-supports-screens.csv) used two reversed pairs
per comparison. Against the unchanged evaluator, checking terminal
applications directly added 1.6302 ± 0.0001% instructions on Std.
Delaying unused operands saved 59.02 MiB of managed capacity but added
6.5896 ± 0.0011% instructions. Keeping immutable argument spans let
the direct checker reuse compiled signatures. With eager operands this
saved 0.3907 ± 0.0011% relative to the direct checker alone. It still
used 1.2330 ± 0.0008% more instructions than the original evaluator.

A separate shortcut reused one more domain after a verified argument
prefix when the replacement had the exact same verified intrinsic type.
It changed Std instructions by −0.0630 ± 0.0002%. Testing that
condition and discarding the answer cost 0.1309 ± 0.0014%.
The universe table change gave −0.1366 ± 0.0013% on Std and
−0.0579 ± 0.0006% on CSLib before the release trials.

## When can the checker skip building a record?

Consider `(makeRecord args).field x`. The checker can sometimes get the
function in `field` without evaluating its siblings. It still verifies
`args`, the projection and `x`. The shortcut requires a visible definition
whose literal lambdas consume exactly the supplied arguments and whose
body applies the sole constructor of the requested family to all of its
parameters and fields. The field opens under the current arguments and
universe instance.

The [full comparison](evidence/arena-514-fields-runs.csv) used four blocks ordered
ABC, CBA, CBA, ABC. A is `c437407`. B remembered a field's syntax on its
definition. C (`9be461d`) instead stores the selected operand on the projection
when applying it. Two calls with different final arguments can share
the function. The tagged word cannot serve as a type or normal form.
A direct request for the normal form can overwrite it.

Each change below is a paired mean and 95% Student interval on fixed
PGO binaries. Instruction counts are in billions.

| Change | Std | CSLib | Mathlib | All 514 | CPU s | Elapsed s | Peak RSS GiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| B − A | 0.2869 ± 0.0001 | −0.2410 ± 0.0001 | −1.9608 ± 0.0011 | −1.2018 ± 0.0014 | −0.12 ± 9.45 | −0.31 ± 1.34 | −0.03 ± 0.40 |
| C − B | −0.0883 ± 0.0002 | −0.1440 ± 0.0004 | −0.3230 ± 0.0014 | −1.0594 ± 0.0016 | −7.40 ± 15.76 | −0.78 ± 1.85 | 0.07 ± 0.21 |
| C − A | 0.1986 ± 0.0002 | −0.3850 ± 0.0003 | −2.2838 ± 0.0022 | −2.2612 ± 0.0024 | −7.52 ± 7.96 | −1.09 ± 1.36 | 0.04 ± 0.48 |

The [per-export results](evidence/arena-514-fields-exports.csv) show where C costs
more. Relative to A, Init used 180.27 ± 0.24 million more
instructions and Cedar used 195.85 ± 0.26 million more.
Across the 54 stress checks, instructions changed by −32.36 ± 0.06
million. Managed peak capacity fell on 9 exports and rose on 7.
The largest increase was 23.13 MiB on Init. The changes for Mathlib
and CSLib were +8.0 MiB and −5.0 MiB. These are deterministic charges.
The graph row is still 32 bytes.

<details>
<summary>Why cache a projection? What else did we try?</summary>

A [diagnostic](evidence/arena-514-fields-counts.csv) counted successful selections
and later requests for the same subject within each worker graph. An
early direct-mapped prototype saw 268,691 revisits in 298,391 selections
on Std and 622,795 in 1,040,430 on CSLib. Only 1,565 and 44,996 of those
revisits selected a different field. That suggested keeping the selected
operand on the existing projection. These counts include shapes excluded
by the final saturation and projection checks. They describe the prototype
and do not predict time saved.

The [standalone screens](evidence/arena-514-fields-screens.csv) used two reversed
blocks each. Entries are paired percentage changes in user instructions,
with 95% intervals. The first row used PGO. The rest used native O2.

| Variant | Std | CSLib |
| --- | ---: | ---: |
| Direct-mapped syntax plans | 0.8240 ± 0.0040 | −0.4056 ± 0.0006 |
| Syntax on the definition | 0.8594 ± 0.0008 | −0.3159 ± 0.0016 |
| Remember a field after whole-record reduction | 0.0181 ± 0.0005 | 0.0292 ± 0.0024 |
| Remember it and skip its siblings | 0.6026 ± 0.0002 | −0.4261 ± 0.0008 |
| Compare adjacent binders together | 0.0347 ± 0.0005 | — |
| Compare captured values across binder depths | 0.0955 ± 0.0022 | — |
| Decode from the parser's two SIMD registers | −0.0264 ± 0.0014 | — |
| Pack both shuffle masks into one | 0.0020 ± 0.0020 | — |

Storing the operand by itself cost instructions on both inputs. The
combined change helped CSLib and still cost work on Std. Reusing the
SIMD registers saved a small number of instructions but required
37,952 additional bytes of lookup tables in the two-mask build.

</details>

## What did faster universe comparisons and name lookup save?

We compared three [release binaries](evidence/arena-514-maxima-runs.csv) in four
blocks ordered ABC, CBA, CBA, ABC. A is `e11e3d9`. B adds the universe
comparison in [`9168e46`](https://github.com/SaveTheRbtz/kefir/commit/9168e46fd55161c833dfe78b39bb3d3ae5a17279).
C adds the name index in `c437407`. Each entry is a paired change with
a 95% Student interval. Instruction counts are in billions.

| Change | Std | CSLib | Mathlib | All 514 | CPU s | Elapsed s | Peak RSS GiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| B − A | −2.0069 ± 0.0002 | −1.7183 ± 0.0002 | −8.7315 ± 0.0017 | −12.4921 ± 0.0016 | −5.70 ± 2.04 | −0.98 ± 1.37 | 0.02 ± 0.22 |
| C − B | −0.0534 ± 0.0002 | −0.5960 ± 0.0005 | −0.9945 ± 0.0015 | −1.8319 ± 0.0017 | 4.46 ± 7.44 | 0.25 ± 1.35 | 0.11 ± 0.65 |
| C − A | −2.0604 ± 0.0002 | −2.3143 ± 0.0007 | −9.7260 ± 0.0011 | −14.3240 ± 0.0015 | −1.23 ± 8.68 | −0.72 ± 1.42 | 0.12 ± 0.67 |

For 3.2, the [universe comparison](../../src/check/environment/kernel/levels.rs)
can prove `succ (max u v) = max (succ v) (succ u)` by matching the
greatest offset on each identical leaf and the constant floor.
It treats `imax` as opaque. Any uncertainty or a 65th leaf goes to
the full comparison. A and B had identical work and managed peaks on
all nine [3.1 exports](evidence/arena-514-maxima-exports.csv).

In [52 generated checks](evidence/arena-514-maxima-controls.csv), each release gave
25 accepts, 14 rejections and 13 declines. The declines were existing
`support.semantic` results on 3.2 negative cases. The controls include
different floors, guards, shared subtrees, long successor
chains and expressions on either side of the 64-leaf limit.

For [names](../../src/syntax/names.rs), the first child of a canonical
prefix fits on the existing 24-byte row. Only distinct siblings after
the first need hash entries. The change in managed peak was
−8.0 MiB on Std, −32.0 MiB on CSLib and
−64.0 MiB on Mathlib in every block. Together the changes reduced
managed peaks on 208 inputs and left the other 306 unchanged.
Sampled peak RSS also depends on when the checks overlap.

The 54 stress cases changed by −29.00 ± 0.06 million instructions
in total. The change on `perf/gf3-matrix-product` alone was
0.59 ± 0.01 million.

<details>
<summary>Which local results held up?</summary>

[Two reversed pairs](evidence/arena-514-maxima-screens.csv) per input measured
each alternative independently against the same source revision.
Changes are percentages of user instructions with 95% Student intervals.
The release screens used synthetic PGO and fat LTO. The other trials
used native O2. No full-suite effect is implied for those trials.

| Change | Std | CSLib |
| --- | ---: | ---: |
| Universe comparison, release | −6.2509 ± 0.0002 | −1.4226 ± 0.0011 |
| First child alone, release | −0.1547 ± 0.0078 | −0.4914 ± 0.0003 |
| Stop at a closed prefix | 0.5751 ± 0.0005 | — |
| Save its ordered operands | 0.4972 ± 0.0021 | — |
| Separate nested applications, retain cache probes | 0.0425 ± 0.0018 | −0.0238 ± 0.0018 |
| Also bypass inner probes | 0.7232 ± 0.0023 | 1.8214 ± 0.0010 |
| Locate a field, still build the constructor | 0.1620 ± 0.0060 | 0.3526 ± 0.0013 |
| Construct only the requested field | 0.9341 ± 0.0013 | −0.1928 ± 0.0004 |
| Cache the field selection plan | 0.7232 ± 0.0024 | −0.4264 ± 0.0008 |
| Encode adjacent binding runs | 2.1596 ± 0.0020 | — |
| Also skip links on lookup | 2.0374 ± 0.0007 | — |

A projection on a fully applied definition can sometimes read a field
from its literal constructor body. Skipping the other fields helped
CSLib and hurt Std. Checking for that pattern alone cost instructions
on both. Reusing the field expression for the same definition, arity,
family and index changed Mathlib instructions by
−0.8219 ± 0.0119%. The plan also kept the last binding
pending until a miss. These changes are experimental.

For bindings, the jump saved part of the cost of encoding
the run length in the parent word. Even reads that never jumped had
to decode the parent.

</details>

## When can a signature rule out a proof?

When comparing two terms, the checker may derive their types solely to
determine whether proof irrelevance applies. For a constant returning
`Nat`, the answer is already known. The same holds for a function
returning a value of type `α` when `α : Type u`. For `α : Sort u` the
checker must allow for proofs since `u` could be zero.

[The checker](../../src/check/environment/kernel/dag/compare.rs)
inspects the visible signature on demand. It remembers how many
arguments can be supplied while the result is guaranteed to live above
`Prop` for every universe assignment. This covers partial applications
because a Pi with a result above `Prop` also lives above `Prop`. Unknown
cases and extra arguments still use the existing type derivation.
This shortcut cannot establish equality or verify an operand.

Across [four paired runs](evidence/arena-514-data-results-runs.csv), `e11e3d9` saved
**3.891 ± 0.003 billion instructions (0.5199 ± 0.0004%)** against `7f7c63d`.
The paired changes were −0.12 ± 1.65 seconds elapsed, −0.50 ± 3.08
CPU-seconds and +0.28 ± 0.49 GiB peak sampled RSS. Intervals are
95% Student intervals on fixed binaries. The 54 stress inputs changed by
−3.29 ± 0.54 million instructions in total.

| Export | Proof queries skipped | Change in graph rows | Replays | Change in instructions (billions) | Change in managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Mathlib | 2,145,253 | -724,965 | 1280 → 1276 | −2.8127 ± 0.0023 | −3.0 |
| CSLib | 494,923 | -139,447 | 664 → 662 | −0.6514 ± 0.0004 | −4.8 |
| Std | 83,697 | -2,394 | 629 → 629 | −0.0684 ± 0.0002 | −0.3 |
| Con Leche | 57,083 | +2,198 | 704 → 704 | +0.1821 ± 0.0002 | −6.4 |

[Diagnostic builds](evidence/arena-514-data-results-replays.csv) counted graph rows and
replays on frozen workers. Each reproduced its production build’s
work and managed peak on the same input. A replay means a graph attempt
returned the obligation to the ordinary checker. The [instruction
counts](evidence/arena-514-data-results-exports.csv) include the cost of those retries.
Con Leche used more instructions despite skipping 57,083 queries.
It created 2,198 more graph rows with no change in retries. These
counts do not isolate the cause of the regression.

## Checking nested binders in pairs

When a lambda body starts with a second lambda, its expected type
often exposes a matching pair of Pi binders. [The checker](../../src/check/environment/kernel/dag/typing.rs)
can then skip constructing the inner lambda and Pi nodes. It checks
the inner domain against the expected one, opens both bodies with
the same fresh variable and checks the result. Returning to ordinary
checking after each pair lets later uses reuse that result.

An earlier experiment remembered only the most recent tail. Alternating
between two shared tails at size 128 added 1,088,829 charged work units
over the baseline with that policy, compared with 568 when checking
in pairs. The [scaling test](../../src/check/environment/kernel/dag/typing.rs)
exercises this pattern at sizes 32 and 128.

Across [all 514 inputs](evidence/arena-514-binder-pairs-exports.csv), the change from
`33253c9` to `7f7c63d` saved 0.4678 ± 0.0002% of instructions. Elapsed time
changed by −0.56 ± 1.02 seconds and sampled peak RSS by −0.31 ± 0.43 GiB.
The changes use four pairs in AB, BA, BA, AB order and 95% Student
intervals on these fixed PGO builds. They exclude training variation.
All nine library exports used fewer instructions. The largest increase
was 24,000 ± 1,000 instructions on `perf/app-lam`. The 54 stress cases
together saved 19.50 ± 0.05 million instructions. Managed capacity rose
by 6.83 MiB for Mathlib and 16.64 MiB for con-leche, even as both checks
used less work. Managed capacity counts reservations. The sampler measures
resident pages across all active checkers.

| Export | Inner binders checked directly | Graph rows avoided | Worker retries | Change in instructions (billions) |
| --- | ---: | ---: | ---: | ---: |
| std | 133,345 | 161,564 | 629 → 629 | −0.1692 ± 0.0001 |
| cslib | 387,410 | 595,196 | 664 → 664 | −0.5848 ± 0.0005 |
| mathlib | 711,309 | 1,110,471 | 1,280 → 1,280 | −1.2182 ± 0.0020 |

[Diagnostic builds](evidence/arena-514-binder-pairs-replays.csv) count new graph rows
and worker attempts, including work later discarded. Each reproduced
the work charge and managed peak of its corresponding optimized build.
The instruction counts come from the uninstrumented binaries.

<details>
<summary>Can signature evaluation borrow arguments instead?</summary>

We tested [Lojok’s approach](https://github.com/pmatos/lojok/blob/664346b4ba8a0b5aa0d5a47a321fce2bfff67faa/docs/m7-instructions.md#L66-L119)
on the uncompiled part of a dependent function type. An application
already owns an immutable list of arguments. While checking its type,
only the checked prefix may serve as an environment. We visited up
to 32 open terms directly before returning to ordinary evaluation.

| Native O2 trial | Std instructions | CSLib instructions |
| --- | ---: | ---: |
| Borrow variables alone | 0.19528 ± 0.00076% | 0.30301 ± 0.00004% |
| Recurse into applications and binders | 1.98771 ± 0.00657% | 2.60039 ± 0.00212% |
| Reuse single captures | 1.52857 ± 0.00280% | 2.07456 ± 0.00048% |
| Check every capture on applications | 0.64270 ± 0.00243% | 0.67226 ± 0.00120% |
| Also cache binders and fold the call key in one pass | 0.24101 ± 0.00111% | 0.14584 ± 0.00091% |

[Two pairs per trial and input](evidence/arena-514-binder-pairs-controls.csv)
compare each variant with the same source baseline in reverse orders.
Intervals cover execution variation at 95% confidence. The full lookup
compared every selected value against an earlier argument span under
the same expression and universe instance. A mutation comparing only
the nearest value failed when two calls differed in an older binding.
All five variants increased instructions on both inputs.
We kept the ordinary signature evaluator.

</details>

## Which costs disappeared on the December 27 suite?

Each comparison covers four pairs in AB, BA, BA, AB order on Intel
Linux. Changes are B minus A. The intervals are two-sided 95% Student
intervals for fixed native O3 binaries with synthetic PGO and fat LTO.
Both comparisons used the same intermediate binary. Every run
matched all 514 published results under the accounting policy.

| Change | User instructions (billions) | Elapsed (s) | Peak RSS (GiB) | Libraries using fewer instructions |
| --- | ---: | ---: | ---: | ---: |
| [Dense reader](evidence/arena-514-dense-reader-runs.csv) | −1.465 ± 0.011 | −0.18 ± 2.00 | 0.321 ± 0.435 | 9/9 |
| [Typed arguments](evidence/arena-514-typed-arguments-runs.csv) | −0.685 ± 0.002 | 1.02 ± 3.75 | 0.237 ± 0.411 | 9/9 |

### Reading consecutive applications

The [reader trace](evidence/arena-514-dense-reader-phases.csv) overlapped
a diagnostic build. Use its samples for attribution. It represents a
different load from the timing runs.

[`0a727ac`](https://github.com/SaveTheRbtz/kefir/commit/0a727ac6e47ef2aeb72492a60cead055626f9361) advances the remaining byte slice inside a separate
function. Parsing, reservation and the first refused line follow the same
rules. [Every export](evidence/arena-514-dense-reader-exports.csv) retained
its exact work charge and managed peak. Mathlib’s instruction count changed
by −0.6187 ± 0.0111 billion. Its CPU time before worker
launch changed by −0.40 ± 1.23 s.

[Generated chains](evidence/arena-514-dense-reader-scaling.csv) expose
a tradeoff. Subtract the 20,000-row count from the 200,000-row count and
divide by the 180,000 added rows. With short binding masks the change
was −10.937 ± 0.007 instructions per application. With wide bindings
it was **+5.059 ± 0.024** instructions and −3.42 ± 1.40 cycles.
These are four paired slopes. The instruction saving depends on the
input mix.

The [suite peak samples](evidence/arena-514-dense-reader-peaks.csv) also
show how concurrent checks affect memory. In pair one,
`perf/magma-list-pair-n21` took 12.57 s in A and 24.07 s in B.
Both runs retired 12.475 billion user instructions on this input.
At B’s suite peak, this process contributed 600 MiB alongside Mathlib,
CSLib and Cedar. It had exited by A’s peak. All pairs count toward
the RSS comparison.

### Skipping values discarded by a typed lambda

[`33253c9`](https://github.com/SaveTheRbtz/kefir/commit/33253c946485228c1bb3d05c0825dc59c9669d3b) checks a lambda body for the innermost variable before
constructing its argument. A closed body or a complete mask can prove
absence. An uncertain scope still demands the value. A recursive branch
can likewise discard its induction hypothesis. When a lambda prefix
ends early, the rest of the arguments must be forwarded, including the
hypothesis. Original source applications still need every premise.

A [separate counting build](evidence/arena-514-typed-arguments-demand.csv)
reproduced the [release work and managed peaks](evidence/arena-514-typed-arguments-exports.csv)
on each input below. The counts cover attempted substitutions, including
work later retried. A discarded operand might have hit a cache. The
counts alone cannot predict the instruction change.

| Export | Typed binders | Operands skipped | Recursive branches | Hypotheses skipped | Hypotheses forwarded |
| --- | ---: | ---: | ---: | ---: | ---: |
| std | 1,594,058 | 259,972 | 178,334 | 126,655 | 6 |
| cslib | 3,264,508 | 805,398 | 344,587 | 199,292 | 20 |
| mathlib | 6,405,763 | 1,626,795 | 808,187 | 350,944 | 43 |

### Why could fewer retries cost more?

All nine libraries used fewer instructions with the evaluator change,
saving 802.25 ± 1.91 million in total. The 54 stress tests cost
120.29 ± 0.22 million more. Two regressions stood out. Other tests
offset part of the increase.

| Export | Extra instructions (millions) | Retries A → B | Steps inside retries A → B |
| --- | ---: | ---: | ---: |
| `magma-string-pair-n9` | 119.639 ± 0.008 | 62 → 60 | 9,148,223 → 9,840,090 |
| `loop-unfolded-once-bad` | 16.026 ± 0.017 | 19 → 19 | 1,037,058 → 1,121,407 |

[Cache counters](evidence/arena-514-typed-arguments-replays.csv) and
[per-declaration measurements](evidence/arena-514-typed-arguments-declarations.csv)
came from separate builds that matched release accounting. On the
string case, both runs spent 16,398 graph steps on the declaration
with local name ID 13,649. Its ordinary check grew from 7,560,864 to
8,269,099 steps. That single increase exceeded the net extra work on
the export. The two missing retries had cost just 15,452 steps together.
On the negative loop case the failing declaration with local name ID
8,546 accounted for 84,615 more ordinary steps. Both builds rejected it.

In [two reversed O2 pairs](evidence/arena-514-typed-arguments-controls.csv),
skipping lambda operands alone added 6.004 ± 0.001% on the string
case with the prior reader. Delaying recursive calls alone added
6.555 ± 0.001% with the new reader. Each comparison holds the reader
fixed. Either change can expose the regression.

To test whether the earlier declarations mattered, two more builds
[retired the saved graph](evidence/arena-514-typed-arguments-cold.csv)
only on entry to the affected declaration. Earlier retry histories
matched their respective controls. On the string case the ordinary
check then took **8,647,644 steps on both builds**. On the negative
case both used **626,154**. Thus the difference depends on the
inherited graph. A blanket reset would cost even more on the string
case. The next question is which retained entries avoided work in A
and went missing in B.

## Can depth and flags share a test?

We need a shallow expression with neither free locals nor metadata to
use its exact binding mask. The [header](../../src/syntax/expressions.rs)
already has all three fields. Rotate a copy to put depth at the bottom,
then mask off everything except depth and those two flags. Either flag
alone exceeds the threshold. This keeps the same 16-byte layout.
The unit test checks the predicate against the separate conditions at
every legal depth with both exact masks and ranges.

In [two pairs per input](evidence/arena-514-binding-filter-controls.csv),
the optimized build saved 0.244 ± 0.004% on Std and 0.2261 ± 0.0003%
on CSLib. In [four full pairs](evidence/arena-514-binding-filter-runs.csv)
[`7d35fb9`](https://github.com/SaveTheRbtz/kefir/commit/7d35fb90cf200c9236837764e827bd7d7523f194)
saved **1.648 ± 0.005 billion user instructions** (0.2180 ± 0.0007%) against
`55b1ced`. The [per-export totals](evidence/arena-514-binding-filter-exports.csv)
show identical work and managed capacity on every input. Elapsed time
changed by 0.11 ± 2.72 s and sampled peak RSS by −0.19 ± 0.39 GiB.
[Direct runs](evidence/arena-514-binding-filter-direct.csv),
[sampling gaps](evidence/arena-514-binding-filter-sampling.csv)
and the [Proofiler trace](evidence/arena-514-binding-filter-phases.csv)
are reported separately.

The [first direct run](evidence/arena-514-binding-filter-overlap.csv)
overlapped packaging and scanning the Windows release on this machine.
It took 62.14 s with 41.52 CPU-seconds of other activity. We repeated
the run and used trials 2 through 5 for the direct estimate. This
separates the known overlap from ordinary shared-host variation.

### Did a fresh training run reproduce the result?

We rebuilt the same source in a clean Cargo target and repeated
synthetic PGO. [Both code sections](evidence/arena-514-binding-filter-retrain-rebuilds.csv)
contained 2,717,854 bytes. The 2,466 differing bytes lay in the
2,524-byte region where eight x86-64 `memchr` routines changed order.
The code outside that region was byte-identical.

In [two additional pairs](evidence/arena-514-binding-filter-retrain-runs.csv)
in opposite orders, the second build changed total user instructions
by 3.078 ± 54.718 million, time by −1.32 ± 4.75 s and
sampled peak RSS by −0.082 ± 1.617 GiB. Every [work charge and
managed peak](evidence/arena-514-binding-filter-retrain-exports.csv)
agreed. The intervals describe repeated runs of these two binaries.
Two builds cannot establish the distribution across training runs.

## How much is it worth spending to avoid a replay?

When a speculative comparison runs out of steps, the graph can still
establish the required type equality another way. If that fails it has
one last chance to compare the two types before starting the declaration
again. The old final allowance was 131,072 steps per probe.

[`55b1ced`](https://github.com/SaveTheRbtz/kefir/commit/55b1cedaeee923443cd370aafeb61b81c8a08544) lets
that last comparison spend up to the work already invested in the
attempt as an alternative to replay. If the attempt has used W steps,
the extra opportunity ends at 2W. All probes of the equation share
that deadline. They keep the previous short allowance, subject to
every outer bound. A timeout never establishes equality.

| Scope of the extension | Std replays | CSLib replays | Mathlib replays |
| --- | ---: | ---: | ---: |
| None | 630 | 673 | 1,305 |
| Once per declaration | 630 | 666 | 1,287 |
| Once per required equation | 629 | 664 | 1,279 |
| Every speculative probe on retry | 629 | 664 | 1,278 |

[One diagnostic per input and rule](evidence/arena-514-equation-retry-strategies.csv)
counted 731,961 Mathlib attempts per rule. A single extension per
declaration could run out before the comparison that needed it.
Renewing it for each probe saved one more replay on Mathlib but would
let sibling probes renew the same allowance. We chose the equation.

[On Mathlib](evidence/arena-514-equation-retry-replays.csv), the graph
spent 26.71 million more steps while replays spent 53.64 million fewer.
These are evaluator steps. The diagnostic builds preceded the graph
insertion change below. Their work charges and managed peaks match
the respective production builds across all three inputs.

In [two release pairs](evidence/arena-514-equation-retry-controls.csv),
the change saved 0.613 ± 0.004% of Std instructions and
0.382 ± 0.002% on CSLib. The negative short-circuit and conditional
controls still rejected and cost an extra 0.086 ± 0.042 and
0.101 ± 0.011 million instructions respectively.

On [all 514 exports](evidence/arena-514-equation-retry-runs.csv) against
`cb5ae9c`, the change saved **4.130 ± 0.001 billion** user instructions
(0.5435 ± 0.0002%). Elapsed time changed by −0.30 ± 1.93 s and sampled peak RSS
by 0.05 ± 0.25 GiB. [By export](evidence/arena-514-equation-retry-exports.csv),
Mathlib changed by −2.0699 ± 0.0014 billion instructions and −83.1 MiB of
managed capacity. CSLib changed by −0.4700 ± 0.0006 billion and −47.9 MiB.
Con-Leche saved 1,278.03 ± 0.03 million instructions and 92.24 MiB.
Euler added 57.39 ± 0.23 million instructions and 65,861 work units.
The 54 stress cases together added 1.67 ± 0.22 million instructions.
Managed peaks fell in six cases and stayed the same on the other 508.
The [direct runs](evidence/arena-514-equation-retry-direct.csv) averaged
59.19 ± 2.65 s. The [RSS sampling gaps](evidence/arena-514-equation-retry-sampling.csv)
apply to the separate counter series.

We also traced the same image twice. With a [compiler build running](evidence/arena-514-equation-retry-contention.csv),
Mathlib started its team at 38.27 s and the workers spent 47.17 CPU-seconds
ready but waiting for a CPU. With [compilation excluded](evidence/arena-514-equation-retry-phases.csv),
those figures were 31.60 s and 33.40 CPU-seconds. These single observations
show why workload overlap matters when interpreting a timeline. Neither
trace contributes to the performance estimates.

## What does a graph insertion need to recompute?

An application that misses the graph directory needs a row and space
for its arguments. The directory page can count down six insertions
per eight slots to its next resize. The edge array can remember how
many entries both the budget and the physical allocation allow.
Only a successful reservation updates that bound. A test forces spare
allocator capacity, exhausts the budget and retries the append.

[`cb5ae9c`](https://github.com/SaveTheRbtz/kefir/commit/cb5ae9cc8a9c5eb5dc2e3d53990d3bf203be38ac)
also uses fixed-length slice copies for one to eight arguments.
The [full comparison](evidence/arena-514-graph-appends-runs.csv)
measures these changes together. All 514 exports retained the same
work charges and managed peaks as `00fd5fc`. The change saved
**5.412 ± 0.005 billion user instructions** (0.7073 ± 0.0007%).
[Instruction changes by export](evidence/arena-514-graph-appends-exports.csv)
include −2.8625 ± 0.0059 billion on Mathlib and −0.9659 ± 0.0004 billion on CSLib.
Elapsed time changed by 0.16 ± 1.65 s and sampled peak RSS by
0.00 ± 0.76 GiB. The [sampling intervals](evidence/arena-514-graph-appends-sampling.csv)
show when a short peak could have escaped observation.

In four [direct runs](evidence/arena-514-graph-appends-direct.csv)
the suite took 60.80 ± 0.89 s. In one separate [Proofiler trace](evidence/arena-514-graph-appends-phases.csv)
the evaluator accounted for 7,087 of 22,986 Mathlib worker instruction
samples in `eval_new` and its inlined code.

An alternative separated application decoding from general syntax.
In [two pairs per input and build](evidence/arena-514-graph-appends-controls.csv),
it saved 0.621 ± 0.003% of Std instructions at O2. Retraining with
the release recipe reversed the sign on Std (+0.006 ± 0.002%) and
cost 0.304 ± 0.001% on CSLib. We kept the common decoder.

Each full comparison uses a separately trained native O3 build per
source revision, synthetic PGO, fat LTO and mimalloc. Four pairs
ran AB, BA, BA, AB. Intervals are 95% Student intervals across
executions of fixed images. They exclude training variation.

### Can a closed function and one captured argument share a key?

For a closed function f, the context table uses (f, 0). For an
application of f to a bound variable we tried (f, value ID + 1).
This preserves the universe and source checks and gives two spellings
at different depths the same key when they read the same value.

In a [four-way O2 screen on Std](evidence/arena-514-graph-appends-unary.csv),
testing the rule on demand added 129.19 ± 2.41 million instructions.
Marking candidates in the reader and consulting that bit saved
11.19 ± 0.16 million compared with marking alone. Including the cost
of marking, the change added 0.3044 ± 0.0004% relative to the unmodified
checker. These two reversed passes used the sources at `00fd5fc`.
We kept the original application keys.

## When is a large natural number cheap to reduce?

For `Nat.rec`, the successor branch gets the predecessor and a recursive
result. It can ignore that result. A million units of fuel can therefore
cost one step. The graph used to give up on *any* literal at least 64.
The ordinary evaluator then checked the entire declaration again.

We counted the [worker attempts](evidence/arena-514-natural-window-replays.csv)
in separate diagnostic builds of `582b6e2` and `ac583b2`. Each reproduced the optimized binary's
work charge and peak managed capacity for each input. An attempt is a
whole declaration. The last column counts each admitted successor step,
including those in attempts that ultimately fell back.

| Export | Worker attempts | Replays before | Replays after | Steps on large literals |
| --- | ---: | ---: | ---: | ---: |
| Std | 104,999 | 985 | 651 | 1,451 |
| CSLib | 426,069 | 1,744 | 736 | 2,737 |
| Mathlib | 731,961 | 3,251 | 1,394 | 4,754 |

### Why keep two limits?

Counting up to 64 large successor steps across one declaration saved
**2.921 ± 0.008 billion** user instructions on the
[whole suite](evidence/arena-514-natural-count-runs.csv). It also
cut [replays](evidence/arena-514-natural-count-replays.csv) to 2,608 across
the three libraries. The aggregate concealed a **12.799 ± 0.001 billion** increase across the 54
[stress tests](evidence/arena-514-natural-count-exports.csv).
We traced two regressions to different places.

* The reader tried an expansion in `perf/short-circuit-and-bad`. No
  proof workers ran on that export. The rejection went from 2.105 to
  14.540 billion instructions (both intervals narrower than ±0.001 billion).
  Peak managed capacity rose by 902.8 MiB. Limiting the whole continuation
  to the argument probe budget reproduced the same cost. Keeping
  the reader's existing cutoff restored both charges.
* Reachability still spent 15.441 ± 0.001% more instructions in the O2
  worker-only test. A single worker attempt took 35.60 million graph
  steps even though it requested only 55 large successors. The work
  *between* requests matters. The [demand log](evidence/arena-514-natural-count-demands.csv)
  shows the longest completed worker attempt using large successors
  on each of three exports with the count limit alone.

Each [worker](https://github.com/SaveTheRbtz/kefir/blob/ac583b2c6141a5221c7b140c2541af9bdcdb84ec/src/check/environment/kernel/dag/reduce.rs)
gets 64 steps for large literals per attempt. In `ac583b2`, the first
step opens a single window of 16,384 graph steps, the existing budget
for an argument probe. Later requests must fit inside that window.
Finishing the last branch can take longer.
A stopped attempt pays for all its work and leaves the full declaration
to the ordinary evaluator. Tests
cover ignored and demanded recursion, a false proof, the reader cutoff
and both worker limits.

The [two-pair controls](evidence/arena-514-natural-window-controls.csv)
hold each binary fixed and reverse the order in the second pair.
We report two-sided 95% Student intervals.
`whole` bounds the continuation. `count` counts large steps everywhere,
`worker` only on workers and `outside-probes` also excludes nested probes.
`stuck` leaves the application unreduced. `window` combines the worker
limits. In release builds, Reachability used 0.101 ± 0.002% fewer
instructions and the two negative probes changed by less than 0.001%
each, with identical work and memory charges on both rejections.

### What did the single deadline save?

[Four matched pairs](evidence/arena-514-natural-window-runs.csv) compared
`582b6e2` (A) and `ac583b2` (B) in order AB, BA, BA, AB. We rebuilt the
candidate with native O3, fat LTO, both graph features and synthetic PGO.
Both releases used mimalloc with the same settings. All 514 results and
exits matched under the [accounting policy](README.md#current-arena-suite).
Intervals are 95% Student intervals on paired differences for fixed
binaries on a shared host. The second A run overlapped a local archive
check. We kept the pair and measured [direct elapsed time](evidence/arena-514-natural-window-direct.csv) separately.

The two limits together saved **9.957 ± 0.009 billion** user instructions
(1.273 ± 0.001%). The paired elapsed change was −0.79 ± 1.71 s, task CPU
−4.97 ± 8.35 s and peak suite RSS −0.14 ± 0.33 GiB. Across the 54 stress
tests the change was −2.30 ± 0.07 million instructions.
[Managed capacity](evidence/arena-514-natural-window-exports.csv) is
the peak allocation charge for one export. It repeated exactly and
cannot be summed to get suite RSS.

| B minus A | User instructions (billions) | Peak managed capacity (MiB) |
| --- | ---: | ---: |
| Mathlib | −4.0814 ± 0.0092 | −54.7 |
| Cedar | −2.0417 ± 0.0002 | −227.9 |
| Euler | −1.5970 ± 0.0004 | −159.8 |
| CSLib | −1.5261 ± 0.0003 | −36.8 |
| Std | −0.2074 ± 0.0001 | +61.3 |

## When should a new countdown start?

A declaration can start from a million, use five successor steps, spend
millions of steps elsewhere and then start again from a million. That
happened in [Std](evidence/arena-514-natural-count-demands.csv).
With a single deadline the second countdown could force a replay.

In [`00fd5fc`](../../src/check/environment/kernel/dag/reduce.rs) we
remember the last predecessor ID. If that value is the next major
premise, the original deadline holds. Another major gets a fresh
deadline. The shared limit of 64 large steps remains in force across
all restarts. The ID comparison only controls speculation. It never
establishes equality or skips checking a premise.

Across Std, CSLib and Mathlib, [separate counters](evidence/arena-514-natural-descent-replays.csv)
recorded 2,608 replays versus 2,781 with a single deadline and 5,980
before either change. Relative to the single deadline, workers spent
41.4 million more steps in the graph and 73.2 million fewer steps
replaying declarations. These are deterministic logical counts from
one diagnostic run per build. Per-export charges matched the release.

The [screening runs](evidence/arena-514-natural-descent-controls.csv)
compare the O2 prototype with the original cutoff and the PGO version
with the single deadline. In [four new release pairs](evidence/arena-514-natural-descent-runs.csv)
against `ac583b2`, the separate deadlines saved **7.000 ± 0.004 billion**
instructions (0.907 ± 0.001%). Elapsed time changed by −0.16 ± 2.87 s, CPU
time by −1.04 ± 18.84 s and peak suite RSS by −0.11 ± 0.43 GiB.
Across the 54 stress tests the change was 0.17 ± 0.21 million
instructions. The [individual counts](evidence/arena-514-natural-descent-exports.csv)
reconcile to each run. The build and interval conventions are the
same as in the comparison above.

| Separate deadlines minus one deadline | User instructions (billions) | Peak managed capacity (MiB) |
| --- | ---: | ---: |
| Mathlib | −2.3482 ± 0.0043 | −33.7 |
| Euler | −2.0018 ± 0.0003 | −109.8 |
| Std | −1.2211 ± 0.0001 | −118.6 |
| CSLib | −0.6430 ± 0.0006 | −25.0 |
| Cedar | −0.5840 ± 0.0002 | −47.0 |
| Reachability | +0.00559 ± 0.00004 | −0.7 |

The first change saved 11.70 ± 0.03 million instructions on Reachability.
The second gave back 5.59 ± 0.04 million. Both paired elapsed-time
intervals include zero. The decision rests on instructions, with lower
per-export memory charges on most affected inputs.

## Does sharing across binder depths repay the reader?

A [separate O2 experiment](evidence/arena-514-natural-window-controls.csv)
assigned one representative to applications
whose free variables differed by a uniform shift. On CSLib, building
the index without consuming it added 5.062 ± 0.003 billion instructions.
Using it saved 2.944 ± 0.001 billion against that control, leaving a
net increase of **1.386 ± 0.002%**. A packed alternative still added
1.239 ± 0.001% on Std. These `shift` controls cover uniform shifts.
We have yet to test arbitrary sets of free variables this way.

## Which repeated checks can we remove?

A worker sometimes starts checking a theorem in the value graph, then
checks it again in the ordinary evaluator. To find out why, we counted
completed graph checks, retries and subsequent repairs separately. The
[diagnostic runs](evidence/arena-514-proof-majors-replays.csv) reproduced
the optimized builds' charged work and peak managed capacity on each input.

| Export | Worker checks | Repeated before | Repeated after | Repairs before and after |
| --- | ---: | ---: | ---: | ---: |
| Std | 104,999 | 1,560 | 985 | 0 |
| CSLib | 426,069 | 2,490 | 1,744 | 16 |
| Mathlib | 731,961 | 4,743 | 3,251 | 17 |

Two cases in export format 3.2.0 explain the change. A recursor can receive a field
projected by a previous recursor. When that field already has a type,
the [graph](../../src/check/environment/kernel/dag/reduce.rs) can check
its family and permissions directly. For a proof of `P = Q`, a failed
index comparison still forbids the K reduction. Leaving the application
in place lets conversion reduce the other side. Both tests include an
invalid proof that would pass if we ignored the missing premise.

We also found a smaller opportunity in [lambda checking](../../src/check/environment/kernel/dag/typing.rs).
A second check against the very same expected type can reuse the first
judgment. On [one Mathlib run](evidence/arena-514-lambda-reuse.csv),
802,605 such checks covered 437,211 distinct lambdas within their graphs.
Only 47,519 of those lambdas later needed their intrinsic function type.
A different expectation or a request for the intrinsic type still
requires constructing it. Reusing the unused program word keeps the
graph row size unchanged.

### Are application cache misses mostly evictions?

Two independently instrumented runs classified the same 47,490,920
successful CSLib application misses. The [first](evidence/arena-514-lambda-misses.csv)
compared each result with the last completed miss at the same source,
capture and universe key. Only 2,048,737 returned that same value.
Another 16,864,962 returned an existing value with neither an earlier
entry for the key nor a recorded result for that source and value.

The [second](evidence/arena-514-lambda-origin.csv) started with the
result and looked up the last application that returned it. In 7,656,006
cases, the syntax slot changed but the universe instance, expression
shape and captured values matched. We compared variable ranks within
the capture masks and limited the structural comparison to 64 visits.
These are two classifications of the same events. Each worker dropped
the history with its graph. The rows separate original syntax, the
identity universe instance and substitutions. Exclusive steps exclude
nested misses and measure the checker's work charges.

The opportunity depends on how cheaply we recognize a match. Probing a
second table on original application misses for uniformly shifted
bindings **added 4.788 ± 0.002%** to CSLib instructions. That rules out
that lookup strategy on these inputs. A cheaper source representation
could still capture the reuse.

<details>
<summary>Screening experiments and controls</summary>

[Native O2 trials](evidence/arena-514-lambda-pilots.csv) used two blocks
in reverse orders per input, each against `5800` (the `1fde5c9` sources).
These small samples guide the release tests. Intervals are 95% paired
Student intervals on percentage changes in user instructions.

| Trial | Change | Input | Change in instructions |
| --- | --- | --- | ---: |
| 5816 | Leave stuck K applications available to conversion | CSLib | −1.0025 ± 0.0003% |
| 5823 | Use a projection with an established type | CSLib | −1.476 ± 0.002% |
| 5824 | Both recursor changes | CSLib | −2.3849 ± 0.0004% |
| 5805 | Borrow arguments directly during substitution | Mathlib | −0.213 ± 0.004% |
| 5805 | Same | CSLib | −0.298 ± 0.001% |
| 5805 | Same | Std | +0.141 ± 0.003% |
| 5821 | Probe for a uniform binder shift | Std | +3.6900 ± 0.0004% |

The other trial IDs identify the reader union (5902), starting a batch
at a lambda (5904), exact lambda checks (6004), projections without the
cached-type guard (5817), compiling Pi, lambda or both (5802–5804),
comparing captures before opening a binder (5808), borrowing beta
arguments (5811), delaying proof classification (5813) and comparing
before interning a delta expansion (5819). Only the guarded projection
and stuck K cases, the reader union and exact lambda checks advanced
to the full release comparison.

</details>

### What changed on all 514 exports?

The [first comparison](evidence/arena-514-lambda-runs.csv) used four
blocks in order ABC, CBA, CBA, ABC. A was `1fde5c9`, B was `e594404`
(combine binding masks and flags in one union) and C was `4c8960a`
(reuse a verified lambda check). Its [per-export data](evidence/arena-514-lambda-exports.csv)
show identical work and managed capacity across A and B. The
[second comparison](evidence/arena-514-proof-majors-runs.csv) paired
that same C binary with `582b6e2` (the two recursor changes) in order
AB, BA, BA, AB. Each row below is a within-block difference.

| Change | User instructions (billions) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: |
| Reader | −0.640 ± 0.003 | +1.93 ± 1.21 | −0.165 ± 0.301 |
| Lambda checks | −1.681 ± 0.002 | −1.43 ± 2.97 | +0.407 ± 0.454 |
| Reader and lambda checks together | −2.322 ± 0.002 | +0.50 ± 2.72 | +0.242 ± 0.728 |
| Proof recursors | −21.291 ± 0.006 | −2.01 ± 2.53 | −0.175 ± 0.620 |

The reader alone took longer in the sampled runs despite a change of
−1.66 ± 5.78 billion user cycles. In [four additional direct pairs](evidence/arena-514-lambda-reader-direct.csv)
(BA, AB, AB, BA), automatic workers on the same binaries took
63.65 ± 1.62 and 63.39 ± 1.52 seconds. The paired change was
−0.26 ± 2.71 seconds. The direct trial leaves the time effect unresolved.

The [recursor comparison](evidence/arena-514-proof-majors-exports.csv)
saved 10.419 ± 0.006 billion instructions in Mathlib, 5.1737 ± 0.0002
in Std, 3.7819 ± 0.0004 in CSLib and 1.9168 ± 0.0001 in Init. Peak
managed capacity fell by 150, 337, 127 and 132 MiB respectively in
every pair. Across all 54 stress tests, instructions increased by
0.14 ± 0.05 million, mostly in the two `ite-taken-branch` cases.
Mathlib's time as the only remaining export fell by 1.85 ± 1.01 s.

Each release used native O3, synthetic PGO, fat LTO, mimalloc and both
graph features. [Retraining and rebuilding](evidence/arena-514-proof-majors-rebuilds.csv)
the final binary from scratch reproduced its SHA-256. Every exit and
report matched under the [accounting policy](README.md#current-arena-suite).
The intervals measure repeat runs of fixed binaries on a shared host
(95% Student). These tests establish instruction savings. The elapsed
interval for the recursor changes includes zero.

## When does a cache miss still save work?

Using proof projections saved work across Arena but added
400.603 ± 0.007 million instructions to reject `perf/ite-taken-branch-bad`.
In a diagnostic run, 6,196 hits in 309,914 probes put the sequence cache
just below its 2% cutoff. Turning off the cache also turned off batching.
Even on a miss, the checker can append two to eight arguments at once.
With the cache disabled, it looked up each prefix separately.

[Two diagnostic blocks](evidence/arena-514-quotient-sequences-controls.csv)
crossed proof projection off/on with the cutoff in effect (a/b) or
removed (c/d). Each block used the same O2 binary and all 54 stress
inputs, in order abdc then cdba. On that rejection, enabling projection
cost 322.53 ± 0.07 million instructions with the cutoff and
1.09 ± 0.26 million without it. Across all 54 cases, removing the cutoff
with projection enabled saved 2.310 ± 0.002 billion instructions.
The [release implementation](../../src/check/environment/kernel/values.rs)
keeps the size limit and checks the full argument list on every potential hit.

### How many checks did we avoid repeating?

* **Proof projections** let the checker use the fields of a proof
  when its single-constructor family permits it. The graph
  checker verifies each field's type before projecting it. In
  [worker counts](evidence/arena-514-eta-replays.csv), this reduced
  Mathlib replays from 6,808 to 5,503. The new test checks both the
  valid case and a minor premise returning the wrong proposition.
* The checker used to stop reusing **quotient signatures** if any
  raw `imax` appeared in the input. The derived schemas
  contain no `imax`, and the validator distinguishes it structurally
  from `max`. Only a confirmed descriptor visible at the current
  declaration can supply its original type. In [one diagnostic per build](evidence/arena-514-quotient-sequences-replays.csv),
  Mathlib repair attempts fell from 1,280 to 17 and CSLib's from
  694 to 16. Managed peak capacity rose by 400 MiB and 277 MiB
  respectively.

### Full release runs

The [projection comparison](evidence/arena-514-eta-runs.csv) ran
`f753552` and `64b79cb` in order AB, BA, BA, AB. Its [per-export
counts](evidence/arena-514-eta-exports.csv) include every input.
The [next comparison](evidence/arena-514-quotient-sequences-runs.csv) used
A (`64b79cb`), B (`7a80cb2`, quotient reuse) and C (`1fde5c9`,
sequence batching) in order ABC, CBA, CBA, ABC. All 514 checks
matched on each run. The builds used native O3, synthetic PGO,
fat LTO and mimalloc. Intervals are paired 95% Student intervals
within each series.

| Change | User instructions (billions) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: |
| Proof projection | −4.522 ± 0.009 | −1.55 ± 0.94 | −0.036 ± 0.212 |
| Quotient reuse (B − A) | −24.312 ± 0.004 | −2.09 ± 2.96 | +0.312 ± 0.120 |
| Sequence batching (C − B) | −3.762 ± 0.005 | +0.12 ± 2.15 | −0.413 ± 0.526 |
| Both changes (C − A) | **−28.074 ± 0.005** | **−1.97 ± 1.36** | −0.101 ± 0.410 |

Only the combined change in the three-build experiment has a time
interval entirely below zero. Batching saved 2,992.004 ± 0.009 million
instructions across the 54 stress cases and 1,028.575 ± 0.006 million
on the rejection that first exposed the problem. Peak RSS is sampled,
with maximum gaps of 880 ms for A, 740 ms for B and 157 ms for C.

The [per-export totals](evidence/arena-514-quotient-sequences-exports.csv)
include work and managed peak capacity for each build.
The [projection pilot](evidence/arena-514-eta-controls.csv) used
two reversed O2 pairs on Std and CSLib, separate from the release runs.

## Which proof checks went through the evaluator twice?

A Lean 3.2 recursor may take a proof as the value it inspects. The graph
checker used to abandon the declaration when it reached that point. The
ordinary checker then started again. When the family admits the **K rule**,
it has one constructor with no fields. The [graph checker](../../src/check/environment/kernel/dag/reduce.rs)
can instantiate it from the actual type of the proof, provided the result
type agrees at every index. For `a = b`, using `refl a` requires first
establishing that `a` and `b` are convertible. The new test fails if the
checker skips that comparison or gives up on the positive case.

In [one diagnostic pass per version](evidence/arena-514-k-replays.csv),
Mathlib workers repeated 6,808 of 731,961 checks, down from 14,725.
The graph spent 152 million more logical steps, but the subsequent
work fell by 269 million steps. Each diagnostic reproduced the optimized
build’s verdict, work charge and managed peak. Its counters were absent
from the [O2 trials](evidence/arena-514-k-controls.csv) (5400 then 5410
and the reverse) and the release measurements.

[Four full pairs](evidence/arena-514-k-runs.csv) compared A (`2d914db`)
with B (`f753552`) in order AB, BA, BA, AB. Both used native O3, synthetic
PGO, fat LTO and mimalloc. Every run matched all 514 reference results.
Paired changes below use 95% Student intervals for fixed binaries.

| Metric | Change |
| --- | ---: |
| Mathlib user instructions (billions) | −23.047 ± 0.008 |
| CSLib user instructions (billions) | −3.383 ± 0.001 |
| Remaining 512 inputs (billions) | −0.5115 ± 0.0003 |
| Full suite user instructions (billions) | **−26.941 ± 0.009** |
| Elapsed (s) | −1.72 ± 2.60 |
| Peak concurrent RSS (GiB) | −0.045 ± 0.426 |
| Median concurrent RSS (GiB) | −0.011 ± 0.269 |

The [per-export results](evidence/arena-514-k-exports.csv) show a small
cost on the 54 stress tests combined, up 1.8 ± 0.3 million instructions.
Mathlib’s managed peak fell 108 MiB. The concurrent RSS samples had gaps
up to 421 ms and leave the change in resident memory unresolved.

## How much did the universe walk save?

When the input contains levels that must retain their original shape,
the checker follows each declaration's dependencies to decide which
checking path is sound. The old heap repeatedly ordered edges to the
same expression. The [new walk](../../src/check/environment/raw_universe.rs)
queues each row once per walk and remembers a negative result only when
the walk finished and every name resolved in the committed prefix.
An unresolved name may acquire a marked definition later. The frontier
test fails if either unresolved references or partial walks leave bits set.

On CSLib, [two reversed pairs per contrast](evidence/arena-514-universes-controls.csv)
at native O2 saved 10.1061 ± 0.0006 billion user instructions against
the heap (5000). Keeping complete negative results (5102) saved
1.885 ± 0.001 billion compared with clearing the same bitmap (5101).
Peak managed storage held at 3.22 GiB.

The [full comparison](evidence/arena-514-universes-runs.csv) used native
O3, synthetic PGO, fat LTO and mimalloc. A is `5d6894e`, B is `2d914db`.
Each pair ran both binaries on all 514 inputs, in order AB, BA, BA, AB.
These are paired differences with two-sided 95% Student intervals for
fixed builds. They exclude variation from retraining.

| Metric | Change from A to B |
| --- | ---: |
| Mathlib user instructions (billions) | −18.727 ± 0.005 |
| CSLib user instructions (billions) | −9.859 ± 0.001 |
| Remaining 512 inputs (billions) | +0.0560 ± 0.0005 |
| Full suite user instructions (billions) | **−28.530 ± 0.005** |
| Mathlib CPU before worker launch (s) | −5.92 ± 1.13 |
| Time to Mathlib workers (s) | −4.50 ± 2.81 |
| Full suite elapsed (s) | −1.37 ± 3.00 |
| Peak concurrent RSS (GiB) | −0.095 ± 0.204 |
| Median concurrent RSS (GiB) | +0.105 ± 0.094 |

The sampler estimates launch from the first observation above two
threads and takes CPU time from the preceding sample. [Managed peaks](evidence/arena-514-universes-exports.csv)
were identical on every input. Charged work fell on Mathlib and CSLib
and rose by one to three units on five small inputs.

Why did earlier launch yield so little elapsed gain? In [one Proofiler
recording per binary](evidence/arena-514-universes-waves.csv), Mathlib's
eight workers used 213.18 and 211.90 CPU-seconds. Other exports ran for
0 and 50.33 CPU-seconds during those worker intervals. Mathlib workers
spent 5.09 and 55.09 CPU-seconds runnable but waiting. Earlier launch
overlapped more work in this pair. Check the last worker's finish across
the whole suite before attributing a gain to earlier launch.

## What changed with the 514-export suite?

The [fresh Intel series](README.md#current-arena-suite) on `5d6894e` took
72.91 ± 2.85 seconds without perf or RSS sampling. Eight logical CPUs supply
80 CPU-seconds in ten seconds. At the observed processing rate, the measured
498.63 ± 11.06 CPU-seconds would require 62.33 ± 1.38 seconds even at full occupancy.
Scheduling alone cannot reach the target at that rate.

A separate [Proofiler trace](evidence/arena-514-intel-mathlib.csv) lasted
72.90 seconds. The suite lacked runnable checker work for 68.387–68.390
CPU-seconds, including 39.814–39.817 before Mathlib launched its main
workers at 41.812 seconds. These ranges bound two uncertain thread exits
within one trace. They do not measure run-to-run variation.
The [eight Mathlib workers](evidence/arena-514-intel-balance.csv) averaged
26.65 CPU-seconds and the busiest used 28.62. The first priority remains
removing work from both the reader and evaluator. Preserve the older
278-case series below for comparisons on identical inputs.

## When can two closures share a body?

Two occurrences can read identical values at different binder depths.
The graph uses its existing directory to find one candidate, then
checks the [variable ranks](../../src/syntax/expressions/shape.rs)
and the values at each occurrence’s own positions. The [collision and mutation tests](PERFORMANCE-EXPERIMENTS.md#how-many-binder-shapes-should-one-hash-admit)
explain why both checks matter. This needs no table over the input.

| Intel Linux, 278 checks | `a073ddb` | `b9d5a79` | Change |
|---|---:|---:|---:|
| User instructions (billions) | 824.4854 ± 0.0022 | 815.5079 ± 0.0015 | −8.9775 ± 0.0035 |
| CPU (s) | 500.227 ± 7.631 | 484.206 ± 9.824 | −16.021 ± 8.655 |
| Elapsed (s) | 72.589 ± 4.730 | 67.613 ± 3.215 | −4.975 ± 4.122 |
| Peak RSS (GiB) | 5.828 ± 0.295 | 5.576 ± 0.204 | −0.252 ± 0.444 |
| Median RSS (GiB) | 3.820 ± 0.097 | 3.693 ± 0.123 | −0.127 ± 0.212 |

Across [all exports](evidence/bodies403-exports.csv), changes in
billions of instructions were −5.53597 ± 0.00386 on Mathlib,
−2.36416 ± 0.00047 on CSLib, −0.87581 ± 0.00015 on
Arena Euler and −0.20156 ± 0.00022 on the remainder combined.
The largest increase was on Con-Leche (+225.761 ± 0.131 million).
The 46 `perf/` inputs together cost an extra 25.989 ± 0.360 million
(+0.0554 ± 0.0008%). The change on GF3 was −0.085 ± 0.332 million.
The 116 expected rejections together saved 1.121 ± 0.008 million.

Managed peaks fell on 23 exports, including 22.96 MiB on Mathlib.
Three grew, by 29.39 MiB on CSLib, 3.76 MiB on Con-Leche and
2.07 MiB on Cedar. Charged work fell on 51 exports and rose by at
most 39 units on 12. The [CPU time before Mathlib’s workers](evidence/bodies403-phases.csv)
changed by +0.005 ± 3.080 seconds. On isolated Std the instruction
change was −229.142 ± 0.223 million and managed capacity changed by
−79.60 MiB.

The [four pairs](evidence/bodies403-blocks.csv) ran BA, AB, AB, BA
on Arena and AB, BA, BA, AB on Std. Every verdict matched.
Both builds used native O3, separate synthetic PGO, fat LTO and tuned
mimalloc. Minimum PMU coverage was 100.00%. Intervals are 95% Student
intervals for these binaries, paired for changes. Other workloads used
28.5 ± 34.4 fewer CPU-seconds during the candidate runs. This
limits what we can attribute to the change in elapsed time.

The [direct confirmation](PERFORMANCE-STUDIES.md#what-did-the-direct-timing-check-establish)
used two independent PGO build pairs. The candidate averaged
63.15 ± 2.78 s on a quiet machine. Its paired elapsed change was
−1.01 ± 6.32 s when quiet and −1.00 ± 1.76 s with one CPU
competitor. Both intervals include zero.

**Where is the remaining work?** In a [separate Proofiler replay](evidence/bodies403-trace.csv)
of the same candidate, `eval_new` received 12,886 of 49,901 worker
instruction samples (25.8%) and 7,605 of 26,343 on Mathlib (28.9%).
The new `same_shape` comparison received 298 (0.6%) across all workers.
The Mathlib workers started 39.71 seconds into this 79.17-second
trace and used 27.4 to 29.0 CPU-seconds each. The suite lacked enough
running or runnable threads to fill the machine for 33.54 CPU-seconds.
These are observations from one instrumented run. Two uncertain
thread exits account for at most 0.77 ms of unobserved CPU time.

## What should a binding lookup keep?

When the evaluator walks to an older binding, it reads both the
parent and the value. The [lexical display](../../src/check/environment/kernel/dag.rs)
now keeps both. Reads on the same path can use the value directly.
Pushing a binder rotates a 64-entry window and may evict the oldest
link. A sibling replaces the first link. Popping it recovers the
shared suffix. The additional 256 bytes per active graph live on the
stack. The [work and managed capacity](evidence/links389-exports.csv)
were identical on every export.

We separated this change from [sharing evaluations across binder depths](PERFORMANCE-EXPERIMENTS.md#which-expression-evaluations-can-different-binder-depths-share).
Each row compares one independent change with `5c929ec`. Std counts are
millions of retired user instructions. Arena counts are billions across
all 278 fresh checks.

| Change | Std M | Arena B | Elapsed s | CPU s | Peak RSS GiB |
|---|---:|---:|---:|---:|---:|
| Prepare equivalent binder bodies | −397.805 ± 0.069 | −7.3620 ± 0.0017 | −4.958 ± 41.366 | +2.922 ± 16.673 | −0.084 ± 0.440 |
| Cache values on the binding path | −47.830 ± 0.137 | −2.2534 ± 0.0014 | +20.926 ± 80.536 | +4.884 ± 29.292 | −0.028 ± 0.133 |
| Borrow syntax across the whole application | +39.477 ± 0.198 | +2.7439 ± 0.0019 | −15.223 ± 60.778 | +1.898 ± 13.374 | +0.099 ± 0.177 |

The cached path in `a073ddb` took Arena from 826.7384 ± 0.0017 to
824.4849 ± 0.0018 billion instructions. In billions,
the difference was −1.52475 ± 0.00164 on Mathlib,
−0.42446 ± 0.00018 on CSLib, −0.20375 ± 0.00010 on
Arena Euler and −0.10046 ± 0.00018 on all other exports together.
Other workloads shared the host. The elapsed differences are uncertain.

Preparing binder bodies saved more instructions but required a serial
pass over the source and added 390.41 MiB to Mathlib’s managed peak.
It changed [CPU time before Mathlib's workers](evidence/links389-phases.csv)
by +4.330 ± 1.022 seconds. Caching values changed it by +0.047 ± 2.690.
We measured the last process CPU sample before observing more than
two threads. Nominal sampling periods were 100 ms on Mathlib and
10 ms on isolated Std.

The [O2 screen](evidence/links389-pilots.csv) favored borrowing the
immutable syntax table across the head and operands of an application.
The release result reversed that sign. Each [release build](evidence/links389-blocks.csv)
used native O3, its own synthetic PGO profile, fat LTO and tuned mimalloc.
A was the control. B, C and D follow table order. Arena ran BACD, DCAB,
CBDA and ADBC. Each separate Std series ran control first, second,
second and first. All verdicts matched. Minimum PMU coverage was
100.00%. Intervals are 95% Student intervals
for the measured binaries, paired for comparisons.

## Can a binder remember a successful comparison without another allocation?

A bare lambda, Pi or synthetic function type has no definition to
unfold. Its [reduction slot](../../src/check/environment/kernel/dag.rs)
can hold the first successful comparison. The larger graph ID owns
the entry. One bit marks the entry, two identify the comparison
class and 29 hold the smaller ID. Another partner or premise
uses the ordinary table. Binders with IDs outside that range do too.

| Intel Linux, four [pairs](evidence/binders318-blocks.csv) | Before | After | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 830.6302 ± 0.0023 | 826.7383 ± 0.0014 | −3.8919 ± 0.0026 |
| Elapsed (s) | 100.999 ± 26.695 | 103.707 ± 36.718 | +2.708 ± 60.320 |
| Child CPU (s) | 534.840 ± 22.714 | 529.221 ± 16.380 | −5.619 ± 36.598 |
| Peak RSS (GiB) | 6.037 ± 0.360 | 5.440 ± 0.551 | −0.597 ± 0.324 |
| Median RSS (GiB) | 4.067 ± 0.292 | 3.794 ± 0.263 | −0.273 ± 0.483 |

From `ffc067b` to `5c929ec`, user instructions in billions changed
by −2.28836 ± 0.00145 on Mathlib, −0.60163 ± 0.00099 on CSLib,
−0.31542 ± 0.00031 on Arena Euler and −0.68649 ± 0.00058 on
the remaining exports together. All [278 results](evidence/binders318-exports.csv)
matched on each run. Charged work fell on 16 exports and managed
peaks fell on 26. Neither rose on any export. The largest decreases in capacity
were 37.90 MiB on Arena Euler, 33.23 MiB on CSLib and
27.77 MiB on Con-Leche. These are per-export capacity changes.
The RSS rows measure concurrent residency across the suite.
On Std the checker retired 146.606 ± 0.092 million fewer instructions
and used 17.37 MiB less managed capacity.

**What paid for the extra checks?** A separate [Std trial](evidence/binders318-pilots.csv)
started at `53899b6` (A). Build B wrote and probed the entry but kept
using the table. Build C bypassed the table on a hit. Compared with A,
the change in millions of user instructions was +72.140 ± 0.053
for B and −83.318 ± 0.186 for C. The difference between C and B
was −155.458 ± 0.239 million. The three O2 builds rotated ABC, BCA,
CAB.

The release pairs used native O3, separate synthetic PGO, fat LTO
and tuned mimalloc. Arena ran BA, AB, AB, BA and Std ran AB, BA, BA,
AB. Intervals are 95% Student intervals over fixed binaries, paired
for changes. Other workloads shared the host. The elapsed-time
interval includes zero.

## Can fixed-width comparisons speed up application lookup?

The [value graph](../../src/check/environment/kernel/dag/heap.rs)
checks every operand before it reuses an application. A flat list of
five to eight IDs fits in two four-ID reads, one from each end. The reads
can overlap without skipping any ID or reading past the slice.
For nine to sixteen IDs the reads double in width. On this Intel
build, disassembly of `flat_call` shows 128-bit and 256-bit XOR, OR
and test instructions. Longer lists still use slice equality.

| Intel Linux, four [paired runs](evidence/edges311-blocks.csv) | Before | After | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 838.7102 ± 0.0018 | 830.6293 ± 0.0013 | −8.0809 ± 0.0006 |
| Elapsed (s) | 91.804 ± 21.600 | 85.564 ± 2.279 | −6.240 ± 22.696 |
| Child CPU (s) | 526.658 ± 14.808 | 521.329 ± 9.589 | −5.328 ± 21.124 |
| Peak RSS (GiB) | 5.852 ± 0.608 | 5.751 ± 1.056 | −0.101 ± 0.618 |
| Median RSS (GiB) | 3.883 ± 0.392 | 3.832 ± 0.497 | −0.050 ± 0.506 |

From `21ff18c` to `ffc067b`, user instructions in billions changed by
−4.39419 ± 0.00127 on Mathlib, −1.45898 ± 0.00028 on CSLib,
−0.93734 ± 0.00026 on Arena Euler and −1.29036 ± 0.00060
on the remaining 275 exports together. Every [individual check](evidence/edges311-exports.csv)
kept its verdict, charged work and managed peak. Host load varied enough that
the paired intervals for elapsed time, CPU service and RSS all include zero.
At the measured rate, dividing the candidate's CPU service evenly
across eight logical CPUs would still take 65.17 ± 1.20 s.

**How much came from one or two IDs?** A [separate Std experiment](evidence/edges311-widths.csv)
rotated ordinary slice equality (A), specializing one or two IDs (B)
and specializing up to sixteen IDs (C) in order ABC, BCA, CAB.
Compared with A, changes in millions of user instructions were
−83.10 ± 0.15 for B and −276.19 ± 0.09 for C. The incremental
change was −193.09 ± 0.17 million. The independent four-pair Std
comparison of the two endpoints gave −276.196 ± 0.165 million.

Both experiments used native O3, independent synthetic PGO, fat LTO
and tuned mimalloc. Intervals are 95% Student intervals over fixed
images, paired for changes. In the two-arm experiments B always used the full
specialization. Arena ran BA, AB, AB, BA and Std ran AB, BA, BA, AB.

## Can the checker keep the family parameters when it stages an inductive type?

Yes. The first pass checks the family with its own name out of scope.
Staging adds a fresh signature with no computation rules. The
[constructor checks](../../src/check/environment/validation/inductives/fieldless.rs)
can use the existing parameters, indices and result sort in that
larger environment. Generated expressions remain outside the
export's visibility bounds.

| Intel Linux, four [paired runs](evidence/family304-blocks.csv) | Before | After | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 839.7810 ± 0.0022 | 838.7118 ± 0.0004 | −1.0692 ± 0.0025 |
| Elapsed (s) | 80.882 ± 13.511 | 82.402 ± 20.991 | +1.520 ± 22.725 |
| Child CPU (s) | 518.999 ± 12.666 | 513.679 ± 20.225 | −5.320 ± 23.024 |
| Peak RSS (GiB) | 5.802 ± 0.671 | 5.638 ± 0.287 | −0.163 ± 0.442 |
| Median RSS (GiB) | 3.715 ± 0.135 | 3.794 ± 0.248 | +0.078 ± 0.224 |

The change from `da559f2` to `21ff18c` saved work on
[207 of 278 exports](evidence/family304-exports.csv). No work charge
rose. Managed peaks stayed fixed. Instruction changes in billions
were −0.56024 ± 0.00176 on Mathlib, −0.17344 ± 0.00092 on CSLib,
−0.17116 ± 0.00028 on Arena Euler and −0.16434 ± 0.00008
on the other 275 exports combined. On Std alone the change was
−36.219 ± 0.208 million instructions.

**What did keeping the parameters save?** In a separate [Std experiment](evidence/family304-pilots.csv)
using native O2 on `53899b6` (A), keeping a single session but rebuilding
the parameter list (B) changed instructions by −15.505 ± 0.159 million.
Reusing the checked parameters as well (C) changed the count by a further
−42.788 ± 0.157 million. The three arms rotated ABC, BCA, CAB.
Keeping the checked parameters accounted for most of the saving.

The release builds used native O3, fat LTO, tuned mimalloc and
separate synthetic PGO on eight logical CPUs. Each matched all 162
accepts and 116 rejects, plus [31 valid and 84 invalid controls](evidence/family304-controls.csv).
Those controls include a function ignoring an out-of-scope argument.
All intervals are 95% Student intervals over fixed images, paired
for changes. Full Arena used BA, AB, AB, BA and Std used AB, BA, BA, AB.

The time change remains unresolved. On the same candidate image,
`perf/ite-taken-branch-bad` took 4.98 s in block 1 and 95.73 s
in block 2, with 9.63 and 9.61 billion user cycles respectively.
Other processes used 33.6 and 259.0 CPU-seconds during those runs.
In block 2 the final export was `perf/magma-list-pair-n21`. We kept
both runs. Even at perfect occupancy, the measured service in the
candidate would require 64.21 ± 2.53 s on eight logical CPUs at the
same processing rate.

## Which checks can the evaluator skip on a cache lookup or application?

Two facts let the evaluator skip repeated tests. A cache entry with a
nonzero universe instance cannot be empty. A source application in
scope refers only to older expressions, so its head and arguments
are in scope too. The [four variants](evidence/visibility296-blocks.csv)
measure those effects in either order on Intel Linux.

| Paired change | User instructions (billions) | Elapsed (s) | Child CPU (s) | Peak RSS (GiB) |
|---|---:|---:|---:|---:|
| Use the instance key (B − A) | −3.0451 ± 0.0030 | −5.245 ± 18.518 | −9.771 ± 23.164 | +0.164 ± 0.191 |
| Inherit visibility (C − A) | −3.5039 ± 0.0036 | −2.098 ± 3.591 | −6.859 ± 14.510 | −0.027 ± 0.065 |
| Inherit visibility after the key change (D − B) | −2.7191 ± 0.0010 | +1.340 ± 17.446 | +5.334 ± 25.113 | −0.098 ± 0.393 |
| Use the key after inheriting visibility (D − C) | −2.2602 ± 0.0041 | −1.807 ± 10.430 | +2.422 ± 8.975 | +0.093 ± 0.279 |
| Both (D − A) | −5.7641 ± 0.0023 | −3.905 ± 7.486 | −4.437 ± 16.714 | +0.066 ± 0.295 |

A is `53899b6`. B (`de84c83`) changes only the cache lookup. C changes
only application traversal. D (`fe156da`) combines them. Adding the two separate
savings would overstate the joint effect by 784.87 ± 4.29
million instructions (D − B − C + A). The two checks run close
together. The comparison includes each build's compiler decisions
and cannot identify the cause of the interaction.

The change on Mathlib was −2.80140 ± 0.00245 billion user instructions,
on CSLib −0.87683 ± 0.00031 billion, on Arena Euler
−1.03637 ± 0.00024 billion and on the other 275 exports
−1.04954 ± 0.00007 billion combined. The resulting build used
**839.7811 ± 0.0014 billion** in **78.173 ± 13.409 s**
with 516.128 ± 21.321 CPU-seconds, 5.799 ± 0.354 GiB
peak and 3.793 ± 0.154 GiB median simultaneous RSS.

Mathlib finished last in 15 runs. In block 4C, `perf/magma-list-pair-n21`
finished 2.02 seconds after Mathlib. Other processes used an estimated
252 CPU-seconds during this run. The first observed Mathlib worker
launch changed by −0.85 ± 1.64 s including sampling
delay. At the measured processing rate, the CPU time divided by
eight went from 65.07 ± 1.94 to 64.52 ± 2.67 seconds. Even ideal
occupancy at that rate falls short of ten seconds.

On Std, B, C and D changed user instructions by
−140.145 ± 0.129, −100.954 ± 0.083 and
−204.605 ± 0.092 million relative to A. All four images
used native O3, fat LTO, tuned mimalloc and independent synthetic
PGO. Each workload used four rotations (ABDC, BCAD, CDBA, DACB).
Every suite run matched 162 accepts and 116 rejects, with identical
[per-export charges and managed peaks](evidence/visibility296-exports.csv)
and full counter coverage. RSS samples cover simultaneous use.
Intervals are 95% Student intervals on four observations or four
within-rotation differences for fixed binaries. They exclude build
variation. Other host activity varied.

## Can a checked recursor type save a second construction?

[Validating the minor directly](PERFORMANCE-EXPERIMENTS.md#which-rule-bodies-follow-from-the-recursor-type)
saved 100.430 ± 0.198 million user instructions on Std. The
[per-export differences](evidence/minor286-exports.csv) for Mathlib,
CSLib and Arena Euler were −313.05 ± 1.39,
−225.34 ± 0.69 and +22.17 ± 0.17 million.
Mathlib finished last in every run. Its first observed worker launch
changed by +0.800 ± 2.850 s. This estimate includes sampling delay.

| Full Arena on Intel Linux | `ee906f4` | Direct check | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 846.4059 ± 0.0019 | 845.5457 ± 0.0007 | −0.8603 ± 0.0018 |
| Elapsed (s) | 68.075 ± 2.934 | 69.374 ± 2.605 | +1.299 ± 2.894 |
| Child CPU (s) | 499.957 ± 9.042 | 509.186 ± 15.141 | +9.229 ± 18.205 |
| Peak RSS (GiB) | 5.890 ± 0.288 | 5.877 ± 0.246 | −0.013 ± 0.463 |
| Median RSS (GiB) | 3.700 ± 0.075 | 3.784 ± 0.076 | +0.083 ± 0.066 |

The [four pairs](evidence/minor286-blocks.csv) used BA, AB, AB, BA on
eight logical CPUs. A and B used separate synthetic PGO training,
native O3, fat LTO and tuned mimalloc. Each fresh pass matched 162
accepts and 116 rejects with full counter coverage. Intervals are
two-sided 95% Student intervals on four observations per image or
four within-pair changes. They exclude rebuild variation. Peak and
median RSS refer to samples of simultaneous residency. The managed
peak fell for 26 exports and stayed unchanged for the rest.
Work charges fell for 188 exports and rose for 7.
A rule that falls through still pays for the initial comparison.
The largest increase was nine units.

The [median RSS](evidence/minor286-median.csv) rose by
85.17 ± 67.40 MiB. Each median selects one or two simultaneous
samples. Mathlib contributed almost the entire median in three of
B's four runs. In the second pair, A also had Con-Leche and Init
active at the median. Across all samples, the change in mean RSS
was +3.72 ± 209.63 MiB. Mathlib's individual sampled maximum
rose by 75.84 ± 65.97 MiB despite unchanged managed capacity.
In the [previous four runs of the same A binary](evidence/spine280-peaks.csv)
Mathlib peaked at 4,371.5 ± 202.9 MiB, compared with
4,278.7 ± 83.2 MiB here. The measurements cannot separate the
effects of allocation timing,
overlap and page residency. These comparisons are exploratory and
have no correction for multiple tests. An inventory check ran near
the end of 4A. Other host activity varied throughout.

In one separate Proofiler pass, [Mathlib's eight workers](evidence/minor286-balance.csv)
started 31.48 s into the run. The busiest used 28.84 CPU-seconds,
2.8% above the worker mean. The suite had fewer running or runnable
checker threads than logical CPUs for a cumulative shortfall of
[28.32 CPU-seconds](evidence/minor286-waves.csv), including 21.09
before Mathlib's workers started. Bounds in that file account for
missing exit switches. They are independent of run-to-run variation.
Even dividing the measured CPU service of the unprofiled candidate
by eight gives 63.65 ± 1.89 s at the observed processing rate.

## When does the full suite overturn the Std result?

Keeping the variable IDs for an unchanged sequence of binders
cost 20.665 ± 0.159 million instructions on Std.
It saved 0.09620 ± 0.00138 billion on Mathlib,
0.02764 ± 0.00011 billion on CSLib and
0.03576 ± 0.00025 billion on Arena Euler.
The other 275 exports together needed 0.06012 ± 0.00053 billion more.
The [previous comparison](#which-constructor-checks-can-we-remove)
found the same direction before changing universe calculations.

A used the checker sources of `3f423d0`. B returned the right operand
directly for three exact `imax` cases (`a80633c`). C added local
variable reuse (`ee906f4`). D tested a longer-lived syntax view on B.

| Paired change, Intel Linux | Billion instructions | Elapsed (s) | CPU (s) | Peak RSS (GiB) |
|---|---:|---:|---:|---:|
| Exact imax (B − A) | −1.1768 ± 0.0030 | −0.275 ± 1.018 | +2.801 ± 8.609 | +0.034 ± 0.274 |
| Replay matching locals (C − B) | −0.0995 ± 0.0013 | −0.212 ± 1.792 | −3.051 ± 17.032 | +0.146 ± 0.128 |
| Keep one syntax view (D − B) | +0.8384 ± 0.0025 | −0.347 ± 2.784 | −3.570 ± 17.100 | −0.005 ± 0.323 |
| Both retained changes (C − A) | −1.2763 ± 0.0038 | −0.486 ± 2.711 | −0.250 ± 13.431 | +0.180 ± 0.374 |

C raised the [simultaneous peak](evidence/spine280-peaks.csv) by
149.69 ± 131.36 MiB relative to B. This sample sums current RSS
at one instant. In pair one, B peaked with Mathlib, Con-Leche and
Init running. C peaked with Mathlib, CSLib, Cedar and a magma test.
For each of the six library processes tracked separately, the
paired interval for its own sampled maximum included zero.
The change in overlap and the per-process effects remain hard to
separate. Managed peaks rose by at most 6,848 bytes on 45 exports.

We checked why Mathlib alone charged 58,065 more work units under C.
An O2 diagnostic retained C's storage charge but subtracted the new
header and ID array from the graph retention estimate alone.
[Seventy of 201 observations](evidence/spine280-retention.csv)
above 512 MiB fell back inside the quota. We counted threshold crossings
in the diagnostic. C can discard an index or a graph at this point,
which may also change later decisions. The test recovered
B's 20,422,533,050 units exactly while keeping C's 5,779,732,203
managed bytes. Production includes the additional storage in both
calculations.

Holding a syntax view and its visibility boundary across an
application walk saved 417.718 ± 0.135 million instructions in a [native O2
Std screen](evidence/spine280-reader.csv) but cost 27.932 ± 0.202 million on the optimized
build. The O2 screen used three rotations, with 3941 as the control
and 4082 holding the view and boundary. It preceded the formation
and universe changes, so the test cannot isolate the compiler effect.
The four release arms have separate synthetic PGO profiles with native
O3, fat LTO, automatic proof threads and tuned mimalloc.

C used **846.4060 ± 0.0023 billion** instructions in
**67.837 ± 0.539 s** and 498.230 ± 5.840 CPU-seconds.
Its simultaneous peak was 5.912 ± 0.335 GiB, median
3.769 ± 0.045 GiB. At that service cost even full use of all eight
logical CPUs would take 62.28 ± 0.73 s. Mathlib finished last in all 16 runs.

[Rotations](evidence/spine280-blocks.csv) ran ABDC, BCAD, CDBA and
DACB at three foreground and five idle file slots. All 278 fresh
checks matched the 162 accepts and 116 rejects at `0dd08822` on
every run. [Per-export counts](evidence/spine280-exports.csv) sum
to the full suite at 100% PMU coverage. Separate Std pairs ran
AB, BA, BA, AB for each comparison. E refers to C without the imax
change. Intervals are 95% Student half-widths for fixed binaries,
paired by rotation for changes. Other host work included processing
a previous trace in 1D and preparing an archive during 2C and 2A.
The `other_s` column estimates CPU time consumed by other processes.

## Which constructor checks can we remove?

Reusing the formation of a constructor's parameters and result
saved **1.5549 ± 0.0051 billion user instructions** across
278 fresh Arena checks. Mathlib accounted for 0.69736 ± 0.00425
billion and finished last in all nine runs.

| Intel Linux, eight logical CPUs | `8992a11` | `3f423d0` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 849.2380 ± 0.0028 | 847.6831 ± 0.0028 | −1.5549 ± 0.0051 |
| Elapsed (s) | 68.417 ± 2.456 | 67.455 ± 1.619 | −0.963 ± 1.089 |
| Child CPU (s) | 504.266 ± 13.572 | 496.086 ± 9.288 | −8.180 ± 5.840 |
| Peak RSS (GiB) | 5.813 ± 0.310 | 5.916 ± 0.181 | +0.104 ± 0.218 |
| Median RSS (GiB) | 3.707 ± 0.094 | 3.766 ± 0.176 | +0.059 ± 0.160 |

The [three rotations](evidence/formation275-blocks.csv) ran ABC,
BCA and CAB. The table compares A and B. C also retained local
variables across matching binder prefixes. That extra change
cost 20.660 ± 0.294 million instructions on Std and saved
0.0999 ± 0.0054 billion on Arena. We used it
as a separate candidate to test sensitivity to the rest of the build.

Each image used native O3, fat LTO, tuned mimalloc and independent
synthetic PGO. Every run matched 162 accepts and 116 rejects at
`0dd08822` using three foreground and five idle file slots. Per-export
counters reconciled with suite totals at full coverage. Intervals are
95% Student half-widths for fixed images, pairing by rotation. RSS
includes simultaneous processes. Elapsed time and RSS differences
remain unresolved. Even at full occupancy and unchanged service
cost, B would take 62.01 ± 1.16 seconds.

[Per-export measurements](evidence/formation275-exports.csv) ·
[Independent controls, alternative compilers and failure cases](PERFORMANCE-EXPERIMENTS.md#what-does-the-constructor-check-already-prove)

## Which checks can survive their first use?

Two changes saved **13.7435 ± 0.0051 billion user instructions**.
A recursor batch shares the checks of its common outer binders
(`cccd6ae`, −4.9438 ± 0.0015 billion). Each worker now keeps completed
universe comparisons for as long as it keeps the corresponding level
rows (`a196062`, another −8.7997 ± 0.0043 billion).

| Intel Linux, eight logical CPUs | A · `940b242` | B · `cccd6ae` | C · `a196062` | Paired C − A |
|---|---:|---:|---:|---:|
| User instructions (billions) | 862.9823 ± 0.0021 | 858.0385 ± 0.0013 | 849.2388 ± 0.0031 | −13.7435 ± 0.0051 |
| Elapsed (s) | 68.695 ± 1.445 | 67.857 ± 3.025 | 67.997 ± 3.000 | −0.698 ± 2.279 |
| Child CPU (s) | 503.267 ± 4.929 | 501.069 ± 12.288 | 497.174 ± 5.041 | −6.094 ± 9.897 |
| Peak RSS (GiB) | 5.718 ± 0.299 | 5.924 ± 0.425 | 5.731 ± 0.084 | +0.013 ± 0.294 |
| Median RSS (GiB) | 3.750 ± 0.125 | 3.709 ± 0.150 | 3.724 ± 0.116 | −0.026 ± 0.051 |

[Three rotations](evidence/rules273-blocks.csv) ran ABC, BCA and CAB.
Each image used separate synthetic PGO training, fat LTO, native O3
and tuned mimalloc. All nine runs checked the 278 Arena exports at
`0dd08822` from fresh inputs through exit, with three foreground
and five idle file slots. Each matched 162 accepts and 116 rejects
with full user counter coverage. RSS sums concurrent processes at
each sample. Intervals are 95% Student half-widths across runs of
fixed images, pairing changes within a rotation. Elapsed time, CPU
and RSS remain unresolved.

[Per export](evidence/rules273-exports.csv), the combined savings
were 7.1380 ± 0.0056 billion instructions on Mathlib and 2.9370 ±
0.0003 billion on CSLib. The retained table changed managed peaks
on 43 exports, ranging from −11.97 MiB on Mathlib to +1.74 MiB on
CSLib. Mathlib finished last in all nine runs. Its team appeared
32.87 ± 1.50 seconds into C. At the measured cost per unit of work,
even perfect occupancy would require 62.15 ± 0.63 seconds for Arena.

[Controls and unsuccessful alternatives](PERFORMANCE-EXPERIMENTS.md#what-can-the-next-rule-or-declaration-reuse)
include separate four-pair tests on Std and generated workloads.

## What does a single schema traversal save?

The [schema matcher](../../src/check/environment/validation/schema_match.rs)
compares a generated declaration with the export. It used to schedule a
second visit to each pair just to remember that the first one succeeded.
A local set of ordered obligations removes that second visit. Identical
subtrees can also stop early, subject to the metadata rules. A pending
pair now takes 12 bytes instead of 16.

| Intel Linux, eight logical CPUs | `dfd3ab6` | `d75eafb` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 867.5038 ± 0.0024 | 862.9819 ± 0.0028 | −4.5219 ± 0.0050 |
| Elapsed (s) | 68.56 ± 1.14 | 68.48 ± 0.52 | −0.08 ± 1.40 |
| Child CPU (s) | 504.95 ± 4.70 | 506.34 ± 2.58 | +1.39 ± 4.14 |
| Peak RSS (GiB) | 5.781 ± 0.268 | 5.858 ± 0.217 | +0.077 ± 0.202 |
| Median RSS (GiB) | 3.724 ± 0.057 | 3.746 ± 0.089 | +0.021 ± 0.116 |

[Four pairs per workload](evidence/schema269-blocks.csv) used separate
native O3 builds with fat LTO, synthetic PGO and tuned mimalloc.
Each Arena run made all 278 fresh checks at `0dd08822`, from input
through process exit, with three foreground and five idle file slots.
Every run matched 162 accepts and 116 rejects. External user counters
had full coverage. Intervals are 95% Student half-widths for these fixed
images. We paired runs within each block. Arena RSS samples sum
concurrent processes. [Managed peaks](evidence/schema269-exports.csv)
matched for every export and 203 charged less work.

The change saved **0.52125 ± 0.00058% of user instructions**. Elapsed time
remains unresolved. Mathlib finished last in all eight runs. At this
rate, even perfect use of eight logical CPUs would take 63.29 ± 0.32 seconds.
The [controls](PERFORMANCE-EXPERIMENTS.md#which-schema-visits-can-we-skip)
separate the two sources of instruction savings.

## How much did the preceding binding changes save?

**Four changes to binding and expression storage saved 13.6272 ± 0.0041
billion user instructions (1.5466 ± 0.0005%) across 278 fresh checks.**
The [starting point](evidence/ranges258-blocks.csv) is `d8000d1`.
The [new checker](evidence/ranges265-blocks.csv) is `e61d459`. The
difference in elapsed time is unresolved. Including the preceding
universe work, the instruction reduction since [`16d92b0`](evidence/bases246-blocks.csv)
is 38.457 ± 0.006 billion, or 4.245 ± 0.001%.

| Intel Linux, eight logical CPUs | Before | After | Change between series |
|---|---:|---:|---:|
| User instructions (billions) | 881.1321 ± 0.0022 | 867.5049 ± 0.0028 | −13.6272 ± 0.0041 |
| Elapsed (s) | 79.53 ± 17.86 | 73.10 ± 13.20 | −6.43 ± 27.52 |
| Child CPU (s) | 526.41 ± 21.58 | 512.61 ± 26.92 | −13.80 ± 39.70 |
| Peak RSS (GiB) | 5.863 ± 0.244 | 5.769 ± 0.139 | −0.095 ± 0.359 |
| Median RSS (GiB) | 3.720 ± 0.112 | 3.710 ± 0.039 | −0.010 ± 0.156 |

**The target remains ten seconds.** At the measured processing rate,
perfect utilization would still take 64.08 ± 3.37 seconds. Ten seconds
allows 80 CPU-seconds. The remaining reduction in CPU service would
need to be 84.39 ± 0.83% at that rate. Mathlib, CSLib and Arena Euler
together still execute 653.634 ± 0.002 billion instructions.

This round tested the cost of a binding at three points. The reader
says which variables a term can use. The evaluator follows the
links to those values. A compiled binder can install an entire
group of links at once. The [focused experiments](PERFORMANCE-EXPERIMENTS.md#can-a-binder-reuse-the-existing-path-through-its-environment)
separate the gains from the costs of less sharing.

### Measurement contract

All three comparisons below use native O3, fat LTO, independent
synthetic PGO, tuned mimalloc and automatic proof teams. Each
execution starts fresh on all 278 pinned Arena exports with
three foreground and five idle file slots. The checker receives no
precomputed proof results. The clock includes file input,
checking, final reports and process exit. Standard-library runs
marked Std alone use a separate invocation. The checker had no
diagnostic instrumentation. We counted retired user instructions
and cycles externally with full counter coverage.

All 34 complete runs matched 162 accepts and 116 rejects each.
Intervals are two-sided 95% Student half-widths for fixed binaries.
The pairs use differences within a block. The first and last
releases belong to separate series. For the endpoint difference
we combine independent standard errors and use the smaller degrees
of freedom, two. The relative change uses first-order propagation
of those standard errors. Intervals exclude candidate selection and
retraining. Elapsed time varied with host load.

Peak and median RSS summarize samples of concurrent processes
within each run. A managed peak is the checker's deterministic
capacity charge for one export. Each comparison has its own
letters. The [image identifiers](evidence/ranges258-images.csv)
link measurements to exact build inputs and binaries.

## When is an extra copy cheaper than a lookup?

A (`bd92aa7`) looks up every link in a compiled binder's environment.
B (`e61d459`) reserves the whole chain once. Its links can duplicate
an earlier prefix. The binder still goes through the exact directory
and no link insertion disturbs the original vacancy. C uses a
32-entry table to share complete chains across repeated calls.
The [controlled cases](PERFORMANCE-EXPERIMENTS.md#is-one-lookup-per-captured-variable-necessary)
show why repeated values can change the outcome.

| Metric | A · Individual links | B · Private group | Paired B − A |
|---|---:|---:|---:|
| User instructions (billions) | 870.0147 ± 0.0021 | 867.5049 ± 0.0028 | −2.5098 ± 0.0025 |
| Elapsed (s) | 74.11 ± 7.64 | 73.10 ± 13.20 | −1.01 ± 5.98 |
| Child CPU (s) | 518.33 ± 8.35 | 512.61 ± 26.92 | −5.73 ± 18.57 |
| User cycles (billions) | 1075.50 ± 16.91 | 1070.29 ± 25.75 | −5.21 ± 8.86 |
| Peak RSS (GiB) | 5.784 ± 0.049 | 5.769 ± 0.139 | −0.016 ± 0.130 |
| Median RSS (GiB) | 3.692 ± 0.117 | 3.710 ± 0.039 | +0.018 ± 0.099 |

[Three suite blocks](evidence/ranges265-blocks.csv) and three
[Std blocks](evidence/ranges265-std.csv) used ABC, BCA, CAB.
B saved 124.02 ± 0.19 million instructions on Std. C saved
104.715 ± 0.081 million on Std and 2.0065 ± 0.0007 billion on Arena.
We chose B. It needed 503.3 ± 2.9 million fewer instructions on Arena
than C and no extra table. The largest gap between concurrent RSS
observations was 126 ms. A generated case with a repeated value took
almost one MiB more managed capacity under B. That pattern can matter
more on other input.

**The cost was local to a few exports.** In the [resource ledger](evidence/ranges265-ledger.csv),
B's managed peak was unchanged on 266 exports, higher on 11 and
lower on one. The largest proportional rise was 1.40% on
`magma-string-n4`, or 1.28 MiB. Charged work rose on 37 and fell on
19. The largest rise was 3,531,414 units on CSLib. The meter includes
logical work and storage operations and is independent of the PMU.
The managed figures repeated exactly by image.

| Export | B − A instructions, millions | B − A managed MiB | C − A managed MiB |
|---|---:|---:|---:|
| Mathlib | −1,433.34 ± 2.96 | +8.83 | +6.66 |
| CSLib | −363.06 ± 1.47 | −6.86 | −5.75 |
| Arena Euler | −138.15 ± 0.40 | +1.78 | −4.66 |
| Cedar | −163.76 ± 0.26 | +25.89 | +18.27 |
| Con Leche | −147.04 ± 0.48 | +23.34 | +22.81 |
| Std within Arena | −124.03 ± 0.26 | +7.06 | +7.03 |

The [export breakdown](evidence/ranges265-exports.csv) includes
both invalid projection tests and GF3. B saved 3.83 ± 0.05 million
instructions over the 116 rejections. The change on GF3 was
+0.14 ± 0.90 million. Mathlib finished last in all nine runs.
Dividing its retired user instructions by six billion gives
71.16381 ± 0.00025 virtual seconds for this pinned Mathlib input.

### Would better balancing close the gap?

In a [Proofiler run of B](evidence/ranges266-trace.csv), the four
physical cores supplied 123.29 to 127.78 CPU-seconds each, summed
over both logical siblings. [Mathlib's eight workers](evidence/ranges266-balance.csv)
averaged 28.43 CPU-seconds. The busiest exceeded that by 0.61
CPU-seconds. The [last export](evidence/ranges266-finish.csv) was
already well balanced.

Of the 34.86–34.87 CPU-seconds of unused capacity in this
recording, 29.32–29.33 had too few runnable threads. These bounds
allow for unobserved thread exit times. About 22.59 CPU-seconds of
that shortfall came before the Mathlib team started at 31.88 s.
Its checker ran for 26.04 s and was runnable for 5.84 s before
launch. The [windows without a team](evidence/ranges266-gaps.csv)
include the first 5.36 seconds and another 1.53 seconds between
Cedar and Std. One earlier recording was excluded because a
Reachability worker changed CPU without a recorded switch.

Of 8,323 [worker load miss samples](evidence/ranges266-pebs.csv),
2,850 were in the code for `eval_new`, including inlined callees.
[The sampled instructions](evidence/ranges266-instructions.csv)
locate these accesses. The [separate recording of C](evidence/ranges265-trace.csv)
showed [a similar distribution](evidence/ranges265-pebs.csv).
Its busiest Mathlib worker ran 3.15% longer than its [team average](evidence/ranges265-balance.csv).
These are diagnostic observations. Whole-run comparisons use
the independent counter runs above.

The next evaluator experiment needs to eliminate construction across
a successful judgment. A useful control is the same traversal with
all intermediate values materialized. Measure the full check so the
cost of losing reusable child results appears in the total.

## Can a linked binder supply its own values?

The previous release A (`fc0563a`) wrote selected values to a
temporary array. C (`bd92aa7`) uses the existing chain of immutable
bindings and still fills a temporary array when the compiler supplies
a flat list of arguments. B removes the linked copy as well but
walks every position directly. On a match, B and C stop comparing
as soon as the two remaining chains are identical.

[Three complete blocks](evidence/ranges259-blocks.csv) used ABC,
BCA, CAB. [Four separate Std blocks](evidence/ranges259-std.csv)
included another control, with the depth change alone. Only the
two versions in this table use the display. The biggest gap between
RSS observations in the suite was 134 ms.

| Metric | A · Copy linked values | C · Keep the links | C − A |
|---|---:|---:|---:|
| User instructions (billions) | 874.3798 ± 0.0036 | 870.0152 ± 0.0017 | −4.3646 ± 0.0050 |
| Elapsed (s) | 80.52 ± 46.97 | 70.39 ± 10.44 | −10.13 ± 36.66 |
| Child CPU (s) | 522.79 ± 49.05 | 509.13 ± 21.81 | −13.66 ± 35.87 |
| User cycles (billions) | 1084.19 ± 58.87 | 1062.72 ± 14.54 | −21.47 ± 45.01 |
| Peak RSS (GiB) | 5.683 ± 0.495 | 5.575 ± 0.569 | −0.108 ± 0.376 |
| Median RSS (GiB) | 3.735 ± 0.217 | 3.690 ± 0.181 | −0.045 ± 0.342 |

**Keeping the display mattered.** B saved 3.0281 ± 0.0048 billion
instructions on Arena. C saved another 1.3365 ± 0.0008 billion
against B. On Std the two choices overlap more than their separate
measurements would suggest. Relative to A, C saved 221.55 ± 0.13
million instructions. Relative to B it saved just 60.05 ± 0.07
million. [All nine suites](evidence/ranges259-exports.csv) agreed
with the [same ledger](evidence/ranges258-ledger.csv) as the earlier
four-way trial. Mathlib took 71.40267 ± 0.00037 virtual seconds on C.

The [separate recording of C](evidence/ranges259-trace.csv) took
79.14 seconds. Of 111.40 CPU-seconds of unscheduled capacity,
78.54 had runnable work and 32.86 had too few runnable threads.
Other host activity totaled 95.85 CPU-seconds. The
[Mathlib workers](evidence/ranges259-balance.csv) ranged from
28.35 to 29.79 CPU-seconds, with a mean of 29.20.
[The largest gaps](evidence/ranges259-gaps.csv) still preceded
the Mathlib team. [Completion order](evidence/ranges259-finish.csv)
and the [sampled sites](evidence/ranges259-pebs.csv) give different
views of the cost. Of 8,603 worker load misses sampled, 2,934 landed
in `eval_new`. See the [sampled instructions](evidence/ranges259-instructions.csv)
for the exact offsets. Timing differences between these two recordings
include different host loads.

## Can we measure the representation and the lookup independently?

Four native releases separate the two choices. A is `d8000d1`.
B is `ee40c6f`, with one bit for range-only rows. C adds the display
to the original encoding. D combines them in `fc0563a`. The display
is a worker's circular array of recent ancestor environments. The
[construction tests](PERFORMANCE-EXPERIMENTS.md#can-a-binder-reuse-the-existing-path-through-its-environment)
vary depth, distance to the oldest binding and how many values
the body actually reads.

| Paired difference | Std alone, millions | Arena, billions |
|---|---:|---:|
| B − A · Depth bit | −86.128 ± 0.058 | −2.7516 ± 0.0031 |
| D − C · Depth bit with display | −86.194 ± 0.178 | −2.7530 ± 0.0014 |
| C − A · Display | −192.273 ± 0.088 | −4.0001 ± 0.0024 |
| D − B · Display with depth bit | −192.339 ± 0.187 | −4.0015 ± 0.0013 |
| D − A · Both | −278.467 ± 0.133 | −6.7531 ± 0.0025 |

The measured interaction (D − B − C + A) was −1.38 ± 3.35 million
user instructions on Arena. Neither change required the other.
Together they saved 3,036.0 ± 1.4 million on Mathlib, 1,037.4 ± 1.0
million on CSLib and 859.1 ± 0.2 million on Arena Euler. The 116
rejections saved 29.90 ± 0.06 million together. Mathlib finished last
in 15 of 16 runs. One run ended with the 21-element magma pair.

| Metric | A · Previous | D · Both | D − A |
|---|---:|---:|---:|
| User instructions (billions) | 881.1321 ± 0.0022 | 874.3790 ± 0.0013 | −6.7531 ± 0.0025 |
| Elapsed (s) | 79.53 ± 17.86 | 73.85 ± 10.69 | −5.68 ± 13.26 |
| Child CPU (s) | 526.41 ± 21.58 | 515.24 ± 6.78 | −11.17 ± 21.75 |
| User cycles (billions) | 1085.22 ± 33.48 | 1073.72 ± 15.23 | −11.50 ± 26.05 |
| Peak RSS (GiB) | 5.863 ± 0.244 | 5.855 ± 0.204 | −0.009 ± 0.246 |
| Median RSS (GiB) | 3.720 ± 0.112 | 3.749 ± 0.057 | +0.029 ± 0.146 |

[Four full blocks](evidence/ranges258-blocks.csv) and four separate
[Std blocks](evidence/ranges258-std.csv) used ABDC, BCAD, CDBA, DACB.
The largest gap between RSS samples was 620 ms. The
[export totals](evidence/ranges258-exports.csv) reconcile exactly.
At six billion instructions per virtual second, Mathlib took
71.73123 ± 0.00018 virtual seconds on D. This pinned corpus
does not measure a different version of the leaderboard inputs.

### Where did D leave idle cores?

One [Proofiler recording](evidence/ranges258-trace.csv) measured
67.92 seconds. Across eight logical CPUs the gap between available
and scheduled service was 39.60 CPU-seconds. Too few runnable threads
accounted for 28.507–28.514 CPU-seconds. The range bounds unobserved
thread exits. A further 11.08–11.10 CPU-seconds had runnable work.

Of the shortfall, 23.40 CPU-seconds preceded the Mathlib team.
Its checker ran for 25.78 seconds and was runnable for 6.22 before
launch. Two [windows](evidence/ranges258-gaps.csv) account for
much of this. The first 5.59 seconds contributed 10.92 CPU-seconds.
Between Cedar's last worker and Std's first worker, another 1.49
seconds contributed 7.43 CPU-seconds. Starting other files in these
windows can also delay Mathlib through competition for CPU service.

Mathlib's [eight workers](evidence/ranges258-balance.csv) used
27.77–29.53 CPU-seconds each. Their mean was 28.67. The busiest
worker was 3.0% above the mean. Across the suite the four physical
cores supplied 124.18–127.46 CPU-seconds each, summed over both
logical siblings. The [last files](evidence/ranges258-finish.csv),
[sampled load sites](evidence/ranges258-pebs.csv) and
[instructions at those sites](evidence/ranges258-instructions.csv)
separate completion order from cache misses. Of 8,363 worker
last-level load miss samples, 2,839 were in `eval_new` including
inlined work. A sample count cannot tell us how many cycles were
stalled.

## Earlier results for universe substitution

**Three changes to universe substitution brought the Intel suite
from 905.9621 ± 0.0035 to 881.1312 ± 0.0025 billion user instructions.**
The [first series](evidence/bases246-blocks.csv) starts at `16d92b0`
and the [last in this series](evidence/bases253-blocks.csv) ends at `d8000d1`.
These endpoints came from different blocks. The estimated reduction
is 24.8310 ± 0.0053 billion, using independent standard errors and the
smaller of the two degrees of freedom. The experiments below pair
each change with its own control.

**The ten-second goal remains open.** With the universe changes,
the checks used 561.54 ± 69.64 CPU-seconds. Dividing by eight gives
70.19 ± 8.70 seconds at this rate even with perfect occupancy. Ten
seconds allows 80 CPU-seconds. The saving in instructions is clear.
The host load leaves the change in elapsed time unresolved.

## Which children should the checker reuse?

A is `faa118b`. B is the shipped `d8000d1`. It resolves an immediate
parameter locally or takes a completed child from the same universe
instance. C handles immediate parameters and closed children only.
Both try one parent and use the existing iterative walk if any child
is missing. [Nested, repeated and invalid inputs](PERFORMANCE-EXPERIMENTS.md#can-a-universe-row-answer-its-own-offset-query)
distinguish this from a recursive design that did more work at each
depth.

All three used native O3, fat LTO, independent synthetic PGO, tuned
mimalloc and automatic proof teams. The runner used three foreground
and five idle file slots. Each of three blocks (ABC, BCA, CAB)
checked all 278 pinned exports afresh per executable. All nine runs
matched 162 accepts and 116 rejects with full counter coverage.
Intervals are two-sided 95% Student half-widths for fixed images.
They exclude retraining and candidate selection.

| Metric | A · Previous | B · Reuse | C · Leaves only | B − A | B − C |
|---|---:|---:|---:|---:|---:|
| User instructions (billions) | 894.5805 ± 0.0042 | 881.1312 ± 0.0025 | 883.5515 ± 0.0032 | −13.4494 ± 0.0049 | −2.4203 ± 0.0056 |
| Elapsed (s) | 112.12 ± 83.77 | 127.85 ± 144.11 | 94.04 ± 56.40 | +15.73 ± 152.17 | +33.81 ± 159.15 |
| Child CPU (s) | 574.53 ± 91.39 | 561.54 ± 69.64 | 554.27 ± 44.90 | −12.99 ± 33.27 | +7.27 ± 64.18 |
| User cycles (billions) | 1139.56 ± 101.64 | 1121.93 ± 94.57 | 1100.66 ± 75.35 | −17.63 ± 61.62 | +21.27 ± 80.41 |
| Peak RSS (GiB) | 5.997 ± 0.169 | 6.104 ± 1.062 | 5.879 ± 0.085 | +0.107 ± 0.964 | +0.225 ± 1.104 |
| Median RSS (GiB) | 3.781 ± 0.501 | 3.794 ± 0.394 | 3.800 ± 0.592 | +0.013 ± 0.140 | −0.007 ± 0.221 |

**Why B won.** C saved 3.405 ± 0.273 million more instructions
than B on [standalone Std](evidence/bases253-std.csv). B saved
2.4203 ± 0.0056 billion more across Arena. The three largest exports
account for 2.4429 ± 0.0054 billion of that difference. The remaining
275 cost 22.56 ± 0.26 million more together.

Against A, B saved 9.8883 ± 0.0038 billion on Mathlib,
2.8440 ± 0.0011 on CSLib and 0.6713 ± 0.0004 on Arena Euler.
The largest [individual increase](evidence/bases253-exports.csv)
was 39.82 ± 0.19 million on Con Leche. The 116 rejections cost
18.97 ± 0.05 million more in total, mostly on
`ite-taken-branch-bad`. Both invalid projection controls and
GF3 used fewer instructions. Mathlib alone cost 72.23717 ± 0.00045
virtual seconds at six billion instructions per second on the pinned
`0dd08822` input.

On B, [managed peaks](evidence/bases253-ledger.csv) rose by 8.86 MiB
on Mathlib and 3.16 MiB on CSLib against A. Seven fell and 269 were
unchanged. C matched A throughout. Across all three shipped changes,
charged work fell on 236 exports and held steady on the rest. Twelve managed peaks
fell and the same two rose. We kept B for the instruction saving.
The RSS samples sum resident processes concurrently. The longest
interval between samples was 1.445 seconds, which may hide a peak.

The three B runs took 189.59, 74.48 and 119.49 seconds. Other host
activity consumed 942, 43 and 365 CPU-seconds respectively. Mathlib
finished last in the shortest run. The small
`perf/magma-list-pair-n21` finished last in the other two, 45.80
and 2.01 seconds after Mathlib. Lending an idle worker
another file cannot accelerate a task already running elsewhere.

### What moved the two managed peaks?

The extra bytes came from different jobs setting the workers’ high
water marks. The parent stayed at the same size. In these checks the
managed peak equals the parent plus the sum of the eight workers’
separate maxima. RSS depends on when their allocations overlap.

[Worker observations](evidence/bases256-workers.csv) reproduced the
release work and capacity totals for B and C. Each replay used B's
substitution code with C's decisions about when a graph came under
pressure and when to retire it. All allocations still counted against
the real budget. The following [deterministic differences](evidence/bases256-summary.csv)
are relative to C, in MiB.

| Export | B running normally | B with decisions fixed | Retirements at different jobs |
| --- | ---: | ---: | ---: |
| CSLib | +3.16 | −2.26 | 2 of 8 |
| Mathlib | +8.86 | −12.88 | 23 of 37 |

On CSLib, lane 5 reached its peak on a 10 MiB table allocation
instead of a 1.125 MiB map allocation. Its [peak rose](evidence/bases256-diff.csv)
by 5.54 MiB while lane 1 saved 2.31 MiB. On Mathlib, lane 3 switched
from a 12 MiB level array request to a 20 MiB table request and its
peak rose by 6.81 MiB.

Replaying the [pressure events](evidence/bases256-pressure.csv) alone
reproduced all eight CSLib retirements. On Mathlib all 141 events
matched, but at job 350984 lane 6 had no eligible index to release
the requested 4,941 bytes and retired its graph. Replaying the original
keep decision there restored all 37 retirements. Both replays gave
exactly the same peak. The sign reversal shows how retention can mask
a storage saving. These controls depend on a previous run and never
participate in the timed checks.

### Was a worker missing or ready to run?

In [26 timed suite runs](evidence/bases253-tails.csv) across the three
experiments, Mathlib finished last 20 times. The other six ended on
`magma-list-pair-n21`. In the slowest B run that export started
54.28 seconds into the suite and took another 135.30 seconds.
It retired 13.624341 ± 0.000003 billion instructions over the three B
runs. Small files can start late and also take a long time to finish.

We recorded [nine additional scheduler traces](evidence/bases255-tasks.csv)
with [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/20e5c4c).
In all nine that case ran on an idle-priority lane. Its checker spent
6.64–8.80 seconds running and 22.32–32.88 seconds ready. The parent
process waited for the checker during that time. These traces do not
reconstruct the states of the earlier timed runs.

On [the shipped B image](evidence/bases255-trace.csv), 42.176–42.180
CPU-seconds went unused by the suite because too few threads were
running or ready. A further 158.724–158.732 CPU-seconds went unused
despite runnable work. The bounds allow for one unobserved exit.
The host counted 192.06 CPU-seconds of other activity, which can
overlap both categories. Mathlib spent 30.32 seconds on CPU and
13.62 ready before worker launch. Its eight workers ran for 30.82–33.50
seconds each. Across the suite the four physical cores supplied
123.55–163.63 CPU-seconds each, counting both SMT threads.

The [largest interval between worker groups](evidence/bases255-gaps.csv)
lasted from 36.342 to 39.005 seconds. Five exports had yet to start.
Threads ran for 8.95 CPU-seconds and spent 0.02 ready in that window.
The shortfall was 12.33 CPU-seconds. We can find the window with
`python3 proofiler.py waves timeline.html --gaps`. Across the full run
`eval_new` and inlined code accounted for 3,102 of 10,110 [sampled
last-level cache misses](evidence/bases255-pebs.csv). The busiest
locations included context probes. Sampling cannot assign a time
saving to a single lookup.

### Can an idle reader take another file?

In a separate experiment on the earlier child-reuse prototype
(3648), three foreground readers took the largest remaining files.
Five idle readers processed files below 8 MiB. The intervention let
the last idle reader take the smallest remaining large file when the
small queue finished, then repeat. [Start times](evidence/bases254-large.csv)
show which files moved. The checker image, all verdicts, work and
managed peaks matched.

| [Three pairs](evidence/bases254-summary.csv) | Existing | Extra reader | Paired change |
|---|---:|---:|---:|
| Between groups (CPU-s) | 10.71 ± 7.27 | 3.03 ± 9.23 | −7.68 ± 2.23 |
| Whole trace (CPU-s) | 40.81 ± 15.13 | 27.44 ± 11.09 | −13.37 ± 13.57 |
| Init starts (s) | 48.15 ± 22.08 | 40.50 ± 12.85 | −7.66 ± 14.78 |
| First Mathlib worker runs (s) | 44.32 ± 19.32 | 39.16 ± 4.88 | −5.16 ± 14.58 |
| Elapsed (s) | 93.25 ± 35.98 | 81.35 ± 17.92 | −11.91 ± 20.32 |
| Child CPU (s) | 563.40 ± 75.89 | 542.58 ± 34.57 | −20.83 ± 42.89 |
| Other activity (CPU-s) | 161.75 ± 229.29 | 90.47 ± 128.88 | −71.27 ± 132.43 |
| Peak RSS (GiB) | 5.476 ± 0.184 | 5.851 ± 0.206 | +0.375 ± 0.390 |
| Median RSS (GiB) | 3.726 ± 0.078 | 3.868 ± 0.196 | +0.142 ± 0.129 |

[Between groups](evidence/bases254-gaps.csv) and whole trace measure
the shortfall from too few runnable threads. The table uses the lower
bounds. Uncertain exits affected the latter by at most 0.027
CPU-seconds per trace and left the former unchanged. Statistical
intervals use the three pairs AB, BA, AB, including the exploratory
first pair. All three showed less shortfall between groups.
Other host work was also lower in every treatment run. Elapsed
time remains unresolved and the median RSS rose. The file runner
keeps its existing policy.

<details>
<summary>Proofiler recordings by executable</summary>

| Image | Scheduler | Last files | Sampled load sites |
| --- | --- | --- | --- |
| Stored bases | [Capacity](evidence/bases246-trace.csv) | [Finishes](evidence/bases246-finish.csv) | [Misses](evidence/bases246-pebs.csv) |
| Child probe, first trace | [Capacity](evidence/bases248-trace.csv) | [Finishes](evidence/bases248-finish.csv) | [Misses](evidence/bases248-pebs.csv) |
| Child probe, repeat | [Capacity](evidence/bases249-trace.csv) | [Finishes](evidence/bases249-finish.csv) | [Misses](evidence/bases249-pebs.csv) |
| Shipped reuse | [Capacity](evidence/bases255-trace.csv) | [Finishes](evidence/bases255-finish.csv) | [Misses](evidence/bases255-pebs.csv) |

</details>

## Earlier universe experiments

### What did storing the base save?

[Four pairs](evidence/bases246-blocks.csv) compared the previous
`16d92b0` build inputs with `fe6b19f`. Each pair ran the 278 exports
fresh, in BA, AB, AB, BA order. The compiler used native O3, fat LTO
and independent synthetic PGO. All runs used tuned mimalloc, three
foreground and five idle file slots, and automatic proof teams on
eight Intel logical CPUs. Each interval is a two-sided 95% Student
half-width across blocks for fixed executables. It excludes variation
from retraining or selecting a candidate.

| Metric | Previous | Stored base | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 905.9621 ± 0.0035 | 896.1235 ± 0.0023 | −9.8386 ± 0.0017 |
| Elapsed (s) | 116.04 ± 65.66 | 87.98 ± 5.18 | −28.06 ± 60.55 |
| Child CPU (s) | 558.68 ± 44.61 | 543.74 ± 9.18 | −14.94 ± 36.68 |
| User cycles (billions) | 1143.26 ± 64.07 | 1111.19 ± 13.21 | −32.07 ± 57.32 |
| Peak RSS (GiB) | 6.133 ± 0.370 | 5.652 ± 0.514 | −0.481 ± 0.745 |
| Median RSS (GiB) | 3.857 ± 0.207 | 3.757 ± 0.163 | −0.101 ± 0.233 |

The [instruction counts](evidence/bases246-exports.csv) fell on
217 exports in all four pairs. Mathlib saved 6.721 ± 0.001 billion,
CSLib 2.022 ± 0.001 billion and Arena Euler 0.4977 ± 0.0003 billion.
At six billion instructions per virtual second, Mathlib moved from
75.1881 ± 0.0005 to 74.0679 ± 0.0002 virtual seconds on this pinned
input. The [standalone Std check](evidence/bases246-std.csv) saved
130.93 ± 0.04 million in four more pairs. [Charged work](evidence/bases246-ledger.csv)
fell on 236 exports and managed peaks fell on 11, by at most 1,184
bytes. Neither increased on any input. We removed the
`universe_offsets` statistic along with its table.

The large elapsed difference is particularly sensitive to other
processes. In the two slowest control runs, the host spent 586 and
656 CPU-seconds on other work. A low-priority stress test finished
last in both. Other work ranged from 111 to 170 CPU-seconds in the
four treatment runs. Sampling concurrent RSS roughly every 100 ms
also missed some intervals, with up to 788 ms between samples.

A [separate Mathlib run](evidence/bases246-profile.csv) sampled one
retired user instruction per 1,538,011. Before the first worker sample,
15,969 of 39,393 fell in `check_here` and its inlined code. After that
sample, 67,992 of 249,528 fell in the two `eval_new` specializations.
The [busiest 128-byte spans](evidence/bases246-sites.csv) in both
specializations include the load of the expression header in the
argument loop. The [full-suite load profile](evidence/bases246-pebs.csv)
attributed 2,847 of 9,856 sampled last-level cache misses to
`eval_new`. The two sampling events measure different populations.
A hot instruction address alone cannot establish why the work happened.

### Does reusing child levels explain the remaining gain?

We compared the [same three executables](evidence/bases248-blocks.csv)
in three rotations, ABC, BCA and CAB. A is the stored-base image from
the preceding experiment, B is `faa118b` and C additionally probes for
previously computed children. C also separates cache hits from misses
and widens the bounded scan for a bare parameter. Its effect includes
those changes. All runs had 100% user counter coverage. A took
896.1216 ± 0.0038 billion instructions in this series and
896.1235 ± 0.0023 in the preceding one.

| Metric | A · Stored base | B · Maximum | C · Child reuse | B − A | C − B |
|---|---:|---:|---:|---:|---:|
| User instructions (billions) | 896.1216 ± 0.0038 | 894.5801 ± 0.0029 | 887.4867 ± 0.0016 | −1.5415 ± 0.0066 | −7.0934 ± 0.0037 |
| Elapsed (s) | 100.52 ± 62.18 | 90.94 ± 15.47 | 93.02 ± 51.39 | −9.57 ± 55.16 | +2.08 ± 46.75 |
| Child CPU (s) | 562.28 ± 18.74 | 563.66 ± 17.37 | 558.26 ± 64.59 | +1.38 ± 18.62 | −5.40 ± 75.53 |
| User cycles (billions) | 1130.08 ± 43.66 | 1127.26 ± 24.97 | 1116.80 ± 77.18 | −2.82 ± 25.17 | −10.46 ± 67.07 |
| Peak RSS (GiB) | 5.734 ± 0.349 | 5.819 ± 0.799 | 5.764 ± 0.345 | +0.085 ± 1.134 | −0.055 ± 0.730 |
| Median RSS (GiB) | 3.757 ± 0.359 | 3.736 ± 0.260 | 3.710 ± 0.086 | −0.021 ± 0.538 | −0.026 ± 0.338 |

The [maximum rule](evidence/bases247-std.csv) saved 14.90 ± 0.14
million instructions in four more Std pairs. [Child reuse](evidence/bases248-std.csv)
then added 15.28 ± 0.19 million on Std. Across all exports, it saved
7.0934 ± 0.0037 billion. Of those, [Mathlib and CSLib](evidence/bases248-exports.csv)
accounted for 5.592 ± 0.003 and 1.388 ± 0.001 billion. Con Leche
required 64.90 ± 0.56 million more. The two invalid projection
checks each added about 0.03 million.

The [managed peak](evidence/bases248-ledger.csv) remained unchanged on
every export with the maximum rule. With child reuse it grew by
8.76 MiB on Mathlib and 3.19 MiB on CSLib, fell on seven exports and
stayed unchanged on the rest. Measured residency is less precise.
The longest interval between samples was 1.42 seconds on C.
This motivated testing [only immediate parameters](PERFORMANCE-EXPERIMENTS.md#what-if-only-an-immediate-parameter-is-missing).

## Earlier expression row layout

**The expression layout in `014911a` saves 4.7545 ± 0.0022 billion
user instructions** per fresh run of 278 exports (0.52206 ± 0.00025%).
A second series reproduced the instruction saving. Neither series
resolves a change in elapsed time or memory. The ten-second goal
remains open.

| [Four blocks](evidence/headers243-blocks.csv) | A · `4fd0fde` | B · `014911a` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 910.7171 ± 0.0023 | 905.9626 ± 0.0012 | −4.7545 ± 0.0022 |
| Elapsed (s) | 87.38 ± 37.66 | 100.02 ± 47.64 | +12.64 ± 71.37 |
| Child CPU (s) | 544.79 ± 27.97 | 553.25 ± 30.96 | +8.47 ± 46.19 |
| User cycles (billions) | 1117.09 ± 53.14 | 1126.71 ± 37.65 | +9.62 ± 71.24 |
| Peak RSS (GiB) | 5.657 ± 0.393 | 5.798 ± 0.282 | +0.141 ± 0.505 |
| Median RSS (GiB) | 3.816 ± 0.290 | 3.742 ± 0.117 | −0.074 ± 0.301 |

A 16-byte row still holds the first two operands. A separate array
keeps third operands that do not fit in the header.
[Moving the escape bit](PERFORMANCE-EXPERIMENTS.md#which-part-of-the-row-can-the-reader-use-directly)
puts the complete operand lookup key in the low nine bits. The high
17 bits hold encoded depth. The reader skips two rotations and
compares the headers before extracting the larger depth.

We used eight logical CPUs, automatic proof teams, three foreground and
five background file slots, tuned mimalloc, native O3, fat LTO and
independent synthetic PGO. A reuses the image from `0602a90`, which has
identical build inputs to `4fd0fde`. No Arena export was used for training.
Each block ran AB or BA in the sequence AB, BA, BA, AB. The
intervals are two-sided 95% Student half-widths for these fixed images.
All eight runs matched 162 accepts, 116 rejects, [charged work and peak
managed capacity](evidence/headers243-ledger.csv) at 100% counter coverage.

### Did the result hold in reverse order?

We reversed the order in each block (BA, AB, AB, BA) and kept all
eight fresh runs of the same binaries. The instruction saving was
**0.52203 ± 0.00017%**. [All 278 exports](evidence/headers244-exports.csv)
matched the first series on verdict, charged work and peak managed
capacity. Counter coverage was 100%.

| [Confirmation](evidence/headers244-blocks.csv) | A · `4fd0fde` | B · `014911a` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 910.7166 ± 0.0005 | 905.9624 ± 0.0016 | −4.7542 ± 0.0016 |
| Elapsed (s) | 84.76 ± 10.56 | 87.14 ± 17.70 | +2.38 ± 7.44 |
| Child CPU (s) | 548.52 ± 19.95 | 548.45 ± 19.41 | −0.07 ± 8.18 |
| User cycles (billions) | 1122.37 ± 19.41 | 1122.29 ± 34.59 | −0.08 ± 22.16 |
| Peak RSS (GiB) | 5.865 ± 0.219 | 5.910 ± 0.336 | +0.045 ± 0.541 |
| Median RSS (GiB) | 3.712 ± 0.079 | 3.749 ± 0.108 | +0.037 ± 0.149 |

The new image finished sooner in two pairs and later in two. Mathlib
finished last in all eight runs. Other host activity ranged from 35
to 221 CPU-seconds. Gaps of 1.364 and 0.777 seconds in the last two
candidate runs could hide short RSS peaks. Both series measure
variation across runs of these fixed binaries. Training fresh builds
could add further variation.

### Which exports benefited in the first series?

[Standalone Std](evidence/headers243-std.csv) saved 168.06 ± 0.10 million
instructions in four more pairs. Across the [suite](evidence/headers243-exports.csv),
243 exports used fewer instructions on average and 196 did so in every
pair. Mathlib, CSLib, Arena Euler, con-leche, Cedar, Std, Init and
Reachability saved 4.5948 ± 0.0023 billion together. The other 270 saved
159.66 ± 0.11 million. The two invalid
`proj-applied-struct` variants saved 0.821 ± 0.004 and 0.819 ± 0.003
million. The largest mean increase was 924 ± 2,234 instructions on
`tutorial/018_levelParams`. These are descriptive comparisons across
many inputs.

Mathlib saved 2.2989 ± 0.0030 billion instructions, CSLib 762.01 ± 0.54
million and Arena Euler 551.86 ± 0.50 million. At six billion
instructions per virtual second, Mathlib used 75.18816 ± 0.00019
virtual seconds on the pinned `0dd08822` export. This clock covers one
export. The wall clock includes every process through exit.

### What still prevents a ten-second check?

In the first series, other host activity ranged from 26 to 568
CPU-seconds. It includes our fixture verification during part of the fourth
control run. Mathlib
[finished last](evidence/headers243-tail.csv) six times. In the slowest
candidate run, `ite-taken-branch-bad` took 144.31 seconds and finished
last, just after Mathlib. In the other three candidate runs it took
4.32–5.64 seconds. All four used 8.598 billion instructions to three
decimal places. These timings alone cannot distinguish preemption,
blocked work and lower execution throughput.

We sampled concurrent RSS about every 100 ms. The longest gap in the
first series was 281 ms. The tables summarize each run's peak and
median. The
[concurrent peak](evidence/headers243-overlap.csv) depended on which jobs
overlapped. [Individual peaks](evidence/headers243-resident.csv) need
not coincide.

A [separate Proofiler capture](evidence/headers243-trace.csv) spent
543.35 child CPU-seconds. At that rate, even perfect balance gives
67.92 seconds on eight CPUs. [Mathlib](evidence/headers243-finish.csv)
spent 28.66 seconds on CPU and 9.26 ready before its first worker.
The eight workers then ran for 30.55–32.67 CPU-seconds each.
Across the suite, the four physical cores delivered 130.69–145.42
CPU-seconds each, counting both SMT threads. We observed 34.89–34.92
CPU-seconds of shortfall from too few runnable threads and 81.55–81.61
more unused by the checker despite ready threads. The ranges bound
unobserved exits within this one trace.

Proofiler counted 548.87–548.90 scheduled seconds across all threads.
This estimate comes from context switches and differs from the child
CPU counters above. Mathlib accounted for 280.86 scheduled seconds.
Even excluding Mathlib leaves about 268 seconds. Ten seconds on eight
logical CPUs allows 80 CPU-seconds for **all** exports. Both the
serial reader and the evaluator need changes that help other libraries
too.

Of 39,590 [Mathlib instruction samples](evidence/headers243-profile.csv)
before the first worker sample, 16,185 fell in `check_here` and inlined
code. After that point `eval_new` accounted for 67,625 of 253,707.
On the suite trace it also accounted for 1,708 of 4,750 [sampled L3
load misses](evidence/headers243-pebs.csv) on Mathlib workers.
[Instruction addresses](evidence/headers243-instructions.csv) help locate
these sites. The samples do not assign a time saving to any particular
lookup. The [reader and application experiments](PERFORMANCE-EXPERIMENTS.md#can-a-helper-prepare-the-next-page)
explain why high reuse and high parser coverage alone did not reduce
work.

## Earlier universe parameter reuse

**Reusing the ordered universe parameters of a constant saved
1.1078 ± 0.0009 billion user instructions** across all 278 Intel
exports (0.12149 ± 0.00010%). We kept this change for its instruction
saving. Elapsed time and resident memory remain unresolved.

| [Three blocks](evidence/owner241-blocks.csv) | A · `6f96544` | C · `0602a90` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 911.8249 ± 0.0035 | 910.7171 ± 0.0031 | −1.1078 ± 0.0009 |
| Elapsed (s) | 94.33 ± 31.87 | 127.18 ± 182.03 | +32.85 ± 201.39 |
| Child CPU (s) | 560.93 ± 33.04 | 568.60 ± 93.75 | +7.67 ± 113.41 |
| User cycles (billions) | 1133.09 ± 48.07 | 1139.40 ± 73.84 | +6.31 ± 115.32 |
| Peak RSS (GiB) | 5.878 ± 0.422 | 6.250 ± 0.439 | +0.372 ± 0.861 |
| Median RSS (GiB) | 3.765 ± 0.261 | 3.877 ± 0.522 | +0.112 ± 0.779 |

For constants with one or two universe arguments, the worker needs
the names of the formal parameters to decide whether it can reuse a
graph node. It needs them again to intern the substitution on a miss.
C takes the ordered names directly from the refreshed signature when
checking arity. B changed only the miss, passing the earlier probe's
names to the interner. It saved 1.04 ± 0.10 million instructions on
[standalone Std](evidence/owner241-std.csv) but added 0.3654 ± 0.0030
billion on Arena. The [application experiments](PERFORMANCE-EXPERIMENTS.md#when-is-it-cheaper-to-keep-the-application)
show why sharing more upstream state can cost more.

Each release used native O3, fat LTO, independent synthetic PGO, tuned
mimalloc and automatic proof workers on eight Intel logical CPUs.
The suite used three foreground and five background file slots, in
blocks ABC, BCA and CAB. Std also used the three reversed orders
after an initial RSS difference. All ± values are two-sided 95% Student
half-widths across blocks for fixed binaries. Each of the nine runs
matched all 162 accepts, 116 rejects, work charges and managed peaks.
User counter coverage was 100%.

The [export totals](evidence/owner241-exports.csv) show savings of
685.95 ± 1.81 million instructions on Mathlib, 267.73 ± 0.75 million on
CSLib and 79.46 ± 0.16 million on Arena Euler. Standalone Std saved
15.67 ± 0.09 million. Mathlib used 75.57120 ± 0.00061 virtual seconds on
the pinned export. The ten-second objective still requires a different
scale of change. Even at full occupancy, ten seconds permits 80 CPU-seconds.

## Which jobs determined the peaks?

The [last finishers](evidence/owner241-tail.csv) changed with load.
C took 86.01, 211.77 and 83.75 seconds. In its slowest run Mathlib
finished at 151.7 seconds. A 610 kB export, `magma-list-pair-n21`,
finished last. It retired 13.688 billion instructions in each block
despite running for 58, 206 and 81 seconds. Small inputs can start in
[idle-priority slots](arena.py). Other processes used 127, 1,082 and
116 CPU-seconds respectively. We recorded no thread states in these
timed runs, so the source of the delay remains uncertain.

All three sampled peaks were higher for C. At the [third peak](evidence/owner241-overlap.csv)
A was running CSLib and Cedar alongside Mathlib. C reached its peak
later with Init and con-leche. The timing of concurrent jobs can change
the total even if the maximum for each process stays fixed.

The [per-export samples](evidence/owner241-resident.csv) for Arena Euler
showed +67.1 ± 64.7 MiB. In [four standalone pairs](evidence/pilot240-pairs.csv)
on the same bytes, peak RSS changed by +34.8 ± 108.8 MiB and instructions
by −79.54 ± 0.20 million. Managed peaks matched throughout. The separate
runs do not rule out an increase in physical residency.

## What would perfect scheduling buy?

In one separate [Proofiler trace](evidence/owner241-trace.csv),
Mathlib [finished last](evidence/owner241-finish.csv). Its reader
spent 27.51 seconds running and 11.25 ready to run before launching
the workers at 38.76 seconds. Even eliminating all reader scheduling
delay would leave the serial work alone over the ten-second budget.
The eight workers then used 28.92–30.82 CPU-seconds each. Across all
exports, the four physical cores supplied 131.03–132.93 CPU-seconds
each including both SMT threads.

Over the full trace, 32.02 CPU-seconds were unoccupied because too few
checker threads were ready. Another 25.161–25.165 CPU-seconds went
unused by the checker despite runnable threads. These are bounds from
one unobserved exit. Dividing 523.11 child CPU-seconds by eight gives
65.39 seconds at perfect occupancy and the same rate of work.

In a separate [instruction profile](evidence/owner241-profile.csv)
of Mathlib, `check_here` and its inlined callees accounted for 16,431 of
40,176 samples before the first worker sample. After that point,
`eval_new` accounted for 67,951 of 254,601. In the suite trace,
1,652 of 4,476 [sampled loads](evidence/owner241-pebs.csv) on Mathlib
workers fell inside `eval_new`. The [instruction addresses](evidence/owner241-instructions.csv)
identify places to inspect. They do not tell us how much elapsed time
a different lookup would save.

## Earlier application fingerprint and capacity results

**The two changes saved 1.7291 ± 0.0027 billion user instructions
across 278 fresh Intel checks.** The final build averaged 110.99 ± 63.85
seconds on a busy host. The timing remains unresolved. The suite's
sampled peak RSS rose by 153 ± 136 MiB even though the checker needed
less managed capacity on two exports.

| [Four direct pairs](evidence/joint239-blocks.csv) | `380d233` | `b269087` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 913.5530 ± 0.0017 | 911.8239 ± 0.0021 | −1.7291 ± 0.0027 |
| Elapsed (s) | 119.32 ± 46.65 | 110.99 ± 63.85 | −8.33 ± 100.02 |
| Child CPU (s) | 570.70 ± 18.23 | 558.72 ± 34.89 | −11.98 ± 42.60 |
| User cycles (billions) | 1156.49 ± 27.13 | 1136.87 ± 51.18 | −19.62 ± 71.47 |
| Peak RSS (GiB) | 5.735 ± 0.082 | 5.884 ± 0.163 | +0.149 ± 0.132 |
| Median RSS (GiB) | 3.804 ± 0.326 | 3.826 ± 0.240 | +0.022 ± 0.433 |

The control is the Rust source at `380d233`, unchanged at `e2b7b89`.
The candidate combines a [simpler application fingerprint](#isolating-the-application-fingerprint)
with a [smaller final expansion](PERFORMANCE-EXPERIMENTS.md#can-smaller-increments-keep-direct-indexing)
of the worker graph. The expansion alone cost 4.05 ± 2.40 million
instructions in a separate comparison. Both builds used eight Intel
logical CPUs, automatic proof workers, the large graph cache, native O3,
fat LTO, independent synthetic PGO and tuned mimalloc. Nothing was
prechecked. Each process checked one export from scratch.

We ran AB, BA, BA and AB. Each ± gives a two-sided 95% Student
half-width over four blocks, paired for changes. These intervals
measure variation with fixed binaries. Every run matched 162 accepts
and 116 rejects with 100% counter coverage. Work charges matched on
all 278 inputs. The [per-export counts](evidence/joint239-exports.csv)
attribute 941.97 ± 2.89 million fewer instructions to Mathlib and
292.05 ± 0.43 million fewer to CSLib. [Standalone Std](evidence/joint239-std.csv)
saved 64.90 ± 0.10 million. Mathlib used 75.6854 ± 0.0003
[virtual seconds](README.md#arena-virtual-time-and-elapsed-time)
on the pinned export.

* [Managed peaks](evidence/joint239-charges.csv) fell 144 MiB on
  Cedar and 48 MiB on Arena Euler. The other 276 were unchanged.
  The suite sums [sampled process RSS](evidence/joint239-resident.csv)
  at each instant, including any shared pages counted in multiple
  processes. The [mix of active exports](evidence/joint239-overlap.csv)
  differed within every pair at the peak. Arena Euler was absent
  at all eight peaks. Cedar was present at three. This comparison
  cannot attribute the increase in resident memory to array growth.
* Other work consumed 24–739 CPU-seconds during the candidate runs.
  In three of them [the last check](evidence/joint239-finish.csv)
  was `perf/magma-list-pair-n21`, finishing 1.39–2.49 seconds after
  Mathlib. In the fourth, Mathlib finished 23.84 seconds after the
  next-to-last export. Finish order depends on the run.
* **Ten seconds allow 80 CPU-seconds.** At the measured rate,
  perfect occupancy with unchanged work would take 69.84 ± 4.36 s.
  Reaching ten seconds at that rate requires cutting CPU service by
  85.66 ± 0.90%. Even the 275 checks outside Mathlib, CSLib and
  Arena Euler used 219.3784 ± 0.0003 billion instructions, more
  than the 130.71 ± 8.20 billion that would fit.

## What does the final worker trace show?

In a separate [Proofiler recording](evidence/slab238-trace.csv)
Mathlib's reader ran for 29.36 seconds. It was ready to run for
another 12.86 before launching the eight proof workers. Mathlib
[finished last](evidence/slab238-finish.csv). Its busiest worker
used 30.71 CPU-seconds, 0.84 above the mean. The four physical cores
supplied 131.18–136.81 CPU-seconds of checker time each.

Across all eight logical CPUs, 30.846–30.875 CPU-seconds of capacity
were unused because too few checker threads were ready. Another
64.691–64.748 CPU-seconds went to other activity or idle time while
checker threads were runnable. These are bounds for a single trace
with two unobserved exit times. The workload on the host changed
between recordings.

In a separate [Mathlib instruction profile](evidence/slab238-profile.csv),
`eval_new` and its inlined callees accounted for 69,379 of 255,046
post-launch samples. That symbol also accounted for 2,905 of 9,541
suite [load samples](evidence/slab238-pebs.csv). The next experiment
should separate the cost of resolving an application from the cost
of using it. In particular, count which constructed arguments a
conversion actually forces and which have already passed an identical
check. Include the cost of discovering a repeated judgment. The
[shape cache](PERFORMANCE-EXPERIMENTS.md#can-a-typed-application-remember-its-syntax-across-substitutions)
lost even though reading a cached shape avoided a second syntax walk.

## Isolating the application fingerprint

**The application fingerprint saved 1.7337 ± 0.0018 billion user
instructions across 278 fresh checks.** The Intel build averaged
77.74 ± 6.45 seconds. The paired elapsed change of −0.44 ± 10.55
seconds leaves the effect on wall time unresolved. Other processes
used 51 ± 38 CPU-seconds during these runs.

| [Four rotated blocks](evidence/scale236-blocks.csv) | `380d233` | `6acb150` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 913.5549 ± 0.0022 | 911.8212 ± 0.0013 | −1.7337 ± 0.0018 |
| Elapsed (s) | 78.18 ± 6.13 | 77.74 ± 6.45 | −0.44 ± 10.55 |
| Child CPU (s) | 540.09 ± 13.65 | 542.69 ± 18.41 | +2.61 ± 28.90 |
| User cycles (billions) | 1112.60 ± 10.55 | 1105.62 ± 7.70 | −6.98 ± 14.24 |
| Peak RSS (GiB) | 5.837 ± 0.230 | 5.744 ± 0.265 | −0.093 ± 0.354 |
| Median RSS (GiB) | 3.680 ± 0.073 | 3.671 ± 0.010 | −0.009 ± 0.078 |
| Mathlib instructions (billions) | 455.0560 ± 0.0021 | 454.1111 ± 0.0016 | −0.9448 ± 0.0013 |
| CSLib instructions (billions) | 151.8474 ± 0.0004 | 151.5545 ± 0.0003 | −0.2929 ± 0.0005 |
| Arena Euler instructions (billions) | 86.9819 ± 0.0002 | 86.7778 ± 0.0003 | −0.2041 ± 0.0003 |

The table compares arms A and B of the [application study](PERFORMANCE-EXPERIMENTS.md#where-can-an-application-disappear).
Both used eight logical CPUs, native O3, independent synthetic PGO,
fat LTO, automatic proof workers, the large graph cache and tuned
mimalloc. Every ± is the half-width of a two-sided 95% Student
interval across blocks. The last column uses differences within
blocks. Counter coverage was 100%. Peak and median RSS cover
simultaneous checker processes. All work charges, managed peaks
and verdicts matched across A and B.

* [Standalone Std](evidence/scale236-std.csv) saved 65.05 ± 0.25
  million instructions. The [export totals](evidence/scale236-exports.csv)
  attribute more than half of the suite saving to Mathlib.
  Mathlib took 75.6852 ± 0.0003 [virtual seconds](README.md#arena-virtual-time-and-elapsed-time)
  on this pinned input.
* Ten seconds on eight logical CPUs allow 80 CPU-seconds. At the
  measured rate that would cover 134.46 ± 4.64 billion instructions.
  Even without Mathlib, CSLib and Arena Euler, the other 275 checks
  used 219.3778 ± 0.0002 billion. Perfect occupancy with unchanged
  service would take 67.84 ± 2.30 seconds. The required reduction
  in service at that rate is 85.25 ± 0.51%.

## What did the application change leave on the critical path?

Mathlib finished last in the separate [Proofiler run](evidence/scale236-finish.csv).
Its [reader](evidence/scale236-trace.csv) ran for 27.85 seconds and
was ready to run for another 5.53 before eight workers started.
They used 29.26–30.48 CPU-seconds each. The busiest was only 0.60
above their mean. Their combined runnable time waiting for a CPU
was 79.13 seconds. A ready thread can be waiting behind another
checker thread or an unrelated task.

The four physical cores supplied 130.60–135.18 checker CPU-seconds
apiece. Of the missing capacity, 33.528–33.532 CPU-seconds had too
little work ready. Another 31.670–31.677 went unused by the checker
despite ready work. These ranges bound missing thread exits in
one recording. They are separate from the variation across runs.

In an independent [Mathlib profile](evidence/scale236-profile.csv),
the graph evaluator's `eval_new` and its inlined calls accounted for
69,859 of 255,049 post-launch instruction samples. The [load profile](evidence/scale236-pebs.csv)
assigned 2,848 of 9,448 suite samples to the same symbol. Neither
profile measures the gain from removing a lookup. The [consumer
counts](PERFORMANCE-EXPERIMENTS.md#where-can-an-application-disappear)
show why a missing type derivation alone cannot justify skipping it.

## Earlier argument reuse measurements

**The earlier Intel build completed 278 fresh checks in 69.75 ± 0.73 seconds.**
It still needs to shed about 85% of its CPU work to fit into ten seconds
at the current processing rate. The [last two changes](PERFORMANCE-EXPERIMENTS.md#which-argument-checks-can-a-compiled-signature-share)
reduced instruction counts. Neither paired timing interval excludes zero.

| [Four full pairs](evidence/prefix230-blocks.csv) | `31a39c5` | `380d233` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 915.2669 ± 0.0017 | 913.5540 ± 0.0015 | −1.7129 ± 0.0013 |
| Elapsed (s) | 70.36 ± 1.72 | 69.75 ± 0.73 | −0.61 ± 1.30 |
| Child CPU (s) | 526.61 ± 11.38 | 522.61 ± 4.13 | −4.00 ± 7.51 |
| User cycles (billions) | 1094.86 ± 3.59 | 1097.24 ± 4.58 | +2.38 ± 5.26 |
| Peak RSS (GiB) | 5.937 ± 0.214 | 5.755 ± 0.130 | −0.181 ± 0.124 |
| Median RSS (GiB) | 3.744 ± 0.087 | 3.715 ± 0.035 | −0.029 ± 0.057 |
| Mathlib instructions (billions) | 456.0514 ± 0.0016 | 455.0553 ± 0.0011 | −0.9962 ± 0.0010 |
| CSLib instructions (billions) | 152.0876 ± 0.0005 | 151.8475 ± 0.0005 | −0.2401 ± 0.0009 |
| Arena Euler instructions (billions) | 87.2956 ± 0.0002 | 86.9819 ± 0.0001 | −0.3137 ± 0.0001 |

The table uses `span228` on eight logical CPUs. Both arms used native
O3, synthetic PGO, fat LTO, automatic workers and tuned mimalloc.
We ran AB, BA, BA, AB. Each ± is the half-width of a two-sided 95%
Student interval for the mean or the within-block difference. Every run
matched 162 accepts and 116 rejects. The RSS observations cover concurrent
checker processes. The new program uses an additional four bytes per
compiled Pi. Nine managed peaks rose, including 11.93 MiB on CSLib.
Five fell. Lower measured RSS does not imply a lower budget requirement.

* `31a39c5` avoids allocating two worklists when validation shows a
  binding cannot change the root. In three separate rotations against
  `edbdcb7` it saved 80.9 ± 1.3 million instructions. All managed peaks
  matched. The earlier and later timing series have different controls.
* `380d233` remembers exactly which leading arguments have already passed
  the same domain checks. On [standalone Std](evidence/prefix230-std.csv)
  it saved 49.73 ± 0.08 million instructions but took 0.091 ± 0.077 more
  CPU-seconds. The [per-export counts](evidence/prefix230-exports.csv)
  show that the biggest saving came from Mathlib.
* Mathlib used 75.8425 ± 0.0002 [virtual seconds](README.md#arena-virtual-time-and-elapsed-time)
  on the pinned export. Even without Mathlib, CSLib and Arena Euler, the
  remaining 275 exports consumed 219.6693 ± 0.0001 billion instructions.
  At each run's measured rate, 80 CPU-seconds would allow 139.85 ± 1.10
  billion for **all** inputs. Perfect occupancy at fixed CPU cost would
  take 65.33 ± 0.52 seconds. Reaching ten seconds at that rate requires
  removing 84.69 ± 0.12% of the CPU work.

## Which work still determines completion?

Mathlib finished last in each pair and in the separate [Proofiler
recording](evidence/span228-trace.csv). Its reader ran for 26.06 seconds
and spent another 6.07 seconds ready to run before launching the eight
workers. The busiest worker used 30.59 CPU-seconds, only 0.84 above
their mean. The four physical cores supplied 128.95–129.83 checker
CPU-seconds apiece. The trace bounds the gap with too little runnable
work at 31.793–31.798 CPU-seconds, and the gap with runnable work
at 6.067–6.078 CPU-seconds. These are bounds on one recording due to
unobserved thread exits. They do not estimate run-to-run variation.

In a separate [Mathlib instruction profile](evidence/span228-profile.csv),
`eval_new` and its inlined callees accounted for 70,005 of the
255,682 samples after launch. The [load profile](evidence/span228-pebs.csv)
attributes 2,741 of 9,303 suite samples to the same symbol. Both point
toward avoiding construction of intermediate values. They cannot tell
us which constructions are necessary. Count completed judgments and
their actual consumers before changing the scheduling policy.

## Earlier universe summary and constant lookup measurements

**The Intel run averaged 76.47 ± 9.05 seconds for 278 fresh exports.**
The [reader and evaluator changes](PERFORMANCE-EXPERIMENTS.md#can-we-avoid-rebuilding-constants)
together saved **3.8819 ± 0.0043 billion user instructions**.
The elapsed change was −1.30 ± 7.27 seconds. Host contention leaves
the timing effect uncertain. All 278 work charges and managed peaks
matched the control.

| [Full suite](evidence/variants221-blocks.csv) | `4d32962` | `0f5bf5f` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 919.2281 ± 0.0020 | 915.3462 ± 0.0026 | −3.8819 ± 0.0043 |
| Elapsed (s) | 77.77 ± 5.54 | 76.47 ± 9.05 | −1.30 ± 7.27 |
| Child CPU (s) | 542.31 ± 6.73 | 534.14 ± 17.50 | −8.17 ± 19.17 |
| User cycles (billions) | 1104.72 ± 20.70 | 1107.67 ± 14.38 | +2.95 ± 9.24 |
| Peak RSS (GiB) | 5.520 ± 0.404 | 5.682 ± 0.455 | +0.162 ± 0.706 |
| Median RSS (GiB) | 3.647 ± 0.063 | 3.682 ± 0.045 | +0.034 ± 0.101 |
| Mathlib instructions (billions) | 458.1860 ± 0.0019 | 456.0815 ± 0.0022 | −2.1045 ± 0.0034 |
| CSLib instructions (billions) | 152.9214 ± 0.0003 | 152.1026 ± 0.0006 | −0.8189 ± 0.0007 |
| Arena Euler instructions (billions) | 87.7534 ± 0.0003 | 87.3047 ± 0.0002 | −0.4487 ± 0.0004 |
| Other host work (CPU-s) | 50.7 ± 42.4 | 51.4 ± 55.4 | +0.7 ± 40.5 |

We compared the same native O3, synthetic PGO, fat LTO and tuned
mimalloc configuration across four balanced blocks on eight logical
CPUs. The intervals are two-sided 95% Student intervals on means
or on paired differences. All runs matched 162 accepts and 116 rejects.
RSS covers concurrent checker processes. We repeated an interrupted
block in full. Its unpaired first run (81.04 seconds,
915.3471 billion instructions) is outside these intervals.

* `313892e` propagates universe summaries through runs of inline rows.
  It saved 2.3281 ± 0.0023 billion instructions across Arena.
* `0f5bf5f` probes the graph directly with the declaration and one or
  two substituted universe levels. It saved another
  1.5538 ± 0.0021 billion. [Standalone Std](evidence/variants221-std.csv)
  changed by +6.25 ± 0.14 million on that step.
* Mathlib used 76.0136 ± 0.0004 [virtual seconds](README.md#arena-virtual-time-and-elapsed-time)
  on the pinned export. The [remaining 275 exports](evidence/variants221-exports.csv)
  after excluding Mathlib, CSLib and Arena Euler still needed
  219.8574 ± 0.0007 billion instructions. At the measured instruction rate,
  ten seconds at full utilization would allow 137.14 ± 4.52 billion for
  the entire suite. That implies a reduction of 85.02 ± 0.49% if the
  rate stays fixed.

## Where did the worker time go?

Mathlib finished last in all four measured runs of this build and in the
[separate scheduler trace](evidence/variants221-finish.csv). The
[Proofiler recording](evidence/variants221-trace.csv) shows its reader spent
29.71 seconds running and 9.65 ready before launching eight workers.
They used 31.24–33.22 CPU-seconds each. The busiest exceeded their
mean by 0.82 CPU-seconds. Across the suite, physical cores supplied
128.49–150.82 checker CPU-seconds each.

The recording separates a shortage of runnable work (35.62 CPU-seconds)
from capacity left unused with runnable work (84.74 CPU-seconds). The
host had 103.53 CPU-seconds of other activity. The
[extra table](evidence/calls218-trace.csv) and [operand loop](evidence/operands220-trace.csv)
recordings each had less than five CPU-seconds of the latter gap.
These are individual observations under different loads.

The [instruction profile](evidence/variants221-profile.csv) of a separate
Mathlib run counted 40,201 samples before the first worker and
256,321 after. Of the latter, 70,000 were in `eval_new`, including
inlined code. The full suite also had [2,893 of 9,786 sampled L3 misses](evidence/variants221-pebs.csv)
there. Its [two most frequent sampled instructions](evidence/variants221-instructions.csv)
are at or near comparisons with a 16-byte stride. This points to context
lookups as a candidate for removing whole evaluations. Sample frequency
alone cannot establish how many cycles they cost.

## Earlier training, binder and theorem replay measurements

**Three changes saved an estimated 25.8268 ± 0.0126 billion user instructions**
across 278 fresh checks. The last build in that series (`4d32962`) took
**70.81 ± 2.10 seconds** on eight Intel logical CPUs.
The paired measurements leave the elapsed effect uncertain.
[The review of all 40 proposals](PERFORMANCE-EXPERIMENTS.md) describes
where each one helped, which costs moved elsewhere and what remains open.

| Change vs. preceding build | All 278 (billion instructions) | Mathlib (billion instructions) | Elapsed (s) | Peak RSS (GiB) |
|---|---:|---:|---:|---:|
| [Train on polymorphic maps](PERFORMANCE-EXPERIMENTS.md#how-much-does-training-matter) | −6.8720 ± 0.0021 | −3.6405 ± 0.0017 | +1.94 ± 4.68 | −0.236 ± 0.337 |
| [Recover wide binder masks](PERFORMANCE-EXPERIMENTS.md#which-bindings-does-a-wide-body-actually-read) | −4.2033 ± 0.0034 | −1.2087 ± 0.0025 | −1.71 ± 8.99 | +0.307 ± 0.451 |
| [Review stalled theorem checks](PERFORMANCE-EXPERIMENTS.md#what-if-the-checker-is-still-making-progress) | −14.7514 ± 0.0028 | +0.0831 ± 0.0018 | −1.62 ± 3.78 | −0.094 ± 0.260 |

Each row uses four fresh pairs in AB, BA, BA, AB order and shows
mean changes ± 95% Student intervals. The builds form a chain from
`f1a693e` through `2cfaec2` and `cf64a0e` to `4d32962`. Each subsequent comparison
used the preceding candidate executable as its control. We added the three paired instruction changes.
To give their sum at least 95% coverage under the same Student model,
we added the half-widths at 98⅓% per change (Bonferroni). This excludes
variation between compiler versions, hosts and future builds.

The last change helped three invalid proofs. The remaining 275 exports
cost an extra 187.13 ± 2.82 million instructions in that comparison.
Across all three changes Mathlib saved 4.7661 ± 0.0093 billion
instructions. This leaves the dominant library on the critical path.

## How far is ten seconds?

At full utilization eight logical CPUs supply 80 CPU-seconds. At that build’s
observed instruction rate this would cover 139.35 ± 2.77 billion instructions.
Reaching the target at that rate requires removing 84.84 ± 0.30% of the work.
A change in memory access, clock speed or instruction mix can change the
rate. Mathlib finished last in all four runs of that image.

| [Last four pairs](evidence/replay210-blocks.csv) | `cf64a0e` | `4d32962` | Paired change |
|---|---:|---:|---:|
| User instructions (billions) | 933.9793 ± 0.0009 | 919.2280 ± 0.0030 | −14.7514 ± 0.0028 |
| Elapsed (s) | 72.43 ± 2.57 | 70.81 ± 2.10 | −1.62 ± 3.78 |
| Child CPU (s) | 537.06 ± 4.40 | 527.80 ± 10.45 | −9.26 ± 13.95 |
| User cycles (billions) | 1116.23 ± 9.45 | 1096.47 ± 5.51 | −19.76 ± 9.48 |
| Peak RSS (GiB) | 5.560 ± 0.331 | 5.466 ± 0.192 | −0.094 ± 0.260 |
| Median RSS (GiB) | 3.648 ± 0.049 | 3.606 ± 0.061 | −0.043 ± 0.103 |
| Mathlib instructions (billions) | 458.1025 ± 0.0010 | 458.1856 ± 0.0020 | +0.0831 ± 0.0018 |
| Other host work (CPU-s) | 19.1 ± 20.0 | 11.5 ± 7.1 | −7.6 ± 22.2 |

All runs used the pinned Arena exports, native O3, fat LTO,
synthetic PGO and tuned mimalloc. Each run matched the same 162 accepts
and 116 rejects. Counts are for user space. The resident set includes
concurrent checker processes. No proof library supplied training data.

### Which checks benefited?

The [input list](evidence/forty-inputs.csv) gives byte counts, hashes,
formats and judgments. Of 278 inputs, 276 are marked 3.1.0 and two
index tests are marked 0.1.0. Arena permits either outcome for 30 exports.
We grouped all 278 by the verdict the checker actually returned. Each verdict
agreed across all 24 runs. The changes use the same three comparisons
and interval method as above. All quantities are billions of user
instructions. The final column uses only the last four candidate runs.
The [training](evidence/retrained-exports.csv), [mask](evidence/localmask-exports.csv)
and [replay](evidence/replay210-exports.csv) totals can be regrouped by
export using the same list.

| Group | Exports | Final | Combined change |
|---|---:|---:|---:|
| Mathlib, CSLib and Arena Euler | 3 | 698.860521 ± 0.002532 | −7.653142 ± 0.011208 |
| Other accepts | 159 | 207.430723 ± 0.000591 | −3.284313 ± 0.003306 |
| Three expensive rejections | 3 | 1.244466 ± 0.000004 | −14.798752 ± 0.000038 |
| Other rejections | 113 | 11.692250 ± 0.000031 | −0.090563 ± 0.000124 |

Across the 162 accepts, the change was −10.937455 ± 0.012584 billion instructions.
Even without Mathlib, CSLib or Arena Euler the remaining 275 inputs
would require 220.367439 ± 0.000606 billion instructions at their
current costs. That alone exceeds the ten-second projection.
This makes work shared by many libraries a higher priority than another
input-specific shortcut.

### What did the scheduler actually have available?

These four Proofiler recordings are separate from the balanced pairs.
`retrained` is the PGO change alone. `replay203` and `replay208` include
the bounded mask table and respectively the short and longer replay windows.
`replay210` uses progress reviews on the same table.
Each ran all 278 checks once with an uninstrumented release build.
Launch is measured from the start of the suite. Pre-launch CPU and
ready time belong to Mathlib's reader, and the worker range gives
Mathlib CPU-seconds. The excess is its busiest worker minus the mean.
The last column adds both hardware threads on each physical core
across the entire suite.

| Recording | Last export | Launch (s) | Reader CPU (s) | Reader ready (s) | Workers (CPU-s) | Excess (CPU-s) | Physical cores (CPU-s) |
|---|---|---:|---:|---:|---:|---:|---:|
| [retrained](evidence/retrained-trace.csv) | [mathlib](evidence/retrained-finish.csv) | 40.13 | 29.74 | 10.39 | 28.97–30.65 | 0.69 | 134.80–140.04 |
| [replay203](evidence/replay203-trace.csv) | [mathlib](evidence/replay203-finish.csv) | 38.97 | 29.94 | 9.03 | 29.41–31.47 | 1.14 | 133.44–140.19 |
| [replay208](evidence/replay208-trace.csv) | [mathlib](evidence/replay208-finish.csv) | 33.00 | 27.12 | 5.88 | 29.49–31.01 | 0.62 | 129.31–131.78 |
| [replay210](evidence/replay210-trace.csv) | [mathlib](evidence/replay210-finish.csv) | 32.84 | 27.29 | 5.55 | 28.52–30.32 | 0.77 | 127.80–131.19 |

A shortage counts unused CPU-seconds with too few runnable checker
threads. The next column counts unused capacity with enough runnable
threads. The ranges bound partially observed thread exits. Other host activity can overlap these gaps.

| Recording | Shortage (CPU-s) | Gap with runnable work (CPU-s) | Other host work (CPU-s) | Samples at the most frequent site / total | Site |
|---|---:|---:|---:|---:|---|
| retrained | 27.42–27.42 | 39.48–39.49 | 47.81 | [3,294 / 9,603](evidence/retrained-pebs.csv) | [`eval_new`](evidence/retrained-instructions.csv) |
| replay203 | 34.26–34.28 | 37.64–37.68 | 48.96 | [3,282 / 9,554](evidence/replay203-pebs.csv) | [`eval_new`](evidence/replay203-instructions.csv) |
| replay208 | 29.87–29.87 | 3.93–3.93 | 9.30 | [3,192 / 9,270](evidence/replay208-pebs.csv) | [`eval_new`](evidence/replay208-instructions.csv) |
| replay210 | 33.18–33.19 | 3.38–3.39 | 8.60 | [3,126 / 9,300](evidence/replay210-pebs.csv) | [`eval_new`](evidence/replay210-instructions.csv) |

The load samples count retired user loads missing L3. The reported
instruction can follow the load. Sample frequency alone gives no
estimate of stall time. The first recording placed two of the three
most frequent instruction locations at or next to comparisons using
a 16-byte stride in `eval_new`. [Reusing the last argument lookup](PERFORMANCE-EXPERIMENTS.md#can-adjacent-arguments-share-a-context-lookup)
reduced charged work but raised instructions on both tested libraries.

One recording per binary locates work. The elapsed comparisons in
the paired tables are the tests of speed.

## Earlier compiled binder results at `83add0d`

**All 278 fresh Arena checks took 78.18 ± 4.65 seconds on eight logical Intel CPUs.**
The checker saved **2.3361 ± 0.0018 billion user instructions**
(0.2466 ± 0.0002%). The paired elapsed change was −2.90 ± 16.95 seconds.
The effects on wall time and peak RSS remain uncertain.

Across the four experiments since `5b4eab4`, the five changes we kept
saved **8.937 ± 0.022 billion instructions** on the suite, including
**4.150 ± 0.019 billion** on Mathlib. This adds the paired changes
from the three [earlier experiments](#what-did-the-three-comparisons-measure)
and this one. Consecutive comparisons shared the same binary. Adding
the four 98.75% Student half-widths gives a conservative 95% interval.

## How far are we from ten seconds?

At this processing rate, 80 CPU-seconds would cover
137.19 ± 1.08 billion user instructions. The suite used
945.0577 ± 0.0018 billion. At full utilization the required reduction
would be 85.48 ± 0.11% if the processing rate stayed the same.
Precomputation must be independent of the checked libraries.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 947.3938 ± 0.0023 | 945.0577 ± 0.0018 | −2.3361 ± 0.0018 |
| Elapsed (s) | 81.08 ± 14.98 | 78.18 ± 4.65 | −2.90 ± 16.95 |
| Child CPU (s) | 563.28 ± 38.42 | 551.10 ± 4.32 | −12.18 ± 38.43 |
| User cycles (billions) | 1145.95 ± 5.70 | 1141.22 ± 7.80 | −4.74 ± 12.20 |
| Peak RSS (GiB) | 6.016 ± 0.244 | 6.033 ± 0.214 | +0.016 ± 0.409 |
| Median RSS (GiB) | 3.676 ± 0.159 | 3.652 ± 0.036 | −0.023 ± 0.167 |
| Mathlib instructions (billions) | 463.9196 ± 0.0017 | 462.9542 ± 0.0011 | −0.9653 ± 0.0010 |
| Other host work (CPU-s) | 68.3 ± 84.5 | 49.0 ± 28.7 | −19.3 ± 109.8 |

The table compares `cda1627` (A) with `83add0d` (B). C added private chains to B and remains experimental.
M and B in the column headings mean millions and billions of retired user instructions.

| Paired change | Std (M) | Mathlib (B) | All 278 (B) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| B − A · Read selected arguments | −153.78 ± 0.32 | −0.9653 ± 0.0010 | −2.3361 ± 0.0018 | −2.90 ± 16.95 | +0.016 ± 0.409 |
| C − B · Append private chains | −77.66 ± 0.21 | −0.4277 ± 0.0016 | −1.0163 ± 0.0028 | +7.58 ± 19.47 | −0.123 ± 0.915 |
| C − A · Combined | −231.44 ± 0.20 | −1.3931 ± 0.0008 | −3.3524 ± 0.0016 | +4.68 ± 35.16 | −0.107 ± 0.952 |

## Which argument positions does a compiled binder use?

A compiled lambda or Pi refers to a subset of its earlier arguments.
In [the evaluator](../../src/check/environment/kernel/dag/heap.rs),
each set bit marks a position counted from the end of the checked prefix.
We can visit those bits in order and leave the other slots zero. The
ordinary path still walks its linked environment. Both paths compare
the selected values exactly on a hash match. The checker verifies even
unused arguments and charges the original width.

A separate [counter run](evidence/bindings-counts.csv) per library on A
measured the positions covered by nonempty masks. The last two columns
describe what happened when the binder itself was absent. Reuse counts
slots supplied by an existing environment. The last column counts
attempts stopped by the step check before constructing a chain.

| Library | Positions read by body | Unused positions | Reused slots on misses | Step stops before storage |
| --- | ---: | ---: | ---: | ---: |
| Std | 3,417,781 | 3,438,348 (50.1%) | 772,507 (45.1%) | 1 |
| Cedar | 4,242,961 | 4,351,200 (50.6%) | 1,025,721 (44.0%) | 0 |
| CSLib | 8,531,208 | 7,804,836 (47.8%) | 2,754,483 (48.1%) | 10 |
| Arena Euler | 3,190,321 | 3,334,251 (51.1%) | 943,153 (49.4%) | 6 |

The [compiled argument loop](evidence/bindings-loop.csv) in the Intel
release already skipped the load for an unused position. It still
executed 24 instructions there, including address and bounds checks,
and 29 at a selected position. B uses `tzcnt` to find the next position
and `blsr` to clear its bit. It executes 15 instructions per selected
position in this loop. Multiplying these path lengths by the counts
above gives an estimate for the loop alone. The measured differences
also include setup, linked environments and other code generation.

[Per-export measurements](evidence/bindings-exports.csv) are in millions of user instructions.

| Input | Estimated loop change (M) | B − A (M) | C − B (M) | C − B managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Mathlib | — | −965.35 ± 1.00 | −427.70 ± 1.59 | +1.56 |
| CSLib | −306.75 | −435.33 ± 1.11 | −185.14 ± 1.12 | −6.76 |
| Arena Euler | −124.69 | −181.15 ± 0.31 | −61.15 ± 0.09 | +5.78 |
| Cedar | −163.83 | −214.61 ± 0.53 | −100.74 ± 0.45 | +8.71 |
| Std | −130.37 | −153.80 ± 0.31 | −77.58 ± 0.26 | +11.27 |
| Reachability | — | −7.55 ± 0.04 | −7.01 ± 0.03 | +0.82 |

We also tried storing the whole chain in one reservation on a miss.
That saved individual lookups and a second search for the binder's
index slot. It gave up sharing between different binders.

We kept B (`83add0d`), which preserved all 278 work charges and
managed peaks. C saved another 1.0163 ± 0.0028 billion
instructions but raised 11 managed peaks. The largest increase was
19.62 MiB on Con-Leche. Two peaks fell. Suite RSS and elapsed time
were inconclusive.

The [sharing test](capture_controls.py) varies the domain of each
lambda while its body always selects the oldest argument. A first
version checked the calls separately and never reached the compiled
path. A single large proof also lost coverage as it grew. We grouped
32 calls per proof and checked that repeated uses actually compiled.

With 4,096 calls and a 24-position prefix, B reused 98,279 of the
98,280 slots requested on compiled binder misses. Private chains
raised the managed peak from 6.696 to 7.695 MiB (+14.9%), while
saving 2.188 ± 0.004 million instructions. Each peak was identical
across [four paired runs](evidence/bindings-share.csv) with one worker.
The extra storage grows with the number of distinct binders sharing
a prefix. Retaining the index avoids that cost.

### How we checked the comparison

The [three complete blocks](evidence/bindings-blocks.csv) ran in orders
ABC, BCA and CAB. Each release used native O3, fat LTO, tuned mimalloc,
automatic workers and a separate library-independent synthetic PGO build.
Each run started a fresh checker for every pinned Arena 3.1 export and
matched all 162 accepts and 116 rejections. Error bars are 95% Student
intervals over three runs or paired differences. [Standalone Std](evidence/bindings-std.csv)
used the same order. The [four preliminary blocks](evidence/bindings-pilots.csv)
used native O2 on Std. The release table excludes these screens.

We also varied the referenced positions and supplied correct, unused
and ill-typed arguments in 727 generated exports. All releases accepted
249 and rejected 478. Changing an unused argument to another valid
proposition preserved the verdict. Substituting a proof where a
proposition was required always failed.

<details>
<summary>Did the workers finish together?</summary>

In one [Proofiler trace](evidence/bindings-trace.csv) of the optimized
sparse capture build, Mathlib launched its team at 38.11 seconds. Before
launch the reader ran for 30.00 seconds and spent 8.10 seconds ready
to run. Worker CPU time ranged from 29.26 to 31.23 seconds. The
busiest worker used 0.79 seconds more than the mean.
[Mathlib finished last](evidence/bindings-finish.csv).

The four physical cores delivered 139.17, 139.91, 134.53 and 136.52
CPU-seconds across their hardware threads. The suite lacked runnable
work for 26.31 CPU-seconds. About 18.6 of those CPU-seconds
came before Mathlib launched its team. This estimate accounts for unobserved
thread exits.

Of 4,572 [last-level load miss samples](evidence/bindings-pebs.csv)
in Mathlib workers, 1,944 landed in `eval_new` or its inlined callees.
The [sampled instructions](evidence/bindings-instructions.csv) identify
where to investigate memory access. They cannot predict savings from
changing the evaluator.

</details>

## Earlier cache, reduction, reader and scheduler measurements

**All 278 fresh Arena checks took 83.98 ± 16.40 seconds on eight logical Intel CPUs.**
Across three experiments from `5b4eab4` to `cda1627`, the retained
changes saved **6.601 ± 0.016 billion user instructions**
on the suite and **3.185 ± 0.015 billion** on Mathlib.
The table compares `818f6ee` with `cda1627` in the final experiment.
The paired elapsed and peak RSS intervals include zero.

## How far are we from ten seconds?

At this processing rate, 80 CPU-seconds would cover
132.69 ± 6.85 billion user instructions. The suite used
947.3937 ± 0.0026 billion. At full utilization the required reduction
would be 85.99 ± 0.72% if the processing rate stayed the same.
Precomputation must be independent of the checked libraries.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 951.8531 ± 0.0015 | 947.3937 ± 0.0026 | −4.4594 ± 0.0018 |
| Elapsed (s) | 85.17 ± 25.49 | 83.98 ± 16.40 | −1.19 ± 9.10 |
| Child CPU (s) | 568.48 ± 54.15 | 571.35 ± 29.13 | +2.86 ± 46.32 |
| User cycles (billions) | 1157.92 ± 42.28 | 1151.93 ± 12.62 | −6.00 ± 32.39 |
| Peak RSS (GiB) | 5.743 ± 0.531 | 5.910 ± 1.025 | +0.167 ± 0.493 |
| Median RSS (GiB) | 3.739 ± 0.033 | 3.736 ± 0.174 | −0.003 ± 0.205 |
| Mathlib instructions (billions) | 465.7238 ± 0.0017 | 463.9196 ± 0.0015 | −1.8042 ± 0.0013 |
| Other host work (CPU-s) | 97.1 ± 156.4 | 80.5 ± 117.9 | −16.5 ± 49.9 |

## What did the three comparisons measure?

Starting at `5b4eab4`, each experiment used the preceding winner
as its A build. B added one change and C added another on top of B.
The second row of each pair below compares C against B. The cache
build was `0aa5fef` and the reduction build was `818f6ee`.
The direct reader was `795f029` and the new schedule was `cda1627`.

The three blocks ran ABC, BCA and CAB.
Each run launched a fresh checker for every pinned Arena 3.1 export
and reproduced 162 accepts and 116 rejections. The Intel releases
used native O3, fat LTO, tuned mimalloc, automatic workers and
library-independent synthetic PGO. ± denotes a 95% Student interval
over the three runs or within-block differences. M and B mean
millions and billions of retired user instructions.

| Change | Std (M) | Mathlib (B) | All 278 (B) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Defer the first exact lookup | −76.97 ± 0.06 | −1.0350 ± 0.0023 | −1.2998 ± 0.0050 | +0.17 ± 46.60 | +0.174 ± 0.768 |
| Also reuse parser vectors (excluded) | +123.05 ± 0.11 | +1.2947 ± 0.0025 | +2.6891 ± 0.0036 | −8.08 ± 24.42 | −0.054 ± 0.252 |
| Save the last uncached head | −50.80 ± 0.16 | −0.3456 ± 0.0046 | −0.8420 ± 0.0023 | −3.50 ± 10.68 | +0.123 ± 1.060 |
| Also match domain types (excluded) | +125.82 ± 0.08 | +3.2326 ± 0.0024 | +5.4413 ± 0.0025 | +3.59 ± 18.58 | +0.207 ± 0.520 |
| Read resident names directly | −250.68 ± 0.10 | −1.8063 ± 0.0045 | −4.1960 ± 0.0049 | −5.31 ± 15.12 | +0.164 ± 0.308 |
| Group singleton consumers | −111.61 ± 0.09 | +0.0020 ± 0.0033 | −0.2634 ± 0.0034 | +4.12 ± 7.18 | +0.004 ± 0.666 |

The [cache](evidence/guarded-blocks.csv), [reduction](evidence/expect-blocks.csv)
and [reader](evidence/names-blocks.csv) suites each have a matching
standalone Std comparison for the [cache](evidence/guarded-std.csv),
[reduction](evidence/expect-std.csv) and [reader](evidence/names-std.csv).
The cumulative instruction estimate sums the paired changes. The
binaries at both boundaries were identical. Adding the three 98⅓%
Student half-widths gives a conservative 95% interval without requiring
independent batches. Host contention varied, so elapsed and RSS
changes stay separate.

## When does a protected application need an exact cache entry?

A worker starts with a direct lookup. After too much work on collisions
it consults a second, exact directory on a miss. In the
[revised evaluator](../../src/check/environment/kernel/dag.rs) the first
protected application in a bucket gets one chance to use only the
direct table. The worker sets a bit before descending and publishes
a value only after success. A collision or interruption leaves the bit
set. Subsequent misses use the exact table. A bit never proves equality.

The optional bitmap uses 32 KiB per graph. It holds one bit for each
of the 262,144 possible direct slots, even while the table is small.
It stays with the graph when ownership changes and cannot grow.
When either budget is short, the existing exact lookup still works.

| One counter run per build | Exact probes before | After | Extra source misses | Extra replays |
| --- | ---: | ---: | ---: | ---: |
| Std | 1,915,329 | 1,057,024 | +21,051 | +0 |
| CSLib | 4,305,856 | 2,160,803 | +58,836 | +0 |
| Mathlib | 21,685,772 | 12,916,963 | +22,964 | +0 |
| Arena Euler | 9,019,556 | 7,315,380 | +147,805 | +0 |

[Counter builds](evidence/guarded-counts.csv) reproduced the release
work charges and managed peaks for these four inputs. Euler had the
smallest reduction in probes and the most additional source misses.
Its managed peak fell 71.88 MiB while Mathlib's rose 24.81 MiB.
CSLib saved 27.15 MiB and Std saved 48.18 MiB. Across all exports,
seven managed peaks fell and 36 rose. Work charges increased on 11. These are per-export
managed capacities. They cannot be summed to obtain suite RSS.

## Which intermediate reductions should a worker remember?

In four [native O2 Std blocks](evidence/guarded-pilots.csv), recording
the first successor saved 51.72 ± 0.24 million instructions. Remembering
the last uncached head saved 76.60 ± 0.16 million. The checker already holds it at the
end of the [reduction loop](../../src/check/environment/kernel/dag/reduce.rs).
When the loop meets an existing answer, the last new head inherits
that answer. At a terminal head the result can be the head itself.
Interrupted walks publish neither result. Existing delta links and
compiled programs retain their slots.

We also tested a [domain match](evidence/expect-counts.csv) when a
template application missed its source cache. The checker resolved
the operands and compared their exact head and ordered IDs against
the next verified argument type. An exact match avoided interning.
Original arguments still required verification. The released build
keeps the existing compiled match and omits this extension.

| Single diagnostic run | Calls tried | Exact matches | All context lookups |
| --- | ---: | ---: | ---: |
| Std | 107,847 | 77,993 | 37,717,445 |
| Cedar | 118,891 | 86,664 | 57,044,986 |
| Reachability | 2,013 | 1,486 | 1,364,057 |
| CSLib | 2,124,315 | 1,646,566 | 187,043,175 |

On Std 72.32% of the calls matched. The number of matches was only
0.21% of all context lookups. On CSLib those figures were 77.51% and
0.88%. These ratios quantify reach. They do not isolate the cost of
the new branch or changes in generated code. Every diagnostic reproduced
the corresponding release work charge and managed peak.

## How much can the reader and scheduler skip?

The [reader](../../src/decode/primitive_decode/stream.rs) can pass a
complete name component directly to the name store while its bytes
are resident. It requires a terminating newline, spare record capacity,
the next dense identifier and an earlier prefix. Both paths share
[one parser](../../src/decode/primitive_decode/typed/fast.rs). Escaped
strings, partial lines and sparse identifiers retain the full decoder.
In 974 additional checks, the three releases agreed on the complete
response apart from the build and specification identifiers.
The cases included every split of two records at the 64 KiB read
boundary, UTF-8 errors, truncated lines and invalid prefixes.

The [scheduler](../../src/check/environment/frozen.rs) experiment
only inspects body heads for jobs alone in a namespace bucket.
An earlier job with exactly the requested name can lend its scheduling
key to its consumer. Each job can walk at most the number of new
expression rows plus one. The index reuses the existing histogram.
Large inputs that already require the range plan keep it.

Only eight exports changed work or managed capacity with the scheduler.
Five used less charged work. Three used more, including both Magma
string tests. Std and Cedar used 20.29 and 18.97 MiB more managed
capacity, while Con-Leche saved 42.67 MiB. Mathlib, CSLib and
Arena Euler retained the same charges and managed peaks.

<details>
<summary>Which proof families gained or lost?</summary>

The [cache](evidence/guarded-exports.csv),
[reduction](evidence/expect-exports.csv) and
[reader and scheduler](evidence/names-exports.csv) comparisons show
changes in **millions of user instructions**. The cache, reduction and reader columns compare B with A.
The scheduler column compares C with B.

| Input | Cache | Reduction | Reader | Scheduler |
| --- | ---: | ---: | ---: | ---: |
| Mathlib | −1034.953 ± 2.335 | −345.608 ± 4.633 | −1806.283 ± 4.455 | +2.041 ± 3.310 |
| CSLib | −201.749 ± 1.600 | −162.987 ± 1.358 | −1007.755 ± 0.688 | +0.406 ± 0.091 |
| Arena Euler | +147.794 ± 0.074 | −68.630 ± 0.300 | −278.053 ± 0.250 | +1.272 ± 0.306 |
| Cedar | −111.919 ± 0.576 | −58.160 ± 0.286 | −450.188 ± 0.459 | −95.471 ± 0.484 |
| Std | −76.867 ± 0.120 | −50.745 ± 0.338 | −250.693 ± 0.309 | −111.587 ± 0.170 |
| Reachability | −2.416 ± 0.058 | −2.861 ± 0.053 | −13.381 ± 0.050 | −19.265 ± 0.089 |
| Magma string pair | −0.396 ± 0.024 | −7.110 ± 0.010 | −8.706 ± 0.012 | +52.808 ± 0.029 |
| Magma string | −0.490 ± 0.045 | −6.969 ± 0.066 | −8.726 ± 0.034 | +32.433 ± 0.073 |
| GF3 | +0.000 ± 0.040 | +0.002 ± 0.006 | −1.211 ± 0.771 | +0.010 ± 0.028 |
| Applied projection | −0.001 ± 0.001 | +0.001 ± 0.002 | −0.148 ± 0.002 | −0.000 ± 0.002 |
| Invalid projection | −0.001 ± 0.009 | +0.012 ± 0.002 | −0.150 ± 0.003 | +0.001 ± 0.006 |
| Invalid argument | +0.001 ± 0.006 | +0.011 ± 0.005 | −0.149 ± 0.004 | +0.001 ± 0.003 |

</details>

<details>
<summary>What did the parser and evaluator controls show?</summary>

The [release parser comparison](evidence/guarded-parser.csv) held all
other code fixed. Arm A used the current parser with the deferred
directory. B reused vectors from digit validation for conversion.
Each pair read identical bytes with 1,048,576 generated records after
the seed. The span gives the interval between bound-variable records.
Across eight pairs B added 11.9879 ± 0.0008 user instructions per
application on uninterrupted runs, 11.9217 ± 0.0008 with every twelfth
record replaced, and 9.7669 ± 0.0020 on alternating records.

[Native O2 pilots](evidence/guarded-pilots.csv) used four balanced
blocks per comparison with the same unmodified reference. On Std,
appending private binding frames in one reservation saved
82.30 ± 0.13 million instructions and raised managed peak by 8.26 MiB.
Interning each frame once saved 31.92 ± 0.14 million and cost 13.53 MiB.
A compact name index saved 10.79 ± 0.10 million and 8 MiB. The
parser saved 1.02 ± 0.17 million instructions here. Its direction
reversed in the PGO build. These screens select experiments for
the full suite. They cannot be added to the release results.

</details>

<details>
<summary>Can the scheduler use a proof's dependencies without splitting families?</summary>

In a [single native O2 binary on Std](evidence/guarded-pairs.csv),
19,734 of 91,157 jobs were alone in a namespace bucket. For those jobs
we followed the body through lambdas, lets and function positions.
The walk visited 150,958 rows. Each job could inspect at most one
more row than the number of newly available rows. An exact name match
with an earlier job could change the scheduling key. The checking
frontier and the order within each worker stayed fixed.

| Policy vs original | Jobs regrouped | Instructions (M) | Elapsed (s) | Managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Discover disjoint pairs | 0 | +17.53 ± 0.12 | −0.016 ± 0.191 | 0 |
| Group disjoint pairs | 1,776 | −9.90 ± 0.13 | +0.032 ± 0.153 | −0.91 |
| Follow producer chains | 8,506 | −135.77 ± 0.12 | +0.088 ± 0.435 | +21.21 |

Changes are paired over four balanced blocks. Managed peaks were
identical within each variant. The discovery control uses the same
eligibility rule as the disjoint pairs. Following chains also allows
multiple consumers per producer. A shared key encourages locality,
but a heavy group may still span several lanes.

</details>

<details>
<summary>Where did the suite lack runnable work?</summary>

These are individual Proofiler traces of fresh checks, excluded from
timings. Mathlib finished last in each trace. Reader and worker times
count CPU service. Ready time measures how long the reader could run
but lacked a CPU. The launch column uses time from the suite start.
All times are seconds.

| Trace | Launch | Reader CPU | Reader ready | Worker CPU range | Busiest above mean | Shortfall before launch | Total shortfall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Cache](evidence/guarded-trace.csv) | 34.47 | 28.14 | 6.32 | 29.13–30.99 | 0.74 | 20.49 | 26.42 |
| [Reduction](evidence/expect-trace.csv) | 46.47 | 33.36 | 13.11 | 31.50–33.44 | 0.86 | 18.48 | 30.40 |
| [Reader and scheduler](evidence/names-trace.csv) | 40.81 | 30.89 | 9.92 | 29.62–31.29 | 0.64 | 23.67 | 35.27–35.28 |

Shortfall sums the unused CPU-seconds when fewer than eight checker
threads were running or ready. We swept the complete interval, including
the edges before the first and after the last thread event. The bounds
allow for unobserved thread exits. Other workloads varied between traces.

| Trace | CPU-seconds by physical core, both threads | Worker load misses in `eval_new` | Details |
| --- | --- | ---: | --- |
| Cache | 135.6, 134.0, 133.8, 136.7 | [1,933 / 4,583](evidence/guarded-pebs.csv) | [Instructions](evidence/guarded-instructions.csv) · [Finish order](evidence/guarded-finish.csv) |
| Reduction | 149.7, 139.7, 148.0, 157.6 | [2,088 / 4,946](evidence/expect-pebs.csv) | [Instructions](evidence/expect-instructions.csv) · [Finish order](evidence/expect-finish.csv) |
| Reader and scheduler | 135.9, 146.4, 136.3, 142.2 | [1,937 / 4,569](evidence/names-pebs.csv) | [Instructions](evidence/names-instructions.csv) · [Finish order](evidence/names-finish.csv) |

The last-level cache miss counts are samples from Mathlib workers,
including callees inlined into the source evaluator. They identify
sites for investigation. They do not assign elapsed time to a site.

</details>

## Earlier binder and universe measurements

**All 278 fresh Arena checks took 83.25 ± 5.23 seconds on eight logical Intel CPUs.**
Compared with `b88713c`, the checker saved **3.6644 ± 0.0017 billion user instructions**
(0.3826 ± 0.0002%). The paired elapsed change was +1.16 ± 10.16 seconds.
The effects on wall time and peak RSS remain uncertain.

### Distance before changing the source cache

At this processing rate, 80 CPU-seconds would cover
134.17 ± 1.11 billion user instructions. The suite used
953.9939 ± 0.0025 billion. At full utilization the required reduction
would be 85.94 ± 0.12% if the processing rate stayed the same.
Precomputation must be independent of the checked libraries.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 957.6583 ± 0.0011 | 953.9939 ± 0.0025 | −3.6644 ± 0.0017 |
| Elapsed (s) | 82.10 ± 5.78 | 83.25 ± 5.23 | +1.16 ± 10.16 |
| Child CPU (s) | 569.98 ± 19.10 | 568.81 ± 4.70 | −1.16 ± 14.87 |
| User cycles (billions) | 1156.59 ± 20.24 | 1157.85 ± 8.32 | +1.26 ± 14.16 |
| Peak RSS (GiB) | 5.760 ± 0.439 | 5.931 ± 0.338 | +0.171 ± 0.607 |
| Median RSS (GiB) | 3.692 ± 0.039 | 3.640 ± 0.072 | −0.053 ± 0.110 |
| Mathlib instructions (billions) | 469.2038 ± 0.0011 | 467.1036 ± 0.0022 | −2.1002 ± 0.0019 |
| Other host work (CPU-s) | 64.1 ± 32.0 | 79.9 ± 54.4 | +15.8 ± 80.5 |

## What did all four changes save?

The previous [reader and evaluator experiment](evidence/residual-blocks.csv)
ended with the same binary that began the [next comparison](evidence/nested-blocks.csv).
From `dddace9` through `5b4eab4`, the two paired savings add to
**9.181 ± 0.008 billion instructions** across Arena and
**5.272 ± 0.007 billion** on Mathlib. For each total, adding both
97.5% Student half-widths gives a conservative 95% interval without
assuming independent batches. Timing results stay separate because
host activity varied between batches.

## What can a reader or a signature checker reuse?

A reader with space left in its operand array can admit a distant
binder body in the current run. It records the array position for each
new block before the first write. When the array fills, the scalar
reader resumes at the unconsumed record. This preserved work charges
and managed peak capacity across all 278 exports.

A checked [signature](../../src/check/environment/kernel/dag/typing.rs)
may use exactly the universe parameters it declares. For three or four
parameters the names already live in the committed declaration.
Comparing every name in order allows the evaluator to skip the
identity substitution. The constant keeps the actual levels for
unfolding and conversion. Across the suite this changed work charges
on 50 exports. All 50 changes were reductions. Managed
peak capacity fell on 6 exports and rose on 5.

The [Intel runs](evidence/nested-blocks.csv) compared A (`b88713c`),
B (A plus `c70d8db`) and C (B plus `5b4eab4`). Each row
compares the indicated builds. The [standalone Std checks](evidence/nested-std.csv)
and the full suite ran ABC, BCA, CAB. All builds used native O3,
synthetic PGO, fat LTO, tuned mimalloc and automatic workers.
± gives 95% Student intervals for three runs or paired changes.
Counts are millions (M) and billions (B) of user instructions.

| Change | Std (M) | Mathlib (B) | All 278 (B) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| B vs A · Keep distant binder operands | −75.34 ± 0.04 | −0.4322 ± 0.0022 | −1.1457 ± 0.0022 | +0.02 ± 16.07 | +0.019 ± 1.117 |
| C vs B · Skip identity universes | −33.43 ± 0.23 | −1.6679 ± 0.0022 | −2.5186 ± 0.0023 | +1.14 ± 7.72 | +0.152 ± 0.967 |
| C vs A | −108.78 ± 0.22 | −2.1002 ± 0.0019 | −3.6644 ± 0.0017 | +1.16 ± 10.16 | +0.171 ± 0.607 |

All nine suite runs returned 162 accepts and 116 rejects on the pinned
3.1 exports. All three binaries agreed on 2,150 generated controls
and 480 additional binder cases. The latter exercised all 16 block
offsets with up to 257 distant bodies. They covered 160 accepts,
160 incorrectly typed terms and 160 forward references. The reports
matched down to the resource charges.

<details>
<summary>Where did the instruction count change?</summary>

[Per-export counts](evidence/nested-exports.csv) give these paired
changes in millions of instructions. At six billion instructions per
virtual second, Mathlib changed by
−0.3500 ± 0.0003 seconds for the selected build.

| Input | B vs A | C vs B | C vs A |
| --- | ---: | ---: | ---: |
| Mathlib | −432.244 ± 2.236 | −1667.908 ± 2.179 | −2100.151 ± 1.896 |
| CSLib | −242.001 ± 0.520 | −583.494 ± 0.699 | −825.495 ± 0.823 |
| Arena Euler | −70.790 ± 0.346 | −169.678 ± 0.463 | −240.468 ± 0.117 |
| Cedar | −169.315 ± 0.336 | −28.785 ± 0.261 | −198.100 ± 0.282 |
| Std | −75.119 ± 0.432 | −33.490 ± 0.299 | −108.609 ± 0.227 |
| Reachability | −3.930 ± 0.042 | −0.248 ± 0.003 | −4.178 ± 0.041 |
| GF3 | −0.103 ± 0.869 | −0.208 ± 0.847 | −0.311 ± 0.078 |
| Projection | −0.046 ± 0.002 | −0.015 ± 0.006 | −0.061 ± 0.005 |
| Bad argument | −0.047 ± 0.015 | −0.016 ± 0.014 | −0.063 ± 0.016 |
| Bad projection | −0.047 ± 0.002 | −0.016 ± 0.012 | −0.062 ± 0.010 |

</details>

<details>
<summary>Did the workers finish together?</summary>

In one [Proofiler trace](evidence/nested-trace.csv) of the optimized
build of `5b4eab4`, Mathlib launched its team at 45.90 seconds. Before
launch the reader ran for 31.87 seconds and spent 14.03 seconds ready
to run. Worker CPU time ranged from 31.00 to 33.55 seconds. The
busiest worker used 1.23 seconds more than the mean.
[Mathlib finished last](evidence/nested-finish.csv).

The four physical cores delivered 140.89, 143.97, 135.86 and 161.91
CPU-seconds across their hardware threads. The suite lacked runnable
work for 27.94 CPU-seconds, including 13.7 before Mathlib launched
its team. A further 153.06 CPU-seconds of capacity coincided with
checker threads ready to run. Other processes consumed 170.15
CPU-seconds during this 95.45-second capture. We excluded the trace
from the timing and instruction comparisons above.

Of 4,900 [last-level load miss samples](evidence/nested-pebs.csv)
in Mathlib workers, 2,010 landed in `eval_new` or its inlined callees.
The [sampled instructions](evidence/nested-instructions.csv) identify
where to investigate memory access. They cannot predict savings from
changing the evaluator.

</details>

## Earlier reader and signature measurements

**All 278 fresh Arena checks took 80.40 ± 8.23 seconds on eight logical Intel CPUs.**
The checker saved **5.5167 ± 0.0035 billion user instructions**
(0.5728 ± 0.0004%). The paired elapsed change was +1.63 ± 11.50 seconds.
The effects on wall time and peak RSS remain uncertain.

### Intel measurements before the binder and universe changes

At this processing rate, 80 CPU-seconds would cover
135.69 ± 4.61 billion user instructions. The suite used
957.6582 ± 0.0056 billion. At full utilization the required reduction
would be 85.83 ± 0.48% if the processing rate stayed the same.
Precomputation must be independent of the checked libraries.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 963.1749 ± 0.0040 | 957.6582 ± 0.0056 | −5.5167 ± 0.0035 |
| Elapsed (s) | 78.77 ± 8.95 | 80.40 ± 8.23 | +1.63 ± 11.50 |
| Child CPU (s) | 561.86 ± 17.09 | 564.70 ± 19.05 | +2.84 ± 18.89 |
| User cycles (billions) | 1152.56 ± 16.91 | 1152.52 ± 21.37 | −0.04 ± 23.12 |
| Peak RSS (GiB) | 5.725 ± 0.798 | 5.822 ± 0.845 | +0.097 ± 0.304 |
| Median RSS (GiB) | 3.696 ± 0.131 | 3.635 ± 0.096 | −0.061 ± 0.216 |
| Mathlib instructions (billions) | 472.3753 ± 0.0037 | 469.2039 ± 0.0051 | −3.1714 ± 0.0027 |
| Other host work (CPU-s) | 44.2 ± 63.3 | 56.6 ± 57.1 | +12.4 ± 82.0 |

## Which parts of checking got cheaper?

Three [rotations](evidence/residual-blocks.csv) ran ABC, BCA and CAB.
A was `dddace9`. B added the evaluator change in `bc575c1`.
C added the application reader in `b88713c`. The second row compares
C to B. The [standalone Std runs](evidence/residual-std.csv)
used the same orders. ± gives 95% Student intervals across blocks
or paired differences for these binaries. Intel was shared.

| Change | Std (M) | Mathlib (B) | All 278 (B) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| B · Reuse compiled domains | −45.62 ± 0.21 | +0.0970 ± 0.0011 | −0.0836 ± 0.0013 | +0.03 ± 11.86 | −0.171 ± 1.098 |
| C · Read applications | −184.26 ± 0.35 | −3.2683 ± 0.0023 | −5.4331 ± 0.0048 | +1.60 ± 6.12 | +0.269 ± 1.272 |
| Combined | −229.88 ± 0.14 | −3.1714 ± 0.0027 | −5.5167 ± 0.0035 | +1.63 ± 11.50 | +0.097 ± 0.304 |

Counts are millions (M) or billions (B) of user instructions.
At six billion instructions per virtual second, the Mathlib
change from A to C was −0.5286 ± 0.0004
seconds. Elapsed time includes every check through the last process exit.

All builds used native O3, synthetic PGO, fat LTO, tuned mimalloc
and automatic proof teams. All nine runs of the pinned 3.1 exports
reproduced 162 accepts and 116 rejects. The binaries agreed on
2,150 existing generated checks and 164 additional signature cases
with 33 accepts and 131 rejects. A separate diagnostic confirmed
that 83 of the rejected cases exercised the new evaluation path.

Each build reproduced its resource charges exactly. The evaluator
reduced managed peak capacity on 7 exports and increased it
on 4. It increased work charges on 27 exports and left the rest unchanged.
The reader preserved both charges for all 278 exports.

<details>
<summary>How did the changes vary by proof?</summary>

The [per-export measurements](evidence/residual-exports.csv)
give paired changes in millions of user instructions.

| Proof | Evaluator | Reader | Combined |
| --- | ---: | ---: | ---: |
| Mathlib | +96.988 ± 1.102 | −3268.341 ± 2.349 | −3171.353 ± 2.661 |
| CSLib | −78.329 ± 1.629 | −793.424 ± 2.434 | −871.754 ± 0.818 |
| Arena Euler | +73.198 ± 0.140 | −559.175 ± 0.430 | −485.978 ± 0.369 |
| Std | −45.749 ± 0.131 | −184.219 ± 0.364 | −229.967 ± 0.365 |
| Cedar | −42.724 ± 0.158 | −261.890 ± 0.303 | −304.615 ± 0.150 |
| Reachability | +0.737 ± 0.054 | −6.005 ± 0.054 | −5.268 ± 0.075 |
| GF3 | −0.201 ± 0.862 | −0.174 ± 0.041 | −0.374 ± 0.829 |
| Applied projection | +0.003 ± 0.003 | −0.020 ± 0.004 | −0.018 ± 0.003 |
| Bad argument | +0.001 ± 0.003 | −0.016 ± 0.012 | −0.015 ± 0.009 |
| Bad projection | −0.001 ± 0.008 | −0.017 ± 0.003 | −0.019 ± 0.009 |

</details>

### How can the checker use part of a compiled signature?

A call can have simple argument types even when its result contains
a let binding or a long application. Previously, failure to encode
the last piece discarded every compiled argument check. The
[signature compiler](../../src/check/environment/kernel/dag/program.rs)
can now keep the complete domains and evaluate the original result
in the existing graph. The last four words identify the final
argument, the operation, the result expression and its universe instance.

This works within the existing 32-word limit. A call with 29 arguments
can fit 28 single-word domains and the four result words. One more
domain sends that call to the general path. The [boundary tests](../../src/check/environment/kernel/dag/program/tests.rs)
also interrupt compilation, reuse a graph with different arguments
and check a bad argument after conversion has already computed a result.

In a separate Std diagnostic the new path handled 113,411 verification
calls and 1,149 conversion-only queries. Reading the program, crossing
domain boundaries, capturing bindings and testing flat matches cost
4,383,260 work units. Other charges fell by 1,729,653 units in total.
The net increase of 2,653,607 work units matters for inputs close
to their resource limit.

### How can the reader avoid computing three widths?

The [AVX2 parser](../../src/decode/primitive_decode/typed/fast.rs)
finds commas and the newline. For short records, three bits of each
delimiter position are enough to distinguish all 512 layouts. The
table builder inverts that mapping once. A lookup selects a candidate.
The reader still validates the prefix, every digit, every delimiter and
the newline before consuming the row.

A nine-digit row ID puts the newline 16 bytes beyond the second comma.
This identifies 81 more layouts without enlarging the short table.
Each pattern occupies two cache lines. The longest record needs a
separate check of its final newline. Other inputs keep the scalar parser.
The [expression store](../../src/syntax/expressions.rs) borrows both
child rows across the depth test and lets the wide case construct
a row before appending it.

[Six rotations](evidence/residual-shapes.csv) compared the extracted
parsers in one optimized binary. Each run parsed 1,048,576 synthetic
records with identical checksums across variants. The final parser
saved 12.0001 ± 0.0003 user instructions per row on the 512 short
layouts, 143.8751 ± 0.0003 with a nine-digit ID and short operands,
178.2872 ± 0.0006 with one adjacent operand, and 211.0003 ± 0.0002
with all three fields nine digits wide. These intervals describe repeat
runs of that binary. The width mix in each library determines the gain.

A separate scalar comparison covered all 1,000 combinations of one
through ten digits, each truncation through 80 padding bytes, and
each byte replacement inside the line and two subsequent positions.
The release source matched across 12,286,500 checks including repeats.

<details>
<summary>Which alternatives went through the first screen?</summary>

[Standalone trials on Std](evidence/residual-pilots.csv) compared each
variant with the same native O2 reference. The two-arm and four-arm
screens used four blocks. The three-arm screens used three rotations.
These are paired changes in millions of user instructions with 95%
Student intervals. Selection on Std limits what these estimates can
tell us about other libraries.

* Keeping the domains when the result failed to compile saved
  70.39 ± 0.13. Extending recovery to a failure inside the domains
  changed the total by +0.06 ± 0.21. The shorter three-word encoding
  saved 67.08 ± 0.11.
* Borrowing the child rows saved 40.56 ± 0.29. Reloading them on
  the uncommon path saved 19.92 ± 0.22.
* A 12-byte context entry recovered the universe instance from
  the bucket and the remaining key. It saved 8 MiB of managed
  capacity but added 511.01 ± 0.23. The same eligibility check
  with a 16-byte entry added 25.35 ± 0.21. Skipping both the
  lookup and publication of adjacent applications added 305.32 ± 0.07.
  Suppressing just the write added 144.56 ± 0.10.
* Tracking the first visit to a bucket before consulting the
  full source table saved 49.08 MiB of managed capacity in every
  block. Publishing that result into the direct table saved
  58.79 ± 0.11 million instructions relative to the reference.
  Omitting publication added 286.09 ± 0.32 million. These are
  separate cache experiments outside the combined release.
  In four follow-up pairs with publication, Cedar saved 65.26 ± 0.22
  million instructions and used 4.58 MiB more managed capacity.
  Reachability saved 0.57 ± 0.04 million and used 3.05 MiB less.
* Recognizing identity substitution for longer lists of committed
  universe parameters saved 36.82 ± 0.12 in signatures. Applying
  identity substitution when unfolding definitions added 24.90 ± 0.12.

In the separate parser table, A is the old parser and B extends it
to nine-digit fields. C indexes by delimiter positions and D fits
each C entry in two cache lines. E extends D to nine-digit fields.
F uses a single sum to index the short entries and is the parser in
the combined release. In the Std screen F saved 115.56 ± 0.16
million instructions and E saved 75.17 ± 0.27 million.

</details>

<details>
<summary>Did the workers finish together?</summary>

In one [Proofiler trace](evidence/residual-trace.csv) of the optimized
combined build, Mathlib launched its team at 39.66 seconds. Before
launch the reader ran for 30.48 seconds and spent 9.17 seconds ready
to run. Worker CPU time ranged from 29.84 to 32.44 seconds. The
busiest worker used 1.62 seconds more than the mean.
[Mathlib finished last](evidence/residual-finish.csv).

The four physical cores delivered 132.90, 142.98, 142.23 and 143.55
CPU-seconds across their hardware threads. The suite lacked runnable
work for 29.43 CPU-seconds. About 20.6 of those CPU-seconds came
before Mathlib launched its team. A further 50.18 CPU-seconds of
available capacity coincided with checker threads ready to run.
One incomplete thread exit leaves at most 0.59 ms of unobserved
CPU time in this trace.

Of 4,753 [last-level load miss samples](evidence/residual-pebs.csv)
in Mathlib workers, 1,948 landed in `eval_new` or its inlined callees.
The [sampled instructions](evidence/residual-instructions.csv) identify
where to investigate memory access. They cannot predict savings from
changing the evaluator.

</details>

<details>
<summary>Did fewer fallbacks make a large natural number cheaper?</summary>

A diagnostic on the starting evaluator recorded the last stop in each
graph attempt and the subsequent replay. All 5,271 replays succeeded.
The large natural number guard was the last stop in 3,308. On Cedar,
168 of 697 such checks included normalization of `Nat.brecOn.go`.
Those checks accounted for 65.3 million of 81.0 million graph and
replay steps in that group. In 147 cases the recursion limit was
one million. That argument alone tells us little about the number
of recursive results needed.

We tested a projection that could take one large step if it immediately
exposed the requested field in a constructor carrying the recursive
result as its last operand. Repeated projections could each trigger a
step. On Std two declarations took 65,474 and 65,410 additional large
steps. A second policy allowed only one such step per graph attempt.

| Input | Policy | Fewer replays | Change in charged work (millions) | Change in managed peak (MiB) |
| --- | --- | ---: | ---: | ---: |
| Std | Per projection | 69 | +987.5 | +1465.9 |
| Std | Once per attempt | 42 | +5.5 | +22.6 |
| Cedar | Per projection | 121 | +965.9 | +1161.4 |
| Cedar | Once per attempt | 93 | −23.7 | −50.3 |
| CSLib | Per projection | 270 | +1101.6 | +1257.7 |
| CSLib | Once per attempt | 236 | +7.2 | +3.8 |

[Each row](evidence/residual-recursion.csv) compares a single diagnostic
check against the same control. Results can outlive an attempt, so
changes in the number of replays also include later checks. For example,
the first policy avoided 271 CSLib replays and introduced one. Both
policies matched the public verdicts. We kept the existing cutoff.
These are accounting measurements. They give no timing interval.

</details>

## Earlier signature measurements

**All 278 fresh Arena checks took 79.27 ± 11.41 seconds on eight logical Intel CPUs.**
From `7af2c9f` to `dddace9`, the SIMD reader, cache promotion and signature
prefix together saved **7.917 billion user instructions** (95% interval
7.908–7.926 billion, or 0.8143–0.8162%). The timing and peak RSS changes
remain uncertain.

The table below isolates the signature change from `541f507` to `dddace9`.
It saved 1.2299 ± 0.0067 billion instructions. The paired change in elapsed
time was −0.38 ± 12.94 seconds.

### Intel measurements before the mixed signature and reader changes

At this processing rate, 80 CPU-seconds would cover
135.03 ± 8.76 billion user instructions. The suite used
963.1736 ± 0.0040 billion. At full utilization the required reduction
would be 85.98 ± 0.91% if the processing rate stayed the same.
Precomputation must be independent of the checked libraries.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 964.4035 ± 0.0038 | 963.1736 ± 0.0040 | −1.2299 ± 0.0067 |
| Elapsed (s) | 79.65 ± 7.43 | 79.27 ± 11.41 | −0.38 ± 12.94 |
| Child CPU (s) | 561.90 ± 14.12 | 570.90 ± 37.17 | +9.01 ± 48.99 |
| User cycles (billions) | 1152.19 ± 23.49 | 1149.76 ± 24.02 | −2.43 ± 8.22 |
| Peak RSS (GiB) | 5.897 ± 0.680 | 5.585 ± 0.892 | −0.312 ± 1.539 |
| Median RSS (GiB) | 3.656 ± 0.143 | 3.596 ± 0.112 | −0.060 ± 0.224 |
| Mathlib instructions (billions) | 472.8713 ± 0.0034 | 472.3744 ± 0.0039 | −0.4969 ± 0.0064 |
| Other host work (CPU-s) | 53.6 ± 72.8 | 40.1 ± 59.2 | −13.5 ± 56.2 |

## What if a function takes more arguments than its signature shows?

For `f : (A : Prop) → A`, the call `f (P → Q) x` supplies two
arguments. Only the first binder appears literally in the signature.
After checking `P → Q` against `Prop`, the [compiled prefix](../../src/check/environment/kernel/dag/program.rs)
returns `P → Q`. The [ordinary argument loop](../../src/check/environment/kernel/dag/typing.rs)
then checks `x` against `P`. The caller’s expectation concerns the
final result `Q`. Applying it to the intermediate result would be wrong.

The [regression test](../../src/check/environment/kernel/dag/program/tests.rs)
changes the input and output types between calls, reuses the graph
and gives the last argument a wrong type. Even after a conversion
query obtained the provisional result, verification must still
reject that argument.

[Three blocks](evidence/arity-blocks.csv) ran ABC, BCA and CAB.
Each build used native O3, independent synthetic PGO, fat LTO,
tuned mimalloc and automatic teams. Each run checked all 278 pinned
3.1 exports from scratch and matched 162 accepts and 116 rejects.
The binaries also agreed on 2,150 generated controls. ± gives 95%
Student intervals across blocks or paired changes for these builds.
[Standalone Std](evidence/arity-std.csv) used the same rotations.

Both experiments started at `541f507` (A). B is `dddace9`.
C compiled a signature for a call with too few arguments and tried to
extend the program once a longer call appeared. The [Std pilots](evidence/grammar-pilots.csv)
favored both variants. Under the release settings C used more
instructions on Std and across Arena. We kept B.

| Change from A | Std (M) | Mathlib (B) | All 278 (B) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| B · Check the remaining arguments | −66.55 ± 0.26 | −0.4969 ± 0.0064 | −1.2299 ± 0.0067 | −0.38 ± 12.94 | −0.312 ± 1.539 |
| C · Compile partial calls | +2.07 ± 0.09 | +0.0645 ± 0.0019 | +0.1989 ± 0.0015 | −2.70 ± 7.15 | −0.366 ± 0.752 |

Std counts millions of user instructions. Mathlib and the full
suite count billions.
Mathlib finished last every time. Its clock at six billion instructions
per second changed by −0.0828 ± 0.0011 virtual seconds with B.

<details>
<summary>How did the results vary across inputs and runs?</summary>

The [per-export counts](evidence/arity-exports.csv) give these
paired changes from A in millions of user instructions.

| Export | B | C |
| --- | ---: | ---: |
| Mathlib | −496.871 ± 6.373 | +64.493 ± 1.864 |
| CSLib | −213.186 ± 1.045 | +44.163 ± 1.067 |
| Arena Euler | −171.740 ± 0.591 | +59.423 ± 0.670 |
| Cedar | −144.836 ± 0.452 | +6.743 ± 0.397 |
| Reachability | −2.731 ± 0.003 | +0.384 ± 0.055 |
| GF3 | −0.130 ± 0.014 | +0.026 ± 0.055 |
| Applied projection | −0.018 ± 0.011 | −0.002 ± 0.006 |
| Bad argument | −0.019 ± 0.013 | −0.002 ± 0.006 |
| Bad projection | −0.020 ± 0.020 | −0.006 ± 0.009 |
| Unfold once | −1.065 ± 0.001 | −0.379 ± 0.008 |
| Unfold once, invalid | −1.058 ± 0.015 | +8.025 ± 0.021 |
| Conditional, invalid | −9.127 ± 0.002 | −8.484 ± 0.007 |
| Unroll versus evaluate | +0.007 ± 0.003 | +0.012 ± 0.004 |

For B the managed peak fell on eight exports and rose on five. Changes
included −14.30 MiB on CSLib, −7.03 MiB on Cedar and
+0.83 MiB on Mathlib. Work charges increased on eight exports and
decreased on 30. Each build reproduced its own accounting exactly.

The combined figure at the top compares two separate series, with
three runs at each endpoint. We used A in the [reader and cache
experiment](evidence/grammar-blocks.csv) and B in the [signature
experiment](evidence/arity-blocks.csv). The intermediate build was
identical in both. We took the extremes of the difference and ratio
over two 97.5% Student intervals for the means. Bonferroni gives at
least 95% joint coverage under the Student assumptions. This estimate
excludes variation between builds and systematic changes in host load.

Intel was shared. An archive scan overlapped the first run of A.
Keeping that run preserves the rotation. As a sensitivity check,
using only the last two blocks gives −1.2289 ± 0.0260 billion instructions
and +0.67 ± 62.08 seconds for B relative to A.

</details>

<details>
<summary>Did the workers finish together?</summary>

In one [Proofiler trace](evidence/arity-trace.csv) of the optimized
signature prefix build, Mathlib launched its team at 38.58 seconds. Before
launch the reader ran for 30.14 seconds and spent 8.44 seconds ready
to run. Worker CPU time ranged from 29.23 to 31.29 seconds. The
busiest worker used 1.04 seconds more than the mean.
[Mathlib finished last](evidence/arity-finish.csv).

The four physical cores delivered 135.67, 136.50, 135.98 and 137.82
CPU-seconds across their hardware threads. The suite lacked runnable
work for 28.35 CPU-seconds. About 22.3 of those CPU-seconds
came before Mathlib launched its team. These figures are from
one complete recording. We discarded a previous recording when a
process changed CPUs without a recorded switch. Neither trace
contributes to the benchmark averages.

Of 4,606 [last-level load miss samples](evidence/arity-pebs.csv)
in Mathlib workers, 1,981 landed in `eval_new` or its inlined callees.
Across the suite, the [sampled instructions](evidence/arity-instructions.csv)
again include the 16-byte context probe. The branch after the key
comparison had 411 samples and a comparison in the other version
of `eval_new` had 260. The vector comparison in `flat_call` had
272 samples. These counts locate memory accesses. They do not
measure the time saved by removing a lookup.

</details>

## What did the reader and cache changes save?

**All 278 fresh Arena checks took 78.69 ± 16.22 seconds on eight logical Intel CPUs.**
The checker saved **6.6868 ± 0.0064 billion user instructions**
(0.6886 ± 0.0007%). The paired change in elapsed time was +0.75 ± 5.33 seconds.
The effects on wall time and peak RSS remain uncertain.

### Intel measurements before the signature prefix change

At this processing rate, 80 CPU-seconds would cover
137.01 ± 9.89 billion user instructions. The suite used
964.4037 ± 0.0052 billion. At full utilization the required reduction
would be 85.79 ± 1.03% if the processing rate stayed the same.
Precomputation must be independent of the checked libraries.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 971.0905 ± 0.0024 | 964.4037 ± 0.0052 | −6.6868 ± 0.0064 |
| Elapsed (s) | 77.93 ± 15.69 | 78.69 ± 16.22 | +0.75 ± 5.33 |
| Child CPU (s) | 557.33 ± 44.77 | 563.44 ± 40.53 | +6.11 ± 28.97 |
| User cycles (billions) | 1154.89 ± 34.35 | 1151.87 ± 36.27 | −3.03 ± 13.96 |
| Peak RSS (GiB) | 5.589 ± 0.882 | 5.684 ± 0.780 | +0.095 ± 1.649 |
| Median RSS (GiB) | 3.593 ± 0.075 | 3.583 ± 0.095 | −0.010 ± 0.150 |
| Mathlib instructions (billions) | 476.0129 ± 0.0018 | 472.8712 ± 0.0041 | −3.1417 ± 0.0055 |
| Other host work (CPU-s) | 41.1 ± 80.4 | 42.8 ± 90.9 | +1.7 ± 12.9 |

We compared `7af2c9f` (A), the AVX2 reader at `070abe2` (B)
and that reader with repeated cache hits promoted at `541f507` (C).
[Three blocks](evidence/grammar-blocks.csv) ran ABC, BCA and CAB.
Every run checked all 278 pinned 3.1 exports from scratch with automatic
teams. Each matched 162 acceptances and 116 rejections. All three
builds also agreed on 2,150 generated controls. We used native O3,
independent synthetic PGO, fat LTO and tuned mimalloc. ± gives 95%
Student intervals across blocks for the mean or paired change.
These intervals cover run variation on a shared host with fixed binaries.

## Which change saved instructions?

| Change | Std instructions (M) | Suite instructions (B) | Suite time (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Reader | −264.69 ± 0.19 | −4.3465 ± 0.0021 | −0.32 ± 9.18 | +0.435 ± 0.759 |
| Cache after reader | −57.77 ± 0.15 | −2.3403 ± 0.0079 | +1.08 ± 10.31 | −0.340 ± 1.195 |
| Both | −322.47 ± 0.22 | −6.6868 ± 0.0064 | +0.75 ± 5.33 | +0.095 ± 1.649 |

[Standalone Std](evidence/grammar-std.csv) used the same rotations.
On all 278 exports the reader preserved work and managed peaks
exactly. Promoting repeat hits lowered the managed peak on six exports.
Mathlib was the only increase, at +0.47 MiB. Work charges rose on two
exports and fell on eight. Each binary reproduced its own ledgers exactly.
The RSS samples measure simultaneous residency across the suite.

<details>
<summary>Which workloads gained or lost?</summary>

[Per-export results](evidence/grammar-exports.csv) give paired changes
in millions of user instructions. Mathlib’s clock at six billion per
second changed by −0.5236 ± 0.0009 virtual seconds on the archived input.
Mathlib finished last in all nine runs. The ten-second target covers
wall time for the full suite.

| Input | Reader (M) | Cache (M) | Combined (M) |
| --- | ---: | ---: | ---: |
| Mathlib | −1700.727 ± 0.593 | −1440.958 ± 5.977 | −3141.685 ± 5.506 |
| CSLib | −904.247 ± 0.615 | −207.955 ± 0.534 | −1112.202 ± 0.132 |
| Arena Euler | −554.027 ± 0.642 | −267.617 ± 0.503 | −821.644 ± 0.270 |
| Con Leche | −324.219 ± 0.123 | −233.888 ± 0.573 | −558.108 ± 0.452 |
| Cedar | −402.194 ± 0.213 | −95.368 ± 0.359 | −497.562 ± 0.397 |
| Std | −264.668 ± 0.238 | −57.904 ± 0.178 | −322.572 ± 0.312 |
| Reachability | −9.001 ± 0.039 | −2.065 ± 0.039 | −11.067 ± 0.076 |
| GF3 | −0.619 ± 0.874 | +0.192 ± 0.820 | −0.428 ± 0.055 |
| Applied projection | −0.054 ± 0.015 | +0.000 ± 0.015 | −0.053 ± 0.014 |
| Bad argument | −0.051 ± 0.013 | −0.003 ± 0.007 | −0.054 ± 0.008 |
| Bad projection | −0.053 ± 0.017 | −0.000 ± 0.003 | −0.053 ± 0.015 |
| Non-native log₂ | +0.037 ± 0.001 | −0.001 ± 0.005 | +0.036 ± 0.005 |
| Bad non-native log₂ | +0.035 ± 0.008 | −0.001 ± 0.010 | +0.035 ± 0.003 |

</details>

### Where did the reader save instructions?

The reader recognizes [canonical application and binder records](../../src/decode/primitive_decode/typed/fast.rs).
For applications, two overlapping AVX2 loads locate two commas and the
line feed. Their offsets select one of 512 digit-width combinations.
A pair of byte vectors gives the minimum and permitted range for
each position. A literal has range zero. A leading digit in a
multi-digit number has minimum one. Every byte through the line
feed must pass, including punctuation. The table occupies 71 KiB
of read-only storage and contains no library data.

Binders use the same multiply-add sequence to convert four fields
at once. A [batch](../../src/decode/primitive_decode/typed.rs)
can end at a binder that needs more storage. The reader commits
the valid prefix, rechecks the binder's references against that
prefix and [publishes it once](../../src/decode/primitive_decode/stream.rs)
without parsing it again. Unrecognized layouts, short buffers and
wider numbers still have a scalar path. No new worker is required.

<details>
<summary>Why stop at eight digits?</summary>

In an [isolated parser experiment](evidence/grammar-widths.csv),
each process scanned 1,048,576 synthetic records using the scalar
parser for unsupported widths. We repeated all three parsers in
three rotations. Entries show paired changes in user instructions
per record against the previous AVX2 implementation.

| Input | Eight-digit table | Nine-digit table |
| --- | ---: | ---: |
| All 512 combinations through eight digits | −18.000 ± 0.001 | +7.006 ± 0.001 |
| Nine-digit ID, shorter operands | −2.000 ± 0.002 | −172.1193 ± 0.0003 |
| Nine-digit ID, one adjacent operand | −2.000 ± 0.003 | −200.990 ± 0.002 |
| All three fields nine digits | −2.000 ± 0.002 | −231.9942 ± 0.0001 |

The nine-digit parser lost on short records and won on wide ones.
A useful follow-up is to keep the short path and handle overflow
separately. The panels deliberately change the width mix. Their
relative frequency in a particular library cannot be inferred here.

The final reader passed differential tests across all 512 application
and 4,096 binder width combinations in each binder order. A separate
comparison extracted the release source and checked all single-byte
values in each record and two following positions, plus all
truncations through 80 padding bytes. It matched scalar decoding
on 5,895,936 application, 95,327,232 universal binder and
91,116,544 lambda inputs. These checks include repeated inputs.

</details>

### Which cache entries deserve another slot?

A worker has a direct table for syntax under a particular environment
and universe substitution. After costly conflicts the worker also
uses an exact directory so that colliding expressions cannot repeatedly
rebuild a shared graph. On a hit in the exact directory, the
[checker](../../src/check/environment/kernel/dag.rs) can now fill a
direct slot without allocating. It leaves the exact entry in place.
A later direct lookup still compares the full key. An evaluated
template can never stand in for original syntax with unchecked arguments.

In a [diagnostic on the starting revision](evidence/grammar-contexts.csv),
Mathlib made 597,568,235 direct probes. Of 265,466,668 misses, 30,877,085
went to the exact directory. It returned 13,022,704 values without
another evaluation step. Of 22,410,400 successful evaluations that
repeated a previously completed key and took positive steps, only
242,623 occurred with protection active. The change targets the cost
of looking up repeated results. It cannot eliminate all the rebuilds.
The diagnostic kept a worker-local history for each graph and never
answered a checker query. Work and managed peaks matched the starting
release on Std, CSLib and Mathlib. These are counts from one pass each.

<details>
<summary>What did the competing designs cost?</summary>

[Native O2 pilots on Std](evidence/grammar-pilots.csv) used three
balanced rotations for three builds or four blocks for four builds.
Each row compares with its own control. The last column gives the
paired change in millions of user instructions with a 95% interval.

| Study | Variant | Change (M) |
| --- | --- | ---: |
| read164 | Convert binder fields together | −162.39 ± 0.15 |
| read164 | Also preserve a binder at the end of a run | −210.21 ± 0.03 |
| more166 | Validate application records with the eight-digit table | −181.80 ± 0.15 |
| ctx164 | Copy only on exact hits, allowing table growth | −54.33 ± 0.13 |
| ctx164 | Copy both new and repeated results | +3.51 ± 0.06 |
| ctx164 | Copy only new results | +22.74 ± 0.16 |
| more166 | Copy only on exact hits with available room | −52.92 ± 0.07 |
| witness165 | Place two-binding keys by their innermost value | +412.38 ± 0.10 |
| witness165 | Also match both bindings across different environments | +335.15 ± 0.08 |
| witness165 | Match any short mask with multiple bindings | +354.36 ± 0.19 |
| pi164 | Compile a partial application returning a Pi | −22.97 ± 0.18 |
| pi164 | Remember only that a call was too short | +0.27 ± 0.13 |
| more166 | Compile the literal Pi prefix of a longer call | −37.67 ± 0.09 |
| const166 | Defer epoch refresh on reduction and comparison rules | −56.18 ± 0.28 |
| const166 | Extend the shortcut to signatures and universe parameters | +1,837.25 ± 0.28 |

Comparing two bindings saved 77.23 ± 0.05 million instructions against
its placement control. The extra placement cost outweighed those
savings. The broader epoch shortcut added 73.40 MiB of managed
capacity on every run. The [universe store](../../src/check/environment/kernel/levels.rs)
uses a current epoch to recognize a shared substitution owner, so
skipping refresh can prevent sharing. The narrower version and both
partial signature designs remain candidates for release tests.

</details>

<details>
<summary>Did the workers finish together?</summary>

In one [Proofiler trace](evidence/grammar-trace.csv) of the optimized
reader and cache build, Mathlib launched its team at 36.93 seconds. Before
launch the reader ran for 29.82 seconds and spent 7.10 seconds ready
to run. Worker CPU time ranged from 30.03 to 32.11 seconds. The
busiest worker used 0.94 seconds more than the mean.
[Mathlib finished last](evidence/grammar-finish.csv).

The four physical cores delivered 136.83, 138.84, 139.88 and 138.93
CPU-seconds across their hardware threads. The suite lacked runnable
work for 31.03–31.12 CPU-seconds. About 23.1 of those CPU-seconds
came before Mathlib launched its team. The bounds account for censored
thread exits. They describe one trace.

Of 4,678 [last-level load miss samples](evidence/grammar-pebs.csv)
in Mathlib workers, 1,939 landed in `eval_new` or its inlined callees.
Across all exports the [two most sampled addresses](evidence/grammar-instructions.csv)
were in the two versions of `eval_new`. One was a branch after a
64-bit key comparison (401 samples). The other was the comparison
itself (283). Both sequences index 16-byte rows, then check the
instance at offset eight and the result at offset twelve. This
matches the [direct lookup](../../src/check/environment/kernel/dag.rs).
A load sample can land on an adjacent instruction. These counts
locate the probe without telling us how much time we can save.

A useful control for the next experiment is a source application
whose operands are all used once. Compare it with a tree that shares
the same operand many times. Skipping first-use probes on either path
must preserve protection against repeatedly evaluating a shared graph.

</details>

## Earlier evaluator comparison

**All 278 fresh Arena checks took 74.34 ± 2.63 seconds on eight logical Intel CPUs.**
The two changes together saved **8.4182 ± 0.0020 billion user instructions**
(0.8594 ± 0.0002%). The paired change in elapsed time was −0.32 ± 3.31 seconds.
The changes in wall time and peak RSS remain uncertain.

### Intel measurements before the reader and cache changes

At this processing rate, 80 CPU-seconds would cover
140.51 ± 3.14 billion user instructions. The suite used
971.0901 ± 0.0024 billion. At full utilization the required reduction
would be 85.53 ± 0.32% if the processing rate stayed the same.
Precomputation must be independent of the checked libraries.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 979.5084 ± 0.0005 | 971.0901 ± 0.0024 | −8.4182 ± 0.0020 |
| Elapsed (s) | 74.66 ± 1.48 | 74.34 ± 2.63 | −0.32 ± 3.31 |
| Child CPU (s) | 558.06 ± 12.77 | 552.96 ± 12.36 | −5.10 ± 20.53 |
| User cycles (billions) | 1157.15 ± 0.79 | 1145.49 ± 4.17 | −11.67 ± 3.83 |
| Peak RSS (GiB) | 5.767 ± 0.422 | 5.636 ± 0.730 | −0.131 ± 0.766 |
| Median RSS (GiB) | 3.600 ± 0.106 | 3.594 ± 0.067 | −0.006 ± 0.062 |
| Mathlib instructions (billions) | 481.5096 ± 0.0005 | 476.0127 ± 0.0019 | −5.4969 ± 0.0016 |
| Other host work (CPU-s) | 17.4 ± 2.6 | 18.8 ± 13.3 | +1.4 ± 13.2 |

We compared `88eb937` directly with `7af2c9f` in
[four paired blocks](evidence/transfer-blocks.csv) ordered AB, BA, BA, AB.
Each fresh run matched 162 acceptances and 116 rejections on the pinned
3.1 inputs. We used native O3, independent synthetic PGO, fat LTO, tuned
mimalloc and automatic proof teams. ± gives 95% Student intervals for
the means or paired changes. The host was shared. The intervals describe
run-to-run variation for these binaries.

The two changes reuse binding positions and the result portion of
compiled signatures. On [standalone Std](evidence/transfer-std.csv)
the pair changed instructions by −160.36 ± 0.12 million,
elapsed time by +0.108 ± 0.232 seconds and peak RSS by
−8.0 ± 16.6 MiB. [Per-export instructions](evidence/transfer-exports.csv)
show how much each library contributed. Mathlib finished last in all
eight runs. Its clock at six billion instructions per second changed
by −0.9161 ± 0.0003 virtual seconds.

The next two sections isolate each change in separate runs. In a
[Proofiler trace](evidence/tail-trace.csv) with both changes, about 22.5 of
29.25 CPU-seconds without enough runnable work occurred before Mathlib's
team started. Its busiest worker used just 0.88 CPU-seconds more than
the mean. Improving worker placement alone cannot close this gap.

## How much did reusing the signature result save?

Reusing the result of a compiled signature saved **1.9310 ± 0.0017 billion user instructions**
(0.1985 ± 0.0002%). The paired change in elapsed time was −0.40 ± 7.59 seconds.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 973.0215 ± 0.0016 | 971.0905 ± 0.0028 | −1.9310 ± 0.0017 |
| Elapsed (s) | 75.32 ± 5.93 | 74.92 ± 2.62 | −0.40 ± 7.59 |
| Child CPU (s) | 553.41 ± 34.39 | 552.70 ± 17.21 | −0.72 ± 46.41 |
| User cycles (billions) | 1149.88 ± 2.48 | 1144.41 ± 10.28 | −5.46 ± 8.24 |
| Peak RSS (GiB) | 5.504 ± 0.600 | 5.675 ± 0.286 | +0.171 ± 0.317 |
| Median RSS (GiB) | 3.571 ± 0.037 | 3.568 ± 0.073 | −0.004 ± 0.042 |
| Mathlib instructions (billions) | 477.2699 ± 0.0026 | 476.0127 ± 0.0020 | −1.2573 ± 0.0022 |
| Other host work (CPU-s) | 24.7 ± 24.7 | 21.2 ± 3.4 | −3.5 ± 26.4 |

In [three new rotations](evidence/tail-blocks.csv), A was `1e0fa89`,
B was `7af2c9f` and C gathered descending arguments in one walk.
The pinned 3.1 inputs, native O3, independent synthetic PGO, fat LTO,
tuned mimalloc and automatic proof teams stayed fixed. Each block ran
all three builds in a different order (ABC, BCA, CAB). All nine runs
matched 162 acceptances and 116 rejections. All builds also agreed on
2,150 generated controls. ± gives 95% Student intervals across blocks
or paired changes. The host was shared during timing.

Mathlib finished last in every run. Its instruction clock at six billion
per second changed by −0.2095 ± 0.0004 virtual seconds.
The target measures elapsed time for the whole suite.

### When is the result enough?

A compiled function signature contains one substitution program per
remaining argument type and one for the result. In
[conversion](../../src/check/environment/kernel/dag/typing.rs), the
checker can ask for the result of an application that already has a
typing premise. If the compiled signature is available and the arity
matches, [read the last two boundaries](../../src/check/environment/kernel/dag/program.rs)
and run only the result. A unary application has one boundary and
starts at the beginning of the program.

This lookup cannot certify an application. Verification still checks
every argument. A [regression test](../../src/check/environment/kernel/dag/program/tests.rs)
takes an application with an invalid final argument, obtains its
provisional result, then checks that verification still fails.

<details>
<summary>How often did the two computations agree?</summary>

A [separate instrumented build](evidence/tail-agreement.csv) ran the
shortcut first and then computed the original result in the same
graph. When IDs differed, the kernel compared the two as types. These
are single diagnostic counts. Timing uses separate builds without the
diagnostic or the cache counters.

| Export | Replays | Same ID | Different IDs, equal types | Comparison interrupted | Original result unavailable |
| --- | ---: | ---: | ---: | ---: | ---: |
| Std | 83,327 | 83,053 | 274 | 0 | 0 |
| CSLib | 668,462 | 667,993 | 457 | 0 | 12 |
| Mathlib | 2,808,472 | 2,807,808 | 574 | 0 | 90 |

A different ID can denote the same type. For example, the first
differing pair in 272 of the 274 Std cases was an original lambda
and one carrying a substitution. The diagnostic follows matching
application heads, binder domains and projection subjects to find
the first differing pair. Across these three checks, all 1,305 pairs
with distinct IDs compared equal. The other 102 attempts returned no
original result, so they supply no equality evidence. The diagnostic cannot establish correctness for other inputs.

</details>

<details>
<summary>Which libraries gained and which costs went up?</summary>

[Standalone Std](evidence/tail-std.csv) used the same three rotations.
The changes below are relative to A.

| Method | User instructions (M) | Elapsed (s) | Peak RSS (MiB) | Managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| B · Signature result | −38.62 ± 0.25 | −0.073 ± 0.085 | +2.8 ± 23.5 | +1.97 ± 0.00 |
| C · Gather arguments | +61.33 ± 0.17 | +0.031 ± 0.186 | −0.2 ± 19.4 | +0.00 ± 0.00 |

Across [all 278 exports](evidence/tail-exports.csv), C changed instructions
by +0.4247 ± 0.0046 billion, elapsed time by +0.13 ± 4.24 seconds
and peak RSS by −0.071 ± 0.477 GiB. It saved instructions on Mathlib
but cost more on CSLib and Arena Euler. We kept the signature change alone.

Work and managed peaks repeated exactly within each build. The signature
change increased managed capacity on five exports and reduced it on
six. Gathering arguments left both ledgers unchanged. The table
rounds managed capacity differences to the nearest 0.001 MiB.

| Input | Signature result (M instructions) | Gathered arguments (M instructions) | Signature work | Signature managed peak (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Mathlib | −1257.265 ± 2.189 | −267.276 ± 4.990 | -8,464,926 | -3.884 |
| CSLib | −305.979 ± 0.279 | +218.723 ± 0.090 | +118,115 | +8.288 |
| Arena Euler | −189.954 ± 0.362 | +160.625 ± 0.120 | +153,184 | +6.355 |
| Cedar | −49.052 ± 0.295 | +114.690 ± 0.387 | -41,919 | -7.938 |
| Std | −38.622 ± 0.289 | +61.324 ± 0.277 | +34,477 | +1.970 |
| Reachability | −0.547 ± 0.082 | −0.035 ± 0.057 | +1,229 | 0 |
| GF3 | −0.190 ± 0.775 | +0.134 ± 0.101 | -35 | 0 |
| Applied projection | −0.006 ± 0.001 | +0.023 ± 0.002 | -4 | 0 |
| Invalid argument | −0.008 ± 0.008 | +0.005 ± 0.012 | -4 | 0 |
| Invalid projection | −0.010 ± 0.007 | +0.001 ± 0.012 | -4 | 0 |

</details>

<details>
<summary>Did the workers finish together?</summary>

In one [Proofiler trace](evidence/tail-trace.csv) of the optimized
signature build, Mathlib launched its team at 39.24 seconds. Before
launch the reader ran for 30.69 seconds and spent 8.56 seconds ready
to run. Worker CPU time ranged from 29.28 to 31.18 seconds. The
busiest worker used 0.88 seconds more than the mean.
[Mathlib finished last](evidence/tail-finish.csv).

The four physical cores delivered 138.17, 135.94, 139.35 and 135.31
CPU-seconds across their hardware threads. The suite lacked runnable
work for 29.250–29.254 CPU-seconds. About 22.5 of those CPU-seconds
came before Mathlib launched its team. The bounds account for censored
thread exits. They describe one trace.

Of 4,610 [last-level load miss samples](evidence/tail-pebs.csv)
in Mathlib workers, 1,906 landed in `eval_new` or its inlined callees.
The [sampled instructions](evidence/tail-instructions.csv) identify
where to investigate memory access. They cannot predict savings from
changing the evaluator.

</details>

## What did faster binding lookup save?

Using positions already recorded by a previous lookup saved **6.4874 ± 0.0082 billion user instructions**
(0.6623 ± 0.0008%). The paired change in elapsed time was −0.73 ± 2.44 seconds.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 979.5090 ± 0.0033 | 973.0216 ± 0.0050 | −6.4874 ± 0.0082 |
| Elapsed (s) | 75.34 ± 0.38 | 74.61 ± 2.64 | −0.73 ± 2.44 |
| Child CPU (s) | 557.08 ± 6.05 | 551.41 ± 7.81 | −5.67 ± 7.91 |
| User cycles (billions) | 1158.07 ± 4.72 | 1149.63 ± 8.21 | −8.45 ± 5.75 |
| Peak RSS (GiB) | 5.462 ± 0.584 | 5.317 ± 1.136 | −0.145 ± 1.161 |
| Median RSS (GiB) | 3.591 ± 0.075 | 3.583 ± 0.142 | −0.008 ± 0.201 |
| Mathlib instructions (billions) | 481.5100 ± 0.0026 | 477.2699 ± 0.0049 | −4.2400 ± 0.0069 |
| Other host work (CPU-s) | 22.7 ± 5.9 | 21.0 ± 17.0 | −1.7 ± 19.3 |

[Full runs](evidence/spine-blocks.csv) and [instructions by export](evidence/spine-exports.csv)
cover the pinned 3.1 exports on a shared Intel host. The comparison
uses three rotations (ABC, BCA, CAB) with native O3, independent
synthetic PGO, fat LTO, tuned mimalloc and automatic proof teams.
A is `88eb937` and B is `1e0fa89`. C tested a worker-local table
of application syntax. Its change against A was **+28.3537 ± 0.0055 billion**
instructions and +3.18 ± 4.21 seconds. Each full run matched
162 acceptances and 116 rejections. Both prototypes also matched all
2,150 generated controls. The shipped change preserved all 278 work
and managed capacity ledgers. Intervals are 95% Student intervals
across blocks or within-block differences.

Mathlib finished last in every run. Its instruction count divided by
six billion fell by 0.7067 ± 0.0011 virtual seconds.
The elapsed target covers all 278. The [Zen 3 comparison](README.md#zen-3-comparison)
checks scaling and a separate Navier–Stokes export.

### Which bindings can we reuse?

The checker represents a local environment as a chain of immutable
bindings. A deep lookup already saves the positions it passes in a
64-entry ring, the [lexical display](../../src/check/environment/kernel/dag.rs).
The [lookup](../../src/check/environment/kernel/dag/heap.rs) now checks
that the root matches and the saved path reaches the requested position
before walking even a short chain. A zero position can end a scope but
cannot supply a variable. Short misses still follow the links directly.
The checker charges the full logical distance either way.

On Std, a [separate counting build](evidence/spine-uses.csv) found
3,001,195 of 11,334,495 reads at offsets one through seven already
covered. Walking those paths again would follow 11,137,927 links.
On Mathlib the corresponding count was 74,931,540 of 262,314,987
short reads, covering 319,149,419 links.
These are event counts from the original algorithm. The display
requires no additional storage or per-binding updates.

<details>
<summary>What happened to the other ways of reusing work?</summary>

### Why did caching application syntax lose?

An application consists of a head and its arguments. Across 112.84
million short open template applications on Mathlib, a worker-local
table of 16,384 entries found the same source 78.60 million times.
Only 42.12 million matched both source and universe instance. We counted
before resolving arguments and recorded only completed calls. The
table reset when a graph was discarded. A second experiment examined
the actual closed operands used by the cache. Of 31.68 million hits on
the source alone, only 6.08 million had a proven match on the universe
substitution for those operands. The 1.38 million unclassified cases
are included in the denominator. Source identity alone cannot establish
that an instantiated value is reusable.

Two prototypes used one cache line per entry. One recorded graph
values of closed operands and required an exact universe instance.
The other reused just the argument positions and syntax IDs, resolving
each operand in the current context. The [native O2 pilots](evidence/spine-pilots.csv)
ranked both ahead of the reference on Std. In the
[optimized reruns](evidence/spine-std.csv) both reversed direction.

| Standalone Std | Native O2 Δ instructions (M) | PGO + fat LTO Δ instructions (M) | Δ managed peak on release (MiB) |
| --- | ---: | ---: | ---: |
| Reuse recorded binding positions | −148.26 ± 0.06 | −121.81 ± 0.20 | 0 |
| Cache closed operands per universe instance | −174.30 ± 0.38 | +329.00 ± 0.12 | +7.72 |
| Cache only syntax | −31.80 ± 0.10 | +480.59 ± 0.05 | +8.00 |

The first O2 version repeated the lookup in two places and saved
102.03 ± 0.16 million instructions. The version above shares a helper
for hits but preserves separate miss paths for bindings and scope
keys. Using one walk for both increased instructions by 0.24 ± 0.11
million against the original. The single walk also checked short hits
for scope keys and handled offset zero directly. The intervals
measure run-to-run variation for fixed binaries. They exclude the
effect of changing code layout.

The [instruction samples](evidence/spine-samples.csv) locate the
reversal on Std. With the syntax table, `eval_new` fell by an estimated
1,120 ± 118 million instructions. Preparing the entries, executing them
and resolving operands in `link_call`, `run_linked`, `read` and `slot`
added 1,642 ± 74 million together. Inlining moves samples across symbols.
For the display change, the old out-of-line lookup and its replacement
differed by −129 ± 23 million instructions. Including `open_body` reduced
that estimate to −53 ± 19 million. Measure through the final judgment
before attributing a gain to a single function.

### Where can early reduction change a verdict?

A prototype selected a constructor branch inside a compiled definition
before building the other alternatives. It saved 81.58 ± 0.35 million
instructions on Std at O2 and passed the generated controls. It also
reversed **both** outcomes in two new [indexed proposition tests](../../tests/recursor_fields.rs).
The current checker accepts one and declines the other. Reducing during
unfolding can remove the recursor head that comparison needs to see.

Restricting selection to requests for weak-head normal form and keeping
the selected result out of the single-step unfolding cache restored
both outcomes. The saving on Std fell to 9.46 ± 0.09 million instructions
over four pairs. We kept the regression test. The prototype stays out
of the checker.

### What if we delay the argument type of a lambda?

Delaying the domain of a lambda in a template still requires retaining
the universe substitution needed by the domain, even if the body is
independent of it. We varied which domains qualified. In four Std blocks
at native O2, open applications added 101.25 ± 0.15 million instructions,
all applications added 97.47 ± 0.04 million and non-variable expressions
added 132.50 ± 0.11 million. This tests the cost of deferring a lambda
domain. It leaves open whether we can skip the construction of more
expected types by matching the signature directly.

### Does grouping arguments save work?

In three Std rotations, marking applications of distinct, descending
bound variables in a spare header bit cost 31.60 ± 0.08 million
instructions. Using that bit to gather the arguments in one pass over
the environment saved 97.02 ± 0.10 million overall. The decoder still
kept each original operand. The marker had to survive relocation,
and all bindings and charges had to agree even on an incomplete frame.

Another prototype reused the final expression of an already compiled
signature when conversion had an independent typing premise. It still
checked every argument when asked to verify an application. It saved
41.77 ± 0.08 million instructions on Std over four O2 pairs.
Preparing a scope only for the result saved 10.53 ± 0.13 million.
Together the savings were 42.61 ± 0.18 million.

Extending the same idea to beta reduction added 53.90 ± 0.45 million
instructions. Using it for both beta reduction and function types added
37.26 ± 0.47 million. These three-block O2 measurements include the cost
of deciding how much of each environment the result needs.

Repeated on the release build with the binding optimization, the
signature shortcut saved 38.63 ± 0.14 million instructions on Std,
at 1.97 MiB more managed capacity. Gathering descending arguments
added 61.30 ± 0.11 million. Both estimates use four paired blocks.

### What did the large-library checks rule out?

The [individual screens](evidence/spine-screens.csv) record one run per
listed image and input. They cannot establish a speedup. The restricted
recursor shortcut used 570.65 billion instructions on Mathlib versus
570.56 billion for the O2 control. The cache containing closed values
used 501.91 billion on the optimized build. The matched control in
the full suite used about 482 billion.

One scheduling prototype paired existing contiguous ranges by counting
links to earlier declarations with identical statements. A swap had to
increase local links without raising the estimated peak load. On Mathlib,
the increase in charged work was exactly the planning cost of 5,877,173
steps for 652,941 jobs and eight lanes. This experiment left the value
of following dependencies inside proofs unresolved. A statement link
says little about which parts of a proof two workers will reduce.

### What if a proof follows the theorem it calls?

In a [separate four-block Std experiment](evidence/spine-placement.csv),
one native O2 binary exposed four policies. Each started with the current
lane plan. Three then followed the body through lambdas, lets and the
function side of applications. We capped the walk at one more than the
number of new source rows for that job. A producer had to precede the
consumer and match the exact constant name. An index collision could
miss an opportunity. It could never establish a typing judgment.

Across 91,157 jobs the extra walk visited 956,318 rows. It found an earlier
producer by name for 48,481 jobs. Under the original plan, 33,449 of
those links crossed lane boundaries. The table compares each policy
with the original. The load estimate sums each lane's new expression
rows plus 32 times its increase in declaration ordinals.

| Policy | Moved jobs | Largest load estimate | Instructions (M) | Elapsed (s) | CPU (s) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Discover only | 0 | 1,645,891 | +66.39 ± 0.08 | +0.336 ± 0.644 | +0.972 ± 2.409 | −10.8 ± 25.2 |
| Follow the current producer lane | 36,712 | 4,217,085 | +62.31 ± 0.05 | +0.739 ± 0.562 | −3.146 ± 2.509 | −346.6 ± 10.6 |
| Move only if the destination does not exceed the old source load | 29 | 1,645,662 | +51.45 ± 0.10 | +0.215 ± 0.523 | +0.694 ± 2.163 | −4.9 ± 27.8 |

Following earlier moves can create new crossings. Moving every
eligible consumer more than doubled the largest estimated load.
Relative to discovery alone, following producers changed instructions
by −4.09 ± 0.09 million. Compared with the original, it saved
106.80 MiB of managed peak in every block. Peak RSS fell too, but
elapsed time rose by 0.739 ± 0.562 seconds. Lower simultaneous
worker activity can reduce RSS without improving throughput.
Neither policy paid for discovery. A producer may supply a statement
without sharing expensive proof work. These runs only examine the
head of the body. They leave deeper dependencies unmeasured.

### Where did the instructions go?

The changes below are in millions of user instructions per fresh
check. Both candidate columns use the same baseline within each block.
Only reuse of binding positions shipped.

| Export | Reuse existing positions | Cache application syntax |
| --- | ---: | ---: |
| Mathlib | −4240.045 ± 6.880 | +18166.278 ± 4.678 |
| CSLib | −1084.823 ± 1.002 | +5255.805 ± 0.322 |
| Std | −121.705 ± 0.181 | +480.631 ± 0.214 |
| Cedar | −94.649 ± 0.233 | +593.080 ± 0.355 |
| Arena Euler | −833.391 ± 0.379 | +3039.258 ± 0.251 |
| Reachability | +0.780 ± 0.042 | +16.093 ± 0.063 |
| GF3 | +0.072 ± 1.413 | −0.174 ± 0.835 |
| Applied projection | +0.012 ± 0.013 | +0.004 ± 0.001 |
| Invalid argument | +0.016 ± 0.005 | +0.010 ± 0.010 |
| Invalid projection | +0.014 ± 0.008 | +0.006 ± 0.009 |
| Remaining exports | −113.668 ± 0.077 | +802.721 ± 0.352 |

### What kept the cores busy?

In one [Proofiler run](evidence/spine-trace.csv), the four physical
cores provided 139.05, 140.26, 136.21 and 140.63 CPU-seconds across
their paired hardware threads. The checker lacked runnable work for
26.42–26.46 CPU-seconds. These bounds reflect censored thread exits
in a single trace. They are separate from statistical intervals.

Mathlib launched its proof team 38.75 seconds into the run. The reader
had used 30.41 CPU-seconds and spent 8.33 seconds runnable. The eight
workers used 29.81–31.79 CPU-seconds each. About 20.55 CPU-seconds
of the shortage of runnable work came before launch. Even without
scheduling delays, the reader and longest worker alone needed
62.21 seconds of service in sequence. [Mathlib finished last](evidence/spine-finish.csv).

Of 4,675 sampled last-level cache load misses in Mathlib's workers,
[1,947 landed in `eval_new`](evidence/spine-pebs.csv), including its
inlined callees. The [most frequent locations](evidence/spine-instructions.csv)
included full-key comparisons against the context table. The sample
share describes where loads missed. It cannot establish the time a
different table would save.

</details>

## Earlier lambda comparison

**All 278 fresh Arena checks took 75.01 ± 3.22 seconds on eight logical Intel CPUs.**
The checker saved **2.7592 ± 0.0021 billion user instructions**
(0.2809 ± 0.0002%). The paired change in elapsed time was +0.29 ± 6.41
seconds. The timing and resident memory differences remain uncertain.

### Intel measurements after deferring lambda types

At this processing rate, 80 CPU-seconds would cover
140.09 ± 4.66 billion user instructions. The suite used
979.5087 ± 0.0016 billion. At full utilization the required reduction
would be 85.70 ± 0.48% if the processing rate stayed the same.
Precomputation must be independent of the checked libraries.

| All 278, Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 982.2679 ± 0.0031 | 979.5087 ± 0.0016 | −2.7592 ± 0.0021 |
| Elapsed (s) | 74.72 ± 3.26 | 75.01 ± 3.22 | +0.29 ± 6.41 |
| Child CPU (s) | 558.99 ± 17.51 | 559.43 ± 18.55 | +0.44 ± 36.03 |
| User cycles (billions) | 1160.51 ± 5.35 | 1155.71 ± 6.39 | −4.80 ± 10.88 |
| Peak RSS (GiB) | 5.778 ± 0.326 | 5.802 ± 1.235 | +0.024 ± 1.551 |
| Median RSS (GiB) | 3.635 ± 0.081 | 3.625 ± 0.075 | −0.011 ± 0.060 |
| Mathlib instructions (billions) | 482.4549 ± 0.0024 | 481.5097 ± 0.0009 | −0.9452 ± 0.0017 |
| Other host work (CPU-s) | 14.3 ± 7.7 | 15.2 ± 6.0 | +0.9 ± 11.8 |

[Full runs](evidence/lambda-blocks.csv) and [instructions by export](evidence/lambda-exports.csv)
use the pinned 3.1 corpus, automatic proof teams and fresh checks.
Mathlib finished last in every run. Its instruction count divided by six
billion fell by 0.1575 ± 0.0003 virtual seconds. The table compares
`04aae71` with `3688f6a` in three rotations
(ABC, BCA, CAB) of study 129. Each binary used native O3, fat LTO,
synthetic PGO and tuned mimalloc. Each run matched 162 acceptances
and 116 rejections. Intervals are 95% Student intervals over runs
or within-block differences. The Intel host was shared.

## When does checking a lambda need its type?

After checking the domain and body against a Pi, the checker
[records the successful check](../../src/check/environment/kernel/dag/typing.rs)
in a reserved memo value. A later type query materializes the lambda’s
own type from its domain and captured body. The caller’s expectation
can never stand in for that type. A second change keeps a memo hit
out of the recursive checker’s stack frame.

| Release change | Δ instructions (billions) | Δ elapsed (s) | Δ peak RSS (GiB) |
| --- | ---: | ---: | ---: |
| Defer intrinsic type, `04aae71` to `f522b89` | −1.8024 ± 0.0030 | +1.63 ± 4.57 | −0.294 ± 0.204 |
| Inline memo hit, `f522b89` to `3688f6a` | −0.9576 ± 0.0047 | +0.92 ± 2.51 | +0.067 ± 1.691 |

The first row uses four direct pairs (AB, BA, BA, AB) from study 126.
The second uses the three rotations from study 129. The overall
comparison above uses A and C in the same blocks. The combined change
saved 945.24 ± 1.66 million instructions on Mathlib, 781.26 ± 0.24
million on Cedar and 368.81 ± 0.96 million on CSLib. We also tested
both changes together on [Zen 3 running Windows](README.md#zen-3-comparison).

Both candidates used the same work and capacity on every export.
Relative to the baseline, managed peak fell by 73.82 MiB on Std,
54.80 MiB on Arena Euler and 2.03 MiB on CSLib. It rose by 0.45 MiB on
Mathlib and 0.37 MiB on Cedar. These are repeatable accounting values.
Simultaneous suite RSS also depends on when processes overlap.

<details>
<summary>Which allocations and compiler decisions mattered?</summary>

### Which values did checking actually use?

We followed the large share of Mathlib samples in `eval_new` into
individual graph allocations. [Five diagnostic runs](evidence/lambda-demand.csv)
tracked structural reads, type and reduction memos, use as the head of
a call, direct comparisons and verification. The counters excluded the
interning lookup. Each run reproduced the release build’s work and managed
peak for that input. A row without an observed use may still matter
through its identity in a cache or another row.

On Mathlib, 21,828,303 of 160,456,152 new rows had no recorded direct
use. The fraction depended on what we built.

| New graph rows on Mathlib | No recorded direct use | Total | Fraction |
| --- | ---: | ---: | ---: |
| Original arguments | 735,724 | 27,541,610 | 2.7% |
| Arguments built from checked templates | 11,856,619 | 35,135,277 | 33.7% |
| Synthetic function types | 3,878,899 | 5,359,030 | 72.4% |

The argument counts cover newly returned values in short source
application spines. The function-type counts cover the graph as a
whole. Std, Cedar, Arena Euler and CSLib had the same ordering.

[Delaying open operands](evidence/lambda-forcing.csv) caused 1,322,848
first requests for 1,618,717 suspensions on Std. The number of ordinary
replays rose from 945 to 1,180. This cost 2,472.74 ± 0.12 million extra
instructions and 113.16 MiB more managed capacity in the
[native O2 pilots](evidence/lambda-pilots.csv). Mathlib also requested
over 80% of its delayed operands and needed 411 more replays.

A narrower experiment finished checking each lambda’s domain and
body against the expected Pi. It delayed the intrinsic type only. With
a counting build using ordinary node interning,
Std asked for 104,065 of 637,113 delayed types and Mathlib asked for
818,819 of 4,507,686. The CSV records requests under `hits` and creations
under `misses` for those two counters. These are event counts from
diagnostic builds. Timing and PMU measurements use separate builds.

Cedar provides a useful check on the cause. Its charged work fell by
19,393,811 steps. The number of ordinary replays was unchanged at 1,470.
The direct source cache missed 341,162 fewer times. Delaying allocation
also changes which graph IDs and cache entries are encountered later.
These observations leave the cause of the full reduction open.

### Why did the release build differ from the pilot?

The native O2 pilot saved 146.61 ± 0.25 million instructions on Std by
delaying the function type. The first optimized build added 243.45 ±
0.19 million. We had also moved the delayed query outside the inference
depth guard to preserve the original limit. To isolate the compiler
effect we held that correction fixed in all following release builds.
Compared with the eager release, the two versions of `derive` grew from
414 and 719 bytes to 33,860 and 37,862 bytes. Both included the
recursive checker.

We placed `#[inline(never)]` on `derive_miss` and rebuilt with the same
release recipe. [Instruction samples](evidence/lambda-samples.csv) on
Std located much of the difference in `derive`, `derive_miss` and
`checked_lambda_type`, including inlined callees. The estimated excess
in those symbols fell from 327 ± 133 million to 14 ± 89 million.
The change in the node constructor `mk` was −78 ± 19 million and
−71 ± 21 million respectively. This supports keeping the recursive
path separate. It does not isolate a particular stack access or
instruction.

Each sampling series used three rotated blocks and different
`instructions:upp` periods. Multiply each sample count by the period
for an estimate. A is eager in both series. B and D defer the type
with normal interning. C and E let the lambda own the type. D and E
separate the recursive miss. These recordings ran alongside builds.
The intervals measure run variation and exclude systematic sampling
error. We used exclusive benchmark slots and `perf stat` counts for
the release comparisons below.

| Std release experiment | Δ user instructions (millions) | Δ managed (MiB) |
| --- | ---: | ---: |
| Defer intrinsic type | +243.45 ± 0.19 | −73.82 |
| Also use the lambda’s memo as the only owner | +397.52 ± 0.15 | −74.79 |
| Defer type, keep recursive miss separate | −82.92 ± 0.09 | −73.82 |
| Single owner, keep recursive miss separate | −3.55 ± 0.11 | −74.79 |
| Specialize the constant head and application decoder alone | +217.41 ± 0.16 | 0.00 |
| Inline the memo lookup alone | +26.78 ± 0.24 | 0.00 |
| Inline lookup and defer the intrinsic type | −114.29 ± 0.23 | −73.82 |

[Std receipts](evidence/lambda-local.csv) include two controls.
The constant-head shortcut still checked the exact universe instance
and every supplied argument. The inline-only control left the work
and memory ledgers unchanged. Study 124 used four blocks in ABDC,
BCAD, CDBA, DACB order. Studies 120, 128 and 129 used ABC, BCA, CAB.
The last two rows above come from study 128. Study 129 then tested
the two surviving changes together.

Across all 278 cases, the first two releases above added
5.5056 ± 0.0033 and 8.5533 ± 0.0032 billion instructions, respectively.
Elapsed changes of −0.25 ± 4.90 and −1.00 ± 6.19 seconds were
inconclusive. Those are the two experimental arms of study 120.

### Which other work could we skip?

We tried passing the most recent argument directly to the next
uncompiled Pi domain when the remaining body used no older bindings.
On Std, [50,829 of 2,610,055 transitions](evidence/lambda-frame-events.csv)
qualified. Environment extension calls fell by 43,538 but actual new
rows fell by only 1,965. Most of the saved calls would have found an
existing row. In this file the `trial_env_created_probes` counters
record new rows as hits and all calls as misses. The O2 pilot added
8.12 ± 0.13 million instructions and saved 2.03 MiB of managed capacity.
We left the extra lookahead out.

</details>

### Where was the checker short of work?

[Proofiler traces](evidence/lambda-traces.csv) reproduced all 278
verdicts and charges for their respective releases. In a single
diagnostic run of `3688f6a`, Mathlib launched its workers at 37.53 s.
They ran for 29.8–31.4 CPU-seconds each. The four physical cores
accumulated 134.61–137.88 CPU-seconds each across both logical threads.

Of 29.48 CPU-seconds with too few runnable checker threads,
[22.15 preceded that launch](evidence/lambda-waves.csv). A gap between
worker groups from 30.46 to 32.15 s accounted for 8.41 CPU-seconds.
The other candidate also showed a gap of 8.56 CPU-seconds between
groups. Closing these gaps alone cannot account for the target.
On Mathlib, `eval_new` and code inlined there still accounted for
41.7% of [sampled worker loads missing L3](evidence/lambda-loads.csv).
The sample share measures load events. It cannot establish their time cost.

## Earlier reader comparison

**At `04aae71`, all 278 fresh checks took 75.46 ± 2.68 seconds on eight logical CPUs.**
Batching more records, combining metadata and vectorizing digit
checks saved **17.5285 ± 0.0059 billion user
instructions** (1.7532 ± 0.0006%).
The paired difference in elapsed time was −0.77 ± 4.45 seconds.
The time and resident memory changes remain uncertain.

### Intel comparison before the evaluator changes

The pinned Arena 3.1 corpus has 232,605,461 lines in 13,036,233,018
bytes. Only training and precomputation independent of the checked
libraries are reusable. Ten seconds would allow at most 80 CPU-seconds.
At the measured execution rate that buys 140.78 ± 3.30 billion user
instructions. That would require removing 85.67 ± 0.34% of the work at
the same rate, even with all eight CPUs busy. The rate can change
with the implementation and host load. Earlier work targeted a minute.

[Four direct pairs](evidence/span-blocks.csv) compared `c3a1ca2` with
`04aae71` in AB, BA, BA, AB order after selecting the changes.
Both binaries used O3, synthetic PGO, fat LTO, tuned mimalloc and
automatic proof teams. Each run matched 162 accepts, 116 rejections
and every work and managed capacity charge. PMU coverage was 100%.
Numbers are means and paired changes ± 95% Student intervals.

| Intel Linux | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| User instructions (billions) | 999.7959 ± 0.0046 | 982.2675 ± 0.0016 | −17.5285 ± 0.0059 |
| Elapsed (s) | 76.23 ± 1.93 | 75.46 ± 2.68 | −0.77 ± 4.45 |
| Child CPU (s) | 560.35 ± 17.72 | 558.27 ± 13.12 | −2.08 ± 28.75 |
| User cycles (billions) | 1168.95 ± 6.87 | 1163.77 ± 5.18 | −5.18 ± 10.70 |
| Peak RSS (GiB) | 5.554 ± 0.350 | 5.679 ± 0.596 | +0.125 ± 0.685 |
| Median RSS (GiB) | 3.588 ± 0.069 | 3.653 ± 0.086 | +0.065 ± 0.081 |
| Mean RSS (GiB) | 3.477 ± 0.084 | 3.584 ± 0.106 | +0.107 ± 0.122 |
| Mathlib prelaunch CPU (s) | 31.52 ± 1.87 | 29.88 ± 1.60 | −1.64 ± 3.31 |
| Other host work (CPU-s) | 22.31 ± 9.97 | 22.47 ± 11.03 | +0.16 ± 15.57 |

The [per-export counts](evidence/span-exports.csv) include
482.4550 ± 0.0017 billion instructions for Mathlib, down
7.9145 ± 0.0050 billion. This corresponds to 80.4092 ± 0.0003
virtual seconds at six billion instructions per second. The archived
inputs cannot establish a ranking on Arena’s 3.2 corpus.

To compare memory across builds we repeated the measurements in
paired order after seeing a higher median in a later session.
[Peak overlaps](evidence/span-overlap.csv) record which processes
contributed to each peak. [Mean residency](evidence/span-residency.csv)
includes inactive periods at zero so the columns add to the suite mean.
We measured the suite median directly. Its change of +0.065 ± 0.081 GiB
was smaller than the difference between separate sessions.
The peak estimate still allows a substantial increase. Neither
result establishes an RSS improvement.

<details>
<summary>Which Mathlib thread did less work?</summary>

[Four standalone Mathlib pairs](evidence/span-mathlib.csv) put the
saving on the main thread. We sampled retired user instructions
(`instructions:upp`) at a different period in each pair, using the
same period for `c3a1ca2` (A) and `04aae71` (B). The CSV gives counts
of samples by thread group and selected symbols. Multiplying by the
period estimates instructions. The intervals measure variation across
runs and exclude systematic sampling error.

| Estimated instructions (billions), mean ± 95% interval | A | B | Paired change |
| --- | ---: | ---: | ---: |
| Main thread | 78.322 ± 0.001 | 70.408 ± 0.001 | −7.914 ± 0.002 |
| Eight proof workers combined | 412.01 ± 0.02 | 412.02 ± 0.01 | 0.007 ± 0.021 |
| Worker samples in `eval_new` and inlined code | 119.22 ± 0.33 | 119.17 ± 0.63 | −0.052 ± 0.590 |

In every run the last main-thread sample preceded the first worker
sample. On B the mean interval between the first main-thread and
first worker samples was 13.70 ± 0.27 seconds, already longer than
the whole-suite target. The workers accounted for about 85.4% of
Mathlib instructions on B. Within that work, 28.92 ± 0.15%
of samples landed in [`eval_new`](../../src/check/environment/kernel/dag.rs),
which handles misses when turning source expressions into graph values.
A useful next measurement is the fraction of those values actually
inspected during checking, beyond hashing and storage.

</details>

<details>
<summary>How did individual libraries and stress controls respond?</summary>

[Four standalone pairs per case](evidence/span-panel.csv) used the
same two binaries and AB, BA, BA, AB order. Times and resident peaks
here refer to one process at a time. All work charges and managed peaks
matched the suite. The two negative projection controls rejected.
The other five checks accepted.

| Export | Million user instructions | Elapsed (s) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| Cedar | −1270.964 ± 0.178 | +0.009 ± 0.231 | −17.31 ± 23.79 |
| Arena Euler | −2404.527 ± 0.276 | +0.043 ± 0.246 | −17.31 ± 34.22 |
| Reachability | −23.196 ± 0.007 | −0.003 ± 0.130 | −1.31 ± 9.85 |
| GF3 | −1.025 ± 0.091 | −0.074 ± 0.253 | −0.02 ± 0.14 |
| Applied projection | −0.137 ± 0.006 | 0.000 ± 0.001 | 0.00 ± 0.00 |
| Bad argument | −0.136 ± 0.008 | −0.007 ± 0.044 | +0.05 ± 0.17 |
| Bad projection | −0.135 ± 0.002 | +0.001 ± 0.021 | +0.07 ± 0.10 |

One attempt at the full suite was discarded and repeated. On
`other/extra-rec` the checker reported the correct rejection and
`perf stat` returned zero. Both binaries then rejected with status 1 in
32 direct checks each. The repeated full run passed all exit status
and report checks. We did not establish why the wrapper returned zero.

</details>

## What did combining the AVX2 digit checks save?

**AVX2 saved 1.8077 ± 0.0050 billion user instructions**
(0.1837 ± 0.0005%). This compares the last reader step with
its immediate parent in a separate three-build experiment.

The [decoder](../../src/decode/primitive_decode/typed/fast.rs)
validates the argument, function and expression IDs together. The
decoder flags a leading zero in a multi-digit field. It combines
that flag with a bytewise check for values above nine, then tests
the whole vector once. Each four-digit group then fits a signed 16-bit lane.
A multiply-add combines adjacent groups without overflow. Tests
compare the vector and scalar readers across field widths, truncations
and single-byte mutations. The scalar parser remains available on every target.

[Three rotations](evidence/prefix-blocks.csv) ran ABC, BCA and CAB
with native O3, synthetic PGO, fat LTO and tuned mimalloc.
A was `cf384af`, B was `04aae71` with revised AVX2 decoding,
and C added a prototype that remembers the last
checked call per compiled signature. All
builds agreed on 2,150 generated controls. Each run accepted 162
exports and rejected 116. All work charges and managed peaks
agreed between A and B. Each column gives a paired change with a
95% Student interval. [Memory samples](evidence/prefix-memory.csv)
combine simultaneously running processes.

| All 278 exports | B − A · AVX2 | C − B · Prefix reuse | C − A · Both |
| --- | ---: | ---: | ---: |
| User instructions (billions) | −1.8077 ± 0.0050 | +1.7208 ± 0.0066 | −0.0869 ± 0.0040 |
| Elapsed (s) | +0.447 ± 4.949 | −1.470 ± 2.652 | −1.022 ± 2.458 |
| Child CPU (s) | +3.05 ± 20.43 | −7.60 ± 9.25 | −4.55 ± 12.41 |
| User cycles (billions) | +0.05 ± 13.08 | +3.31 ± 15.10 | +3.35 ± 13.27 |
| Other host work (CPU-s) | +0.9 ± 35.8 | −4.4 ± 20.8 | −3.5 ± 15.6 |
| Mathlib before proof workers (CPU-s) | −0.29 ± 1.92 | −0.83 ± 1.46 | −1.12 ± 1.22 |
| Peak RSS (GiB) | +0.518 ± 0.939 | −0.269 ± 0.607 | +0.249 ± 1.323 |
| Median RSS (GiB) | +0.109 ± 0.215 | −0.077 ± 0.101 | +0.032 ± 0.314 |

<details>
<summary>When did skipping checks cost more?</summary>

On [standalone Std](evidence/prefix-std.csv), B saved
80.92 ± 0.37 million instructions. C then added
109.99 ± 0.34 million and lowered managed peak by
1.65 MiB. The peak rose by 9.60 MiB on Arena Euler.
The [export totals](evidence/prefix-exports.csv) below are paired
changes in **millions of user instructions**. Both negative projection
controls rejected throughout.

| Export | B − A | C − B | C − A |
| --- | ---: | ---: | ---: |
| Mathlib | −857.613 ± 5.323 | +732.622 ± 7.057 | −124.991 ± 2.743 |
| CSLib | −338.058 ± 0.678 | +351.326 ± 0.150 | +13.268 ± 0.778 |
| Arena Euler | −245.877 ± 0.266 | +23.138 ± 0.356 | −222.739 ± 0.201 |
| Cedar | −116.571 ± 0.124 | +205.446 ± 0.390 | +88.875 ± 0.273 |
| Reachability | −2.534 ± 0.036 | +5.249 ± 0.078 | +2.716 ± 0.092 |
| Std | −80.973 ± 0.241 | +110.061 ± 0.281 | +29.087 ± 0.041 |
| GF3 | −0.074 ± 0.010 | +0.054 ± 0.025 | −0.019 ± 0.018 |
| Applied projection | −0.004 ± 0.001 | +0.013 ± 0.001 | +0.009 ± 0.002 |
| Bad argument | −0.004 ± 0.002 | +0.011 ± 0.001 | +0.007 ± 0.002 |
| Bad projection | −0.005 ± 0.016 | +0.012 ± 0.006 | +0.007 ± 0.011 |

C kept one edge offset per signature after a successful call. An exact
match of the instantiated Pi type, arity and leading argument IDs
justified skipping those domains. The first different argument and
every later one still needed checking. Tests covered different heads
of the same type, changed dependencies under an unchanged proof,
repeated failures after a graph handoff and the full 32-argument mask.

[Separate thread-local counts](evidence/prefix-uses.csv) measured
domain positions in executed signature programs. Each diagnostic
matched the release candidate’s work and memory charges for that
export. The timed measurements had counters disabled.

| Export | Eligible positions | Reused | Share |
| --- | ---: | ---: | ---: |
| Std | 8,032,935 | 1,990,762 | 24.78% |
| Cedar | 10,922,691 | 2,596,742 | 23.77% |
| CSLib | 28,871,337 | 7,476,630 | 25.90% |
| Arena Euler | 18,132,536 | 6,462,940 | 35.64% |
| Mathlib | 66,947,064 | 17,954,754 | 26.82% |

The counts show which checks were avoided. They omit the lookup cost
and say little about the cost of each skipped check. The complete
release used more instructions with prefix reuse, reversing the Std
development result below. We kept only the AVX2 change from this trial.

</details>

<details>
<summary>Did the two builds use the machine differently?</summary>

Separate Proofiler captures show where Mathlib spent its time. Each
column represents **one run**. Scheduling and sampling variability
limit comparisons between the two. The release timings above exclude
these traces.

| Mathlib unless indicated | [AVX2](evidence/vector-trace.csv) | [With prefix reuse](evidence/prefix-trace.csv) |
| --- | ---: | ---: |
| Main thread running before launch (s) | 30.39 | 30.68 |
| Runnable before launch (s) | 8.65 | 8.05 |
| Proof team launch (s) | 39.04 | 38.73 |
| CPU per proof worker (s) | 30.00–31.54 | 31.35–33.86 |
| Time after the last other export (s) | 27.50 | 27.72 |
| CPU per physical core across Arena, both siblings (s) | 135.30–143.09 | 141.30–146.63 |
| CPU shortfall from too few runnable threads, suite upper bound (s) | 34.51 | 25.51 |
| Upper bound on unobserved CPU at exit (ms) | 0.00 | 1.19 |
| LLC miss samples in `eval_new` on proof workers | 1,966 / 4,704 | 1,928 / 4,723 |

In the [release timeline](evidence/vector-phases.csv), 25.28 of
34.51 CPU-seconds with too few runnable threads occurred before the
Mathlib team started. The [largest gap](evidence/vector-gaps.csv) ran
from 31.55 to 34.53 seconds. The three busiest threads belonged to the
Mathlib, Con Leche and Std checkers. From team launch until Mathlib
was the last export, the same shortfall was under one millisecond.
A further 9.23 CPU-seconds accumulated while Mathlib ran alone.
These figures exclude time with runnable work waiting for a processor.

In both [the release](evidence/vector-finish.csv) and [the experiment](evidence/prefix-finish.csv),
Mathlib finished last. The initial thread used over 30 CPU-seconds
before releasing the workers. Even
perfect distribution of the remaining work would leave that delay.
The [release samples](evidence/vector-pebs.csv) and [prototype samples](evidence/prefix-pebs.csv)
point to graph construction. [Release instructions](evidence/vector-instructions.csv)
and [prototype instructions](evidence/prefix-instructions.csv) give
the recorded instruction addresses. Samples may land next to the
access and cannot predict the benefit of removing a particular load.

</details>

## How much work can the reader avoid?

**Three changes saved 15.720 ± 0.002 billion user instructions**
across Arena (1.5724 ± 0.0002%). The resulting reader took
**76.20 ± 0.71 seconds**. The paired change in elapsed time remains uncertain.
The work charges and managed peaks of every export agreed across
all 16 runs. Mathlib finished last each time.

[Four balanced blocks](evidence/dense-blocks.csv) ran ABDC, BCAD,
CDBA and DACB on the pinned 3.1 corpus (`0dd0882`). A is `c3a1ca2`,
B `dd11c5a`, C `d60864d` and D `cf384af`. Each change includes the preceding
ones. We used native O3, synthetic PGO, fat LTO, tuned mimalloc,
automatic proof teams and eight file slots, three in the foreground.
All builds agreed on 2,150 generated controls. Every fresh suite had
162 accepts and 116 rejections.

The table gives successive paired differences ± 95% Student intervals.
[Standalone Std](evidence/dense-std.csv) used the same orders.

| Change | Std (million instructions) | Mathlib (billions) | All 278 (billions) | Elapsed (s) |
| --- | ---: | ---: | ---: | ---: |
| B · Continue through wide captures | −124.52 ± 0.19 | −1.9406 ± 0.0019 | −4.8483 ± 0.0019 | −0.02 ± 3.76 |
| C · Combine neutral costs and flags | −125.04 ± 0.15 | −1.3906 ± 0.0027 | −2.8679 ± 0.0019 | −0.07 ± 2.05 |
| D · Include consecutive binders | −414.05 ± 0.15 | −3.7252 ± 0.0017 | −8.0042 ± 0.0024 | −0.22 ± 1.81 |
| Combined | −663.61 ± 0.20 | −7.0564 ± 0.0023 | −15.7204 ± 0.0022 | −0.31 ± 3.95 |

| All 278 exports | A | D | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 76.51 ± 3.45 | 76.20 ± 0.71 | −0.31 ± 3.95 |
| Child CPU (s) | 563.93 ± 20.22 | 564.50 ± 1.52 | +0.57 ± 21.53 |
| User instructions (billions) | 999.7945 ± 0.0004 | 984.0741 ± 0.0020 | −15.7204 ± 0.0022 |
| User cycles (billions) | 1167.75 ± 4.68 | 1159.91 ± 1.22 | −7.85 ± 5.51 |
| Peak RSS (GiB) | 5.431 ± 0.502 | 5.806 ± 0.311 | +0.374 ± 0.744 |
| Median RSS (GiB) | 3.547 ± 0.028 | 3.588 ± 0.093 | +0.042 ± 0.082 |
| Other host work (CPU-s) | 20.5 ± 7.8 | 19.6 ± 2.2 | −0.9 ± 8.6 |
| Mathlib before workers (CPU-s) | 31.82 ± 2.05 | 31.00 ± 0.83 | −0.82 ± 2.87 |

B alone added 0.031 ± 0.029 seconds on Std and 2.71 ± 1.70
billion cycles across Arena. D compared with C changed suite cycles
by −5.82 ± 6.26 billion. The combination reduced cycles relative to A.

[Simultaneous RSS](evidence/dense-memory.csv) depends on which
processes overlap. In block two, A peaked while checking CSLib, Cedar
and Mathlib, but D peaked later with Mathlib, Con Leche and Init.
In block three a concurrent magma test contributed about 630 MiB
to D’s peak. The paired changes in the largest observed per-process
high-water marks were −0.058 ± 0.083 GiB for Mathlib, −0.006 ± 0.027
for CSLib and +0.042 ± 0.134 for Arena Euler. These intervals leave
the memory effect unresolved. Samples about 100 ms apart can miss
short peaks.

Build D used 483.3117 ± 0.0014 billion user instructions
on Mathlib, or 80.5519 ± 0.0002 virtual seconds at six billion per
second. This is the archived input. It cannot establish a ranking
on the format 3.2 export.

<details>
<summary>Which exports changed?</summary>

[Per-export counts](evidence/dense-exports.csv) sum to the suite total
in every run. Both negative projection controls still rejected.

| Export | D − A (million user instructions) |
| --- | ---: |
| Mathlib | −7056.44 ± 2.28 |
| CSLib | −2674.12 ± 0.55 |
| Arena Euler | −2158.65 ± 0.24 |
| Cedar | −1154.41 ± 0.17 |
| Reachability | −20.67 ± 0.02 |
| GF3 | −0.91 ± 0.03 |
| Applied projection | −0.13 ± 0.01 |
| Bad argument | −0.13 ± 0.00 |
| Bad projection | −0.13 ± 0.01 |

</details>

<details>
<summary>Where did Mathlib spend its time?</summary>

In a separate [Proofiler trace](evidence/dense-trace.csv) of D, Mathlib
launched its proof team at 36.85 seconds. Its main thread ran for
30.17 seconds and spent 6.68 seconds runnable. The eight workers then
used 30.65–32.48 CPU-seconds each. The [last other check](evidence/dense-finish.csv)
finished about 27 seconds before Mathlib. The trace accounts for three
censored exits with an upper bound of 9.37 ms of unobserved CPU time.

Of [4,676 sampled last-level cache misses](evidence/dense-pebs.csv)
in Mathlib workers, 2,001 landed in `eval_new`. The
[sampled instruction addresses](evidence/dense-instructions.csv) include the probe
for an existing value under the current bindings. This identifies a
place to investigate. It does not show how many cycles a different
representation would save. Trace observations come from one run.

</details>

<details>
<summary>What changed in the reader?</summary>

The [reader](../../src/decode/primitive_decode/typed.rs) writes
applications into their final [rows](../../src/syntax/expressions.rs).
The reservation can include only slots backed by existing capacity,
scratch allowance and remaining work. Each child must precede its
parent. The reader commits exactly the successful prefix and leaves the
first refused record at its original line for ordinary admission.

* **Wide bindings.** The high bits of a depth can encode a range of
  bindings. Decode both depths before comparing them. A range alone
  needs no extra operand or new reservation.
* **Neutral costs.** The two operands already have byte codes. Leave
  space for a carry, add the codes and look up the final flags and
  cost in a 1 KiB table. A test checks all 512 × 512 input header pairs.
* **Mixed records.** Continue through Pi and lambda records that store
  their body inline. Check the name against the imported prefix and
  account for internally generated quotient names. A body more than
  16 slots back still needs an extra operand.

These changes keep the original 16-byte layout. Admission and
publication remain ordered on one thread. Parallel decoding into
separate pages remains an open experiment.

</details>

<details>
<summary>Why keep the metadata and process mixed records together?</summary>

[Native O2 trials](evidence/dense-parsing.csv) screened alternatives
before the full release runs. Each cell gives the paired change in
millions of user instructions on Std ± a 95% Student interval. The CSV
includes elapsed time, cycles, CPU service, memory, work charges and
the binary and input hashes. Four variants ran in four balanced blocks.
Three variants used ABC, BCA and CAB.

| Trial | Change from A | Million instructions |
| --- | --- | ---: |
| read97 | B · Walk binary operands together for universe summaries | +10.14 ± 0.17 |
| read97 | C · Probe adjacent masks on a collision | −2.12 ± 0.04 |
| read97 | D · Keep wide ranges in the span | −143.27 ± 0.14 |
| neutral98 | B · Combine costs and flags by table | −173.93 ± 0.11 |
| neutral98 | C · Use arithmetic | −38.94 ± 0.11 |
| neutral98 | D · Omit the metadata | +111.35 ± 0.16 |
| mixed99 | B · Admit a run across binders | −455.25 ± 0.13 |
| mixed99 | C · Fast individual binders | −101.18 ± 0.09 |

The first two trials use the unchanged source as A. The other two
parser trials, mixed99 and words100, use the wide reader as A. Dropping
the metadata raised managed peak by 39.20 MiB in every block. The
evaluator uses those bits to decide which terms to delay. Faster
individual binder admission captured only part of the savings from
sharing the reservation.

The separator checks in words100 B saved 73.46 ± 0.26 million
instructions but added 0.136 ± 0.104 seconds. Handling longer decimal
fields in C saved 10.27 ± 0.27 million. These were screens on Std.
Mathlib has more nine-digit IDs.

</details>

<details>
<summary>Would placing related declarations together save work?</summary>

[One native O2 executable](evidence/dense-placement.csv) compared four
policies on Std. We used up to two child IDs each from a proof and its
statement. Two distinct shared edges had to point to the same lane.
This is a cheap signal of shared syntax. It does not establish a
dependency between declarations or justify skipping a check.

Across four balanced blocks, discovering possible moves without acting
on them added 36.86 ± 0.07 million instructions over the original.
Restricting moves to ones that narrowed the estimated load range
moved 33 jobs and recovered 15.58 ± 0.15 million relative to discovery.
Lifting the load restriction moved 1,136 jobs. The net cost was still
19.16 ± 0.04 million instructions. Its elapsed change was
−0.186 ± 0.087 seconds. A larger-library comparison would have to
establish whether that timing gain generalizes.

[Reusing an existing match](evidence/dense-evaluator.csv) between two
job statements avoided the extra syntax walk. In project101 D, grouping
a consumer with that earlier job reduced managed peak by 31.94 MiB in
each block but added 58.27 ± 0.14 million instructions. The production
planner remains unchanged.

</details>

<details>
<summary>What else changed how much the evaluator did?</summary>

In the [O2 evaluator comparisons](evidence/dense-evaluator.csv),
requesting a judgment without first interning the whole application
(eval97 C) saved 50.53 ± 0.03 million instructions on Reachability.
It added 2,230.86 ± 0.39 million on Std and 2,793.64 ± 0.48 million
on Cedar. Std's managed peak fell by 70.01 MiB in every block while
Cedar's rose by 33.29 MiB. The comparison paid for any later requests
for values initially omitted. Passing common domains into proof
comparison (B) also cost more on all three.

On Std, the check-only path with compiled calls (call98 B) kept IDs
for arguments still needed after checking. That variant added
1,473.17 ± 0.19 million
instructions. Borrowing a frame in C added 246.49 ± 0.14 million.
Remembering two formal parameter IDs per universe instance
(param98 D and param99 C) saved 5.78 ± 0.10 million on Std and
47.37 ± 0.65 million on CSLib, where managed peak rose by 2.08 MiB.

We also compared two ways to recognize an existing universe
substitution. One forwarded an exact list of one or two parameters.
The other looked for an existing constant with the same owner and
ordered canonical arguments.

| Change in millions of instructions | Std (project101) | CSLib (project102) |
| --- | ---: | ---: |
| B · Forward matching arguments | −12.29 ± 0.09 | −92.39 ± 0.16 |
| C · Look up the constant first | −49.11 ± 0.10 | −1,743.02 ± 0.55 |

The second approach left work and managed capacity identical on
both inputs. These screens used the evaluator before the reader
changes. Their deltas cannot be added to the release results.

</details>

<details>
<summary>When did doing less eager work cost more?</summary>

We [tested three changes](evidence/dense-demand.csv) to typed
substitutions in four balanced blocks on Std (fuse106). Original proof
applications retained their obligatory argument checks. Each build
agreed on 1,758 generated cases.

| Cumulative change from A | Million instructions | Managed peak (MiB) |
| --- | ---: | ---: |
| B · Skip lambda inputs absent from the residual body | −51.35 ± 0.08 | −1.53 |
| C · Also select a field from a literal constructor | −29.00 ± 0.10 | −1.50 |
| D · Also execute a known selector before constructing a call | +1,420.14 ± 0.04 | +6.07 |

Managed capacities were identical across repetitions of each arm.
B's elapsed change was +0.084 ± 0.216 seconds. The additional early
selections lost some or all of the instruction savings. D added
0.138 ± 0.088 seconds. The trial does not distinguish probe overhead
from loss of sharing and changes in subsequent reductions.

A [read-only count](evidence/dense-shapes.csv) of short, open typed
applications found 1,334,131 repeats in 1,864,315 flat calls on Std.
The per-worker table had 8,192 slots keyed by the same syntax row
and universe instance. A repeat may still have different bindings.
In three rotated blocks (link103), replaying the template with
fresh bindings added 36.31 ± 0.13 million instructions and 4.16 MiB
of managed peak. Restricting replay to flat templates added
272.23 ± 0.21 million instructions and 4.22 MiB.

</details>

<details>
<summary>Which other ideas survived the first comparison?</summary>

[Four focused trials](evidence/dense-additional.csv) used native O2
on Std. The AVX2 trial used the reader with wide captures as its
reference. The other three used the original evaluator. Values are
paired changes in millions of user instructions ± 95% Student intervals.

| Trial | Change from A | Million instructions |
| --- | --- | ---: |
| env104 | B · Encode consecutive parent links | +374.31 ± 0.06 |
| env104 | C · Also skip a fully consecutive chain | +530.74 ± 0.11 |
| env104 | D · Skip consecutive parts of a chain | +293.53 ± 0.19 |
| vector105 | B · Check digit range and leading zeros together | −64.69 ± 0.19 |
| vector105 | C · Also pack four-digit groups into 16-bit lanes | −80.99 ± 0.09 |
| prefix107 | B · Reuse the longest checked argument prefix per compiled signature | −173.53 ± 0.18 |
| prefix107 | C · Reuse only when all but the last match | +73.82 ± 0.11 |
| prefix107 | D · Find the common prefix and still check every argument | +106.97 ± 0.28 |
| residual108 | B · Resume an uncompiled call before its last argument | +20.32 ± 0.10 |
| residual108 | C · Resume before its last two arguments | −4.00 ± 0.14 |
| residual108 | D · Also index B by the first argument | +17.98 ± 0.21 |

Each four-way trial used four balanced blocks. The vector trial
used three rotations. Vector C and prefix B changed elapsed time by
−0.036 ± 0.344 and +0.122 ± 0.397 seconds respectively. Prefix B cut
managed peak by 1.65 MiB in every block. The separate 1,024-slot table
for uncompiled calls had a much smaller benefit in its best variant.

[Counting actual lookups](evidence/dense-distances.csv) explains a
constraint on the parent-link idea. Just 1,145,196 of 8,570,500 walks
of length 2–7 and 82,897 of 6,103,298 longer walks on Std could skip
the entire chain. The final bin includes all distances of 16 or more.

A [comparison diagnostic](evidence/dense-uses.csv) examined literal
binder lists with at most 15 arguments. It identified static proofs and
arguments absent from the body, tracing which earlier arguments their
types still needed. This follows the dependency analysis in
[Lean.jl](https://github.com/tani/Lean.jl/blob/189235ab9ef1a1b41e140de1042f64a6acd03eea/src/convert.jl#L518-L703).
The union of graph steps under those comparisons covered 2.28% of Std
and 1.56% of Cedar, counting nested work once. Excluding positions
already known to the checker left 2.20% and 1.51%. These are coverage
counts from one run per input. An actual implementation would still
need to establish equality of the required types.

The [follow-up on skipped lambda operands](evidence/dense-beta.csv)
used four pairs per case. It saved 117.98 ± 0.02 million instructions
on Reachability, 78.02 ± 0.26 million on Cedar and 34.17 ± 0.17 million
on Arena Euler. Managed peak rose by 9.27 MiB on Cedar and 11.92 MiB
on Euler. GF3 added 1.28 ± 0.01 million instructions. Both negative
projection cases rejected. We left this change out.

</details>

<details>
<summary>Did the universe lookup still help after release optimization?</summary>

We built a lookup for a known constant with one or two universe
arguments. It still checked visibility and arity, resolved the exact
owner and compared all canonical levels in order. A successful lookup
avoided interning the substitution. A miss still interned the levels
before publishing a value. The candidate passed the 2,150 generated
controls, including the cases run on the reader. We also tested
distinct owners, failure and retry, and retention across epochs.

The [O2 results](evidence/dense-evaluator.csv) for project101 and
project102 above motivated the trial. We repeated it on the new
reader, with native O3, synthetic PGO and fat LTO.
[Standalone Std](evidence/tuple-std.csv) used **35.0 ± 0.1 million
more** instructions. [Four pairs](evidence/tuple-blocks.csv) on
Intel and [four blocks per workload](evidence/tuple-zen.csv) on
Zen 3 compared the candidate with `cf384af`. Values are candidate
minus reference, with 95% Student intervals.

| Workload | Instructions (billions) | Elapsed (s) | Peak RAM (GiB) |
| --- | ---: | ---: | ---: |
| Intel Arena | +1.9923 ± 0.0027 | +0.717 ± 2.594 | −0.173 ± 0.691 |
| Zen 3 Arena, automatic | +1.918 ± 0.460 | −0.043 ± 0.184 | +0.028 ± 0.544 |
| Zen 3 Arena, eight per proof | +1.622 ± 0.279 | −0.109 ± 0.344 | −0.055 ± 0.423 |
| Zen 3 Navier–Stokes | +0.965 ± 0.535 | −0.037 ± 0.120 | +0.019 ± 0.046 |

The Intel [export totals](evidence/tuple-exports.csv) include
+1.3429 ± 0.0027 billion on Mathlib and +0.4555 ± 0.0004 billion on CSLib.
All checks kept their verdicts and resource charges. The
[simultaneous RSS samples](evidence/tuple-memory.csv) leave the RAM
effect unclear. The development and release comparisons differ in
both build settings and reader code. They do not isolate the cause
of the reversal. We dropped the candidate. The Windows CSV identifies
it by the digest of its build inputs.

</details>

## Earlier release comparisons

On `c3a1ca2`, 80 CPU-seconds at the observed execution rate would
have allowed 141.52 ± 3.37 billion instructions. Reaching ten seconds
at that rate required removing 85.85 ± 0.34% of the instructions.

**The previous release took 76.26 ± 2.64 seconds.** From `62c8215` to
`c3a1ca2` the five changes saved **22.727 ± 0.011 billion user
instructions**, including 11.277 ± 0.011 billion on Mathlib. We summed
the paired changes in the [first four blocks](evidence/pipeline-blocks.csv)
and [next three](evidence/signature-blocks.csv) through the common
`76adc1e` build. Adding both 97.5% Student interval half-widths gives
a conservative 95% interval for each sum. The paired timings leave the
wall-clock effect uncertain. CSLib’s managed peak rose
20.07 MiB across the two batches.

## When can we skip building the expected type?

**Two changes saved 5.11 ± 0.01 billion user instructions.** The
elapsed change was −0.49 ± 4.41 seconds. The instruction savings
are clear. The timing effect remains uncertain on this host.

[Match a flat signature](../../src/check/environment/kernel/dag/program.rs)
against the verified argument type, using the already checked arguments
and the linked universe instance. This adapts the ideas in
[rpylean](https://github.com/Julian/rpylean/blob/a2ce252/rpylean/_kernel/_pateq.py#L59-L94)
and [Diesis](https://github.com/michaelreaton/Diesis/blob/41071dc/src/Diesis.Core/ValueChecker.Infer.cs#L1178-L1219).
The head, arity and every operand must agree exactly. Fresh lambdas
still use their expected type. A lambda head still beta-reduces. A
miss goes through construction and ordinary conversion.

[Three blocks](evidence/signature-blocks.csv) ran ABC, BCA and CAB with
the same release settings and pinned 3.1 exports as the previous
experiment. All nine checks of the suite gave 162 accepts and 116
rejections. A is `76adc1e`, B `3f9f222` and C `c3a1ca2`. Each change includes
the previous ones. Figures give paired changes ± 95% Student intervals.
The [separate Std runs](evidence/signature-std.csv) used the same order.

| Change | Std (million instructions) | Mathlib (billions) | All 278 (billions) | Elapsed (s) |
| --- | ---: | ---: | ---: | ---: |
| B · Match flat signatures | −79.78 ± 0.13 | −0.6136 ± 0.0021 | −1.2361 ± 0.0023 | −1.25 ± 4.20 |
| C · Skip exact universe identities in signatures | −87.93 ± 0.03 | −2.1601 ± 0.0047 | −3.8765 ± 0.0057 | +0.76 ± 3.72 |
| Combined | −167.71 ± 0.14 | −2.7737 ± 0.0049 | −5.1125 ± 0.0053 | −0.49 ± 4.41 |

| All 278 exports | A | C | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 76.75 ± 3.86 | 76.26 ± 2.64 | −0.49 ± 4.41 |
| Child CPU (s) | 566.69 ± 17.90 | 565.22 ± 13.41 | −1.47 ± 21.10 |
| User instructions (billions) | 1004.9083 ± 0.0015 | 999.7957 ± 0.0059 | −5.1125 ± 0.0053 |
| User cycles (billions) | 1170.77 ± 3.44 | 1166.50 ± 7.49 | −4.27 ± 9.01 |
| Peak RSS (GiB) | 5.487 ± 0.254 | 5.350 ± 0.784 | −0.137 ± 0.661 |
| Median RSS (GiB) | 3.551 ± 0.024 | 3.533 ± 0.092 | −0.018 ± 0.114 |
| Other host work (CPU-s) | 20.3 ± 17.0 | 17.2 ± 5.8 | −3.1 ± 12.4 |
| Mathlib prelaunch CPU (s) | 32.34 ± 2.80 | 32.19 ± 1.40 | −0.14 ± 3.04 |

The combined build used 490.3692 ± 0.0053
billion instructions on Mathlib, or 81.7282 ± 0.0009 virtual seconds
at six billion user instructions per second. Mathlib finished last in
all nine runs. The comparison uses the pinned Arena snapshot
`0dd0882`. A comparison on format 3.2 would require a new Mathlib run.

The [universe change](../../src/check/environment/kernel/dag/typing.rs)
reuses the typed identity for a formed signature only when one or two
actual parameters exactly match their formals in order. The constant
retains its actual levels for visibility, arity, equality and reduction.
All three builds agreed on 2,150 generated cases. On the pinned suite
107 work or capacity reports differed between A and C. Each
build reproduced its own reports across blocks. Managed changes were
−7.41 MiB on Mathlib, −3.43 on CSLib, −10.60 on Euler and
−0.39 on Std. These capacity charges are distinct from sampled RSS.

<details>
<summary>What changed on the library and stress controls?</summary>

These [per-export instruction changes](evidence/signature-exports.csv)
include the full cost through the final report. All changes are in
millions of user instructions. Each row uses the same three blocks
as the end-to-end estimate above.

| Export | Matcher | Universe identity | Combined |
| --- | ---: | ---: | ---: |
| Mathlib | −613.58 ± 2.13 | −2160.11 ± 4.69 | −2773.69 ± 4.88 |
| CSLib | −270.95 ± 0.55 | −995.41 ± 1.46 | −1266.36 ± 0.91 |
| Arena Euler | −88.78 ± 0.19 | −336.93 ± 0.17 | −425.70 ± 0.17 |
| Cedar | −87.95 ± 0.09 | −135.22 ± 0.17 | −223.18 ± 0.13 |
| Std | −79.67 ± 0.36 | −88.06 ± 0.28 | −167.73 ± 0.31 |
| Reachability | −2.82 ± 0.01 | −5.04 ± 0.02 | −7.86 ± 0.01 |
| GF3 | +0.437 ± 0.149 | −0.486 ± 0.034 | −0.049 ± 0.122 |
| Projection | 0.000 ± 0.004 | −0.012 ± 0.007 | −0.012 ± 0.009 |
| Projection, invalid result | −0.002 ± 0.008 | −0.013 ± 0.008 | −0.015 ± 0.002 |
| Projection, bad argument | 0.000 ± 0.005 | −0.012 ± 0.011 | −0.013 ± 0.008 |
| All others | −92.74 ± 0.39 | −155.19 ± 0.12 | −247.93 ± 0.47 |

</details>

On Mathlib the [reference diagnostic](evidence/signature-positions.csv)
recorded 117,436,936 graph argument checks. Of those,
92,541,705 returned exactly the expected type,
21,340,295 succeeded with distinct IDs,
3,504,879 checked a fresh lambda directly and
50,057 stopped with an error in the graph attempt.
A stopped attempt can still be resolved elsewhere in the checker.
These counts cover graph argument positions only. The [older comparison with nano](PERFORMANCE-DISCOVERY.md)
used different counters.

In [B's diagnostic](evidence/signature-probes.csv), the direct matcher
discharged 7,345,426 Mathlib domains with a verified
type already available and 4,987,461 more after inference.
It also matched 1,339,552 result applications. Each diagnostic
ran once and matched its release's verdict, work and managed peak.
The optimized timings exclude instrumentation.

<details>
<summary>How much work did the checker already avoid?</summary>

We compared the [same compiled plans](evidence/signature-pilots.csv)
in four balanced blocks on seven exports with native O2. The reference
already tested an available verified type or result hint **after**
resolving the operands into a temporary array. The eager control
always constructed the expected application. The first prototype
matched the available hint directly against the program. The second
also inferred previously unchecked non-lambdas before trying a match.

| User instructions saved, millions | Direct vs reference | Infer first vs reference | Infer first vs eager |
| --- | ---: | ---: | ---: |
| Cedar | 132.30 ± 0.12 | 266.79 ± 0.23 | 393.94 ± 0.16 |
| Arena Euler | 311.60 ± 0.18 | 389.85 ± 0.16 | 730.90 ± 0.14 |
| Reachability | 3.57 ± 0.03 | 7.010 ± 0.004 | 9.03 ± 0.04 |

The infer-first prototype added 0.31 ± 0.06 million instructions on
GF3 against the reference. The positive projection test still passed,
both negative variants still rejected and all three changes in
instruction counts were within 0.01 million of zero on average.

In a second test, three rotated blocks compared the same reference
with two broader searches. Walking uncompiled application syntax
added 258.08 ± 0.43 million instructions on Cedar and 2,216.11 ± 0.95
million on Euler. Walking nested programs backwards added 98.97 ± 0.36
and 120.81 ± 0.48 million respectively. Neither search shipped.

</details>

<details>
<summary>Where did the workers spend their time?</summary>

Mathlib [finished last](evidence/signature-finish.csv) in a separate
[Proofiler recording](evidence/signature-trace.csv) of C. Its reader
ran for 31.11 seconds and was ready for 7.65 seconds before
the proof team started. The eight workers then used 30.15–31.64
CPU-seconds each. The busiest exceeded the mean by 0.56
CPU-seconds. Across the suite the physical cores each delivered
136.8–140.9 logical CPU-seconds summed across both hardware threads.

The checker left 42.19 CPU-seconds unused out of 598.70.
For 33.26 of those CPU-seconds it had too few runnable threads.
The exit uncertainty bound was 2.09 ms. This is one diagnostic
run. It cannot establish a speedup.

The largest group of Mathlib worker [sampled L3 misses](evidence/signature-pebs.csv)
was in `eval_new` (1,929 of 4,636 samples). The
[corresponding machine instructions](evidence/signature-instructions.csv)
identify loads worth tracing. A sample count alone does not tell us
how long those loads stalled the processor.

</details>

<details>
<summary>Did following a producer save work?</summary>

The [Std scheduling pilots](evidence/signature-planning.csv) used native
O2 on `76adc1e`. The same binary handled every
arm within a study. We followed the function of an application and
the body of a lambda, let or metadata node. A head constant counted
only if it resolved to a visible earlier job. This identified 66,535
producer references across 91,157 jobs. It samples a single
dependency per consumer. Every policy kept the proof's visibility
frontier, the reflection schedule and source order within a worker.

In four balanced blocks, discovering the dependencies and reconstructing
the original lanes cost 73.00 ± 0.10 million user instructions. Following
the producer moved 52,679 jobs. This saved 199.42 ± 0.17 million
instructions and 203.89 MiB of managed capacity versus the original,
but elapsed time rose 0.55 ± 0.20 seconds from 4.09 ± 0.18. The heaviest
of eight lanes held 38.0% of estimated work. Limiting each lane's weight
to the original maximum plus the largest indivisible job moved 29,788
jobs and added 775.93 ± 0.10 million instructions.

Three more rotated blocks grouped consumers before partitioning by
weight. Grouping by the root producer’s namespace added 37.35 ± 0.10
million instructions. Grouping by its source position added
505.50 ± 0.14 million. Peak RSS fell 147 ± 29 and 127 ± 20 MiB respectively.
The elapsed changes of +0.39 ± 0.70 and +0.23 ± 0.58 seconds were
unresolved. The checker keeps the existing planner. These experiments
leave full dependency scheduling open, including the remaining operands
and common type dependencies.

</details>

<details>
<summary>Can a known result sort simplify proof irrelevance?</summary>

The [result-sort pilots](evidence/signature-sorts.csv) used four balanced
Std blocks on native O2. A worker stored the literal Pi arity and
distinguished a terminal zero from a successor. All other levels
remained unknown. Only a matching, already typed application could
use the classification in conversion or a projection premise.
Each build agreed on 1,758 generated cases.

Classifying on first use by a worker’s constant table added
55.57 ± 0.07 million instructions. Waiting for a proposition query
added 22.18 ± 0.10 million. Trying it only on a type cache miss added
5.67 ± 0.10 million and changed elapsed time by −0.08 ± 0.21 seconds.
We left the checker unchanged. Other encodings and classification
once per declaration across workers remain untested.

</details>

<details>
<summary>How much of a page can the reader finish independently?</summary>

**Only six of 3,902 later full pages** in Mathlib’s
[consecutive application runs](evidence/signature-runs.csv) could finish
without a child from an earlier page in the run. The reader admitted
84,150,547 rows this way. Of these, 66,597,116 used the immediately
preceding expression. Each page here means 256 rows of 16 bytes,
counted from the start of each run. Incomplete pages and the first
page in each run are excluded from the six and the 3,902. The
`directly_ready_later` column checks just the two direct children.
Completing a whole page requires this check to pass for every row.

Allowing individual rows to finish changes the picture. We replayed
[the real expression edges](evidence/signature-pages.csv) of all syntax
kinds, grouping eight pages per batch. A row can finish if each child
precedes the batch or is already finished on the same page. A blocked
child blocks its parents too. Count only ready rows outside the first
page of each batch, including partial pages. Percentages use **all**
expression rows as denominator.

| Export | Independent later pages in application runs | Ready rows, stop at each declaration | Ready rows, allow lookahead |
| --- | ---: | ---: | ---: |
| Std | 0 of 200 | 16.8% | 57.5% |
| Cedar | 0 of 257 | 21.5% | 57.3% |
| Arena Euler | 2 of 1,936 | 26.9% | 52.7% |
| CSLib | 0 of 411 | 16.2% | 59.5% |
| Mathlib | 6 of 3,902 | 21.2% | 55.5% |

On Mathlib, restarting batches at each non-syntax callback leaves
22,696,994 rows for helpers. Keeping batches aligned across callbacks
raises that to 59,375,627. In both cases we assumed that names,
levels and page boundaries were available. The replay excludes parsing,
synchronization and allocation costs. It does not allow a worker to
publish a declaration early. The design worth timing is mixed pages
with ordered completion of blocked rows. No parallel reader shipped.

</details>

<details>
<summary>Which work returns after a graph reset?</summary>

The [diagnostics](evidence/signature-diagnostics.csv) ran once per listed
export. Verdict, charged work and managed peak matched the
uninstrumented `c3a1ca2` release each time. These counts are specific to
the listed inputs and separate from measured instructions and timings.

[Closed reductions](evidence/signature-recurrence.csv) were tracked
within a worker. When a graph first built a value from a closed
source with no universe parameters, we recorded its expression ID and
whether the read was original or a typed template. For each
completed weak-head reduction that changed the value, we compared
the source key with its last observation on that worker. A repeat
required a different graph. We tracked the output key when available.
The `union_steps` column counts nested reductions once within
a group. The `steps` columns in both reduction and compilation data
give inclusive costs, which can overlap.

Across the eight Mathlib workers, 48 attempts began with an empty graph.
Successful uncached weak-head requests covered 1,078,900,208 logical
steps. Reductions that changed a value with a tracked input covered
17,623,487 steps.
Repeated inputs covered 4,027,151 steps (0.37%). Repetitions with
matching input and output keys covered 531,877 (0.05%). Restricting
those pairs to prior costs of at least 1,024 steps left five requests
and 3,352 steps. No such pair recurred on Std or CSLib. This narrow
policy would reach little of the work on these inputs. The diagnostic
misses generated roots without a source witness, builds through the
overflow index, alternative names for shared values, other reduction
paths and reuse between workers.

[Compilation](evidence/signature-compiles.csv) recurred much more
frequently. We grouped successful programs by body expression,
program kind and input count. Of 3,034,162 Mathlib compilations,
2,352,093 followed a compilation of that key in the same worker graph
with a different universe instance. Another 356,794 followed one in a
different graph on the same worker. That made it worth separating
the syntax of the program from the graph IDs of its closed operands.

We [tested that split](evidence/signature-linking.csv) in three
rotated native O2 blocks. A was unchanged. C kept the last syntax
plan at each of 2,048 positions per worker, probed it and compiled
again. B used a hit after matching the body, kind and compatible
arity. B evaluated closed source operands in compilation order under
the current instance and filled in the binder levels. Plans containing
a projection stayed local to their graph. All three builds agreed
on 1,758 generated cases.

The first three columns give changes in millions of user instructions.
The last gives the change in elapsed seconds. Each ± is the paired
95% Student interval.

| Input | Keep and probe, C − A | Use on hit, B − C | Net, B − A | Time, B − A (s) |
| --- | ---: | ---: | ---: | ---: |
| Std | +50.55 ± 0.31 | −42.99 ± 0.23 | +7.56 ± 0.40 | −0.067 ± 0.348 |
| Arena Euler | +167.29 ± 0.03 | −193.75 ± 0.23 | −26.46 ± 0.21 | −0.140 ± 0.718 |
| CSLib | +561.34 ± 0.79 | −703.57 ± 0.60 | −142.23 ± 0.19 | −0.179 ± 1.557 |

In a [separate diagnostic](evidence/signature-recompiled.csv) on
Std, Euler, CSLib and Mathlib we attempted fresh compilation for
all 1,556,081 candidate hits. All 1,556,012 completed plans matched
the cached syntax, including operand positions and compiler step counts. The
[remaining 69 attempts](evidence/signature-interrupts.csv) stopped
one step past the local work allowance. These included one on Euler,
20 on CSLib and 48 on Mathlib.

**When the checker charges work matters.** B debited the entire
syntax walk before resolving any operands. It charged five extra
work units on Euler and 4,363 on CSLib, where managed peak also
rose 32 KiB. In a [fourth build](evidence/signature-ordered.csv)
we recorded the cumulative syntax steps before each closed operand
and charged them in that order. At a budget boundary we
charged one step at a time. A fresh check of each of the four exports then reproduced
the release verdict, charged work and managed peak.

This version remains experimental. The timed prototype saved less
than 0.1% of instructions on each larger input and added work on Std.
The ordered variant has no timing result. Both versions assume one
input per process and allocate the thread-local table outside the
managed budget. A production version would need input-scoped
ownership, charged storage and checks at depth and work boundaries.

</details>

## What did vector decoding and smaller application keys save?

**The combined build saved 17.6141 ± 0.0021 billion user instructions.**
Across [four full blocks](evidence/pipeline-blocks.csv), Mathlib saved
8.5029 ± 0.0025 billion, CSLib 2.1903 ± 0.0005 and Arena Euler
2.9301 ± 0.0002. All 16 runs gave 162 accepts and 116 rejections.

| Change from previous build | [Std](evidence/pipeline-std.csv), million saved | Suite, billion saved | Suite time change (s) |
| --- | ---: | ---: | ---: |
| B · Locate three decimal fields together with AVX2 | 220.23 ± 0.18 | 4.9988 ± 0.0024 | −1.24 ± 5.27 |
| C · Skip unused bindings in wide application keys | 227.65 ± 0.08 | 8.3782 ± 0.0032 | +1.30 ± 3.12 |
| D · Fold the key while resolving short calls | 143.11 ± 0.28 | 4.2370 ± 0.0031 | −1.49 ± 4.58 |

A is `62c8215`, B `b33c2d1`, C `0f5f5ee` and D `76adc1e`. We ran ABDC, BCAD,
CDBA and DACB on both workloads. The Intel i5-10210U ran native O3,
synthetic PGO, fat LTO, tuned mimalloc and automatic proof teams. The
suite used three foreground file slots. Both user-mode counters had
100% coverage. Intervals are 95% Student intervals on means or on
differences within blocks. They describe these binaries under the
observed load. Each build passed 2,150 additional generated cases.

| All 278 exports | A | D | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 80.39 ± 6.91 | 78.96 ± 2.74 | −1.42 ± 5.97 |
| Child CPU (s) | 580.91 ± 15.55 | 572.50 ± 6.38 | −8.41 ± 12.45 |
| User instructions (billions) | 1022.5205 ± 0.0015 | 1004.9064 ± 0.0008 | −17.6141 ± 0.0021 |
| User cycles (billions) | 1200.19 ± 8.94 | 1174.78 ± 4.49 | −25.41 ± 10.36 |
| Peak RSS (GiB) | 5.655 ± 0.597 | 5.691 ± 0.298 | +0.036 ± 0.671 |
| Median RSS (GiB) | 3.591 ± 0.066 | 3.555 ± 0.032 | −0.036 ± 0.059 |
| Other host work (CPU-s) | 36.1 ± 38.2 | 31.9 ± 11.7 | −4.2 ± 35.0 |
| Mathlib prelaunch CPU (s) | 32.83 ± 1.36 | 32.84 ± 0.66 | +0.02 ± 1.10 |

**The main memory tradeoff was in CSLib.** Managed peak fell 16.20 MiB
in Mathlib and 14.98 MiB in Std but rose 23.50 MiB in CSLib. These
changes repeated exactly with C. The decoder and the short call change
left all 278 work and capacity reports unchanged.

A [separate CSLib diagnostic](evidence/pipeline-peaks.csv) toggled only
the wide key. The fixed charge was 994,177,372 bytes in each run. The
eight worker peaks account for the rest. The worker starting at job
5,933 peaked at job 121,433 in A and 211,863 in D. That one worker
added 28.52 MiB, while all others together saved 5.02 MiB. The final
reservation that set a new high in D was only 256 bytes. Its caller
alone does not explain the increase.

In the [CSLib heap snapshots](evidence/pipeline-heap.csv) that worker
used a 40 MiB source table at job 121,433 in the reference
and 20 MiB with the narrower key. At job
211,863 the new build had 8,391,560 edges in its graph, 2,952 beyond
the 32 MiB boundary. Edge capacity there was 64 MiB. These are
end-of-attempt snapshots. That worker did not produce a corresponding
reference snapshot for the second job. The worker peaks show the
overall effect, but the snapshots alone cannot assign all of the
difference to that one allocation.

<details>
<summary>Which repeated computations were safe to remove?</summary>

In a [separate baseline diagnostic](evidence/pipeline-contexts.csv) on
Mathlib, 64,882,288 of 240,280,428 completed graph builds returned a
previously seen result for the same source expression. Only 23,384,607
repeated both the input key and its last result. Another 28,411 used
the same key and produced a different graph ID. The diagnostic recorded
IDs without serving hits. A repeated ID by itself cannot justify
reusing a judgment.

The strongest clue was in original applications without a short binding
mask. Of 3,872,926 builds, 1,751,773 repeated a result and 1,749,986
of those changed the binding key. **Use syntax to prove which bindings
can matter.** An application introduces no binder. Both children use
the same coordinates, so a conservative first read is the minimum
of their lower bounds. A child with unknown support forces that bound
back to zero.

C stores both ends when they fit in the existing 16 bytes. Within the
64-entry lexical display it uses the single value or the ancestor past
the unused bindings as the key. Misses still evaluate the original
expression. Beyond the display it keeps the full environment key to
avoid a linear walk on a warm hit. Metadata and free locals also keep
the full key.

The diagnostic covers successful direct-cache misses, excluding the
protected table. It resets at graph retirement. Each comparison uses
the last result at a key or the last key for a source and result. The
binding and instance counts can overlap. Step counts exclude nested
repeats in the same category except in `nested`, which includes all
descendants. These are operation counts from one pass per export.
Work and managed peaks matched the reference.

</details>

<details>
<summary>How did the alternatives compare?</summary>

[Exploratory Std trials](evidence/pipeline-pilots.csv) used native O2
builds. Each experiment ran four blocks. Brackets give 95% intervals
for relative changes from paired log ratios. Each group has its own
control. The intervals exclude variation across builds.

* On [1,048,576 consecutive application records](evidence/pipeline-apps.csv),
  finding two commas and the line feed together saved 19.980 ± 0.001
  user instructions per record across eight pairs. Inserting a bound
  variable every twelfth record still saved 20.526 ± 0.001 per
  application. The vector path checks widths, digits, punctuation and
  leading zeroes before accepting a line.
* Grouping context entries by expression and universe alone increased
  instructions by 2.9633% [2.9632, 2.9635] and raised managed peak by
  7.47 MiB. Comparing selected bindings on a miss raised instructions
  by 4.1166% [4.1163, 4.1169] versus the original placement. Limiting
  grouping to masks with several bindings still added 4.1945%
  [4.1942, 4.1949]. C keeps the original address function.
* Retaining decoded spines added 0.1574% [0.1572, 0.1577] instructions.
  Folding the application key while resolving graph operands saved
  1.7274% [1.7271, 1.7276]. A substituted head may itself be a call.
  D includes its operands in the key and still compares all edges on
  a hash match.
* Installing a variable’s known type when creating it saved 0.0275%
  [0.0273, 0.0278]. Also filling core reduction results for irreducible
  rows added 0.1971% [0.1966, 0.1977] versus the control. Populating
  weak-head results too, where the slot cannot hold a program, added
  0.2619% [0.2616, 0.2622]. The extra work applies to values the
  evaluator may never need to reduce.
* Reusing the typed identity when one or two universe parameters mapped
  to themselves saved 0.2522% [0.2520, 0.2524] for signatures. Extending
  the same check to definitions alone added 0.1196% [0.1191, 0.1200].
  Enabling both saved 0.2052% [0.2051, 0.2053].

</details>

<details>
<summary>What did the timeline show?</summary>

In [two separate Proofiler runs](evidence/pipeline-trace.csv), [Mathlib
finished last](evidence/pipeline-finish.csv). On D the reader ran for
31.61 seconds and was ready for 8.16 seconds before the proof workers
started. The workers used 31.25–33.15 CPU-seconds each. About 31.20 of
61.35 CPU-seconds outside the checker coincided with too few runnable
threads. A missing exit limits precision to 1.47 ms. These are single
diagnostic runs without timing error bars.

The [sampled loads](evidence/pipeline-pebs.csv) and [machine instructions](evidence/pipeline-instructions.csv)
locate frequent L3 misses in context probes. The new binary moves
some application construction out of `eval_new` into `flat_call`.
A lower share of samples for one function alone cannot tell us how
much work disappeared.

</details>

## Which evaluator changes saved work on real proofs?

**Three changes saved 2.5730 ± 0.0052 billion user instructions** in
[four blocks of fresh checks](evidence/evaluator-blocks.csv). Mathlib
saved 1.1089 ± 0.0051 billion, CSLib 0.4646 ± 0.0007 and Arena Euler
0.4217 ± 0.0002. All 16 runs matched 162 accepts and 116 rejections.

| Change from previous build | [Std alone](evidence/evaluator-std.csv), million instructions saved | All 278, billion saved | Mathlib managed peak, MiB change |
| --- | ---: | ---: | ---: |
| B · [Share completed alias reductions](../../src/check/environment/kernel/dag/reduce.rs) | 53.5 ± 0.1 | 0.5798 ± 0.0041 | +13.69 |
| C · [Execute flat calls directly](../../src/check/environment/kernel/dag/program.rs) | 33.4 ± 0.1 | 0.5331 ± 0.0024 | 0 |
| D · [Resume a record’s field types](../../src/check/environment/kernel/dag/typing.rs) | 68.6 ± 0.1 | 1.4601 ± 0.0043 | +7.65 |

A is `c80b292`, B `3fd3ff4`, C `8e00298` and D `62c8215`. Both tests
used ABDC, BCAD, CDBA and DACB. Each comparison uses paired differences
with 95% Student intervals. Managed peaks repeated exactly. The Intel
i5-10210U ran native O3, fat LTO, synthetic PGO and mimalloc, three
foreground files and automatic proof teams. The counters cover user
mode. Their reported running time covered 100% of each measurement.

**Elapsed time remains unresolved.** D used 16.14 ± 10.92 more
CPU-seconds than A in the primary trial. Other work on the host also
varied, including overlapping validation. In [two additional pairs](evidence/evaluator-repeat.csv)
run DA then AD, the changes were −2.5735 ± 0.0292 billion instructions,
−3.15 ± 26.00 s elapsed and −11.34 ± 54.94 CPU-seconds. These repeats
test the combined build only. Their intervals have one degree of freedom.

<details>
<summary>Timing, allocation and targeted checks</summary>

| Primary Intel trial | A | D | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 82.09 ± 10.49 | 96.26 ± 29.96 | +14.17 ± 19.93 |
| Child CPU (s) | 583.16 ± 21.73 | 599.30 ± 30.95 | +16.14 ± 10.92 |
| User instructions (billions) | 1025.0940 ± 0.0016 | 1022.5209 ± 0.0039 | −2.5730 ± 0.0052 |
| User cycles (billions) | 1207.84 ± 25.11 | 1216.95 ± 34.50 | +9.11 ± 16.48 |
| Peak RSS (GiB) | 5.709 ± 0.309 | 5.774 ± 1.116 | +0.065 ± 1.118 |
| Median RSS (GiB) | 3.576 ± 0.119 | 3.776 ± 0.449 | +0.201 ± 0.417 |
| Other host work (CPU-s) | 47.8 ± 68.8 | 154.7 ± 224.2 | +107.0 ± 160.6 |
| Mathlib CPU before launch (s) | 32.80 ± 1.46 | 35.09 ± 3.18 | +2.29 ± 2.32 |

The prelaunch estimate uses the last sample before observing worker
threads. Both Arena CSVs record the start and end of the sample gap.

A [separate Mathlib diagnostic](evidence/evaluator-peaks.csv) matched
the work and managed peaks of all four production builds. Each total
includes 2,377,048,380 fixed bytes plus eight individual worker peaks
that can occur at different times. Match workers by their first job.
The last cold job is the latest entry without a retained graph at
the time of the peak.

* With alias sharing, the worker starting at job 2,523 peaked 16.66 MiB
  higher. The peak moved from job 146,229 to a 40 MiB memo table
  reservation at job 457,410.
* With field reuse, the worker starting at job 7,070 peaked 8.97 MiB
  higher. Its last cold job and peak job both changed. The sum of all
  eight workers’ largest field maps after insertion was just 170 KiB.

The largest increases coincided with a change in the peak job.
The diagnostic ran once per build. It cannot establish what moved
each graph boundary or predict how much physical memory was resident.

With [4,096 aliases](evidence/evaluator-aliases.csv) demanded longest
first, B saved 637.8516 ± 0.0031 million instructions and 97.6 ± 15.1 ms.
Shortest first changed instructions by +0.0009 ± 0.0027 million. B
walks already published links only after reduction succeeds and keeps
compiled programs intact. C can reuse an application only after matching
the head and all its arguments. It still checks every supplied term.

With [two alternating subjects of 512 fields](evidence/evaluator-fields.csv),
D saved 67.0457 ± 0.0029 million instructions and 8.2 ± 3.2 ms over C.
The constructor prefix includes the record instance, subject and
verification mode. On 16 dependent inputs C and D accepted the matching
subjects. Swapping the last field between subjects produced the same
semantic decline in both builds. All 15 out-of-range index tests rejected.

[Generate the aliases](alias_chain.py) or [the projections](projection_chain.py)
and give the files to the optimized checker with automatic proof workers.
Both generators pad the input past the worker threshold.

```sh
python3 scripts/bench/alias_chain.py 4096 target/reverse.ndjson --order reverse --theorem
python3 scripts/bench/projection_chain.py 512 target/fields.ndjson --order alternate
python3 scripts/bench/projection_chain.py 32 target/mixed.ndjson --dependent --order mixed --invalid
IN=target/fields.ndjson target/pgo/kefir --axiom-policy=allow-all-declared-axioms
```

</details>

<details>
<summary>What did the other experiments find?</summary>

[Native O2 screens](evidence/evaluator-pilots.csv) used four paired
Std blocks per experiment. Intervals describe run variation in these
builds. They exclude training and build variation.

* Checking original applications for their types alone, skipping values
  unused by later domains or results, added instructions on Std in all
  three variants. Even the compiled variant added 4.7193% [4.7189%,
  4.7198%]. Direct execution of flat calls in C keeps the original
  operand checks and avoids adding a separate type lookup.
* Computing universe summaries during dense application admission
  added 0.4271% [0.4269%, 0.4273%] user instructions. Sizing the existing
  output column once and assigning by index saved 0.0350% [0.0348%,
  0.0353%]. Its worker launch change was unresolved.
* Repeating identical compiled calls is less common than repeating a
  piece of syntax. A [diagnostic](evidence/evaluator-counts.csv) normalized
  the operand positions and counted disjoint calls outside binders.
  Replacing each duplicate with one word would save 319,849 of
  23,151,219 words on Std and 820,560 of 77,001,592 on CSLib. Reusing
  adjacent flat calls added 0.0133% [0.0129%, 0.0138%] instructions on
  Std. A register array for earlier calls added 0.2161% [0.2159%, 0.2162%].
* A [local-head guard](evidence/evaluator-arithmetic.csv) skipped
  literal evaluation of `(x + k) * (g x)` for local `g`. It saved
  109 ± 4 thousand instructions at k = 64 and 112 ± 4 thousand at
  k = 1,000,000 in four pairs each. The [input generator](open_arithmetic.py)
  used 8 MiB of leading whitespace to reach the worker path. All 40
  distinct cases agreed. Savings did not grow appreciably with k.
* The graph copied no prefix of 16 or more arguments on Std. On CSLib
  it recopied 271,350 argument IDs from such prefixes, roughly 1 MiB
  of payload. This counts edge copies only, excluding hashing and
  repeated argument checks.
* [Two standalone encoders](evidence/application-distances.csv) round-tripped
  both child IDs of 185,147,753 canonical applications across seven exports.
  Each page spans 16,384 expression IDs. The first format packs an adjacent
  child and a 30-bit ID, two 15-bit distances or an index into a table of
  wide pairs. The second encodes each child as a distance of 1–32,768 or
  a 15-bit index into the page’s dictionary of distant IDs. A direct
  table remembers one entry per hash bucket and appends on collision.
  The second saved 289.35 MiB of Mathlib operand payload versus 217.58 MiB
  for the first, including page offsets and exceptions. These figures
  exclude encoder scratch and the separate layout required for other
  row kinds. No kernel memory or timing saving follows yet.

</details>

## What did field selection and batched application admission save?

**9.3371 ± 0.0008 billion user instructions across all 278 exports.**
Mathlib, CSLib and Arena Euler saved 5.8053 ± 0.0018, 1.6363 ± 0.0010
and 0.7644 ± 0.0005 billion respectively. At the
[Arena conversion rate](README.md#arena-virtual-time-and-elapsed-time),
the Mathlib change corresponds to 0.9676 ± 0.0003 seconds in user mode.
Kernel instructions are outside these counts.

| [Four paired blocks](evidence/continuation-arena.csv) | Before (`c151a79`) | After (`c80b292`) | Paired change |
|---|---:|---:|---:|
| Elapsed (s) | 120.77 ± 72.78 | 141.25 ± 110.30 | +20.48 ± 54.48 |
| Child CPU (s) | 612.31 ± 45.60 | 610.47 ± 52.52 | −1.83 ± 10.88 |
| User instructions (billions) | 1034.4312 ± 0.0021 | 1025.0941 ± 0.0017 | −9.3371 ± 0.0008 |
| User cycles (billions) | 1252.03 ± 50.17 | 1243.70 ± 65.72 | −8.33 ± 29.61 |
| Peak RSS (GiB) | 5.877 ± 1.044 | 5.856 ± 0.612 | −0.021 ± 0.943 |
| Median RSS (GiB) | 3.819 ± 0.445 | 3.671 ± 0.161 | −0.148 ± 0.290 |
| Other host work (CPU-s) | 341.0 ± 559.9 | 506.8 ± 853.8 | +165.8 ± 429.9 |
| Mathlib CPU before launch (s) | 35.66 ± 5.12 | 35.69 ± 4.85 | +0.03 ± 0.83 |

All 16 runs matched 162 accepts and 116 rejections. Keep the elapsed
result open. The combined build ran in 79.87 and 82.66 seconds with
39 and 46 CPU-seconds of other host work. It ran in 204.04 and
198.41 seconds with 992 and 950 CPU-seconds of other work. Mathlib
finished last 11 times. A small background export finished last five
times. Formatting overlapped the fourth combined run.

<details>
<summary>How much did each change save?</summary>

A is the previous build. B (`e402a2e`) selects exposed fields in typed
templates. C batches admission alone. D (`c80b292`) does both. We ran
ABDC, BCAD, CDBA and DACB, using native O3, synthetic PGO, fat LTO,
tuned mimalloc, three foreground file slots and automatic proof teams.
Each export had 100% PMU coverage. Intervals are 95% Student intervals
over the four block means or within-block differences. The last row of the table uses the final CPU sample before the Mathlib worker count
rises, with a maximum 124 ms between bounding samples.

* **Field selection** saved 7.5187 ± 0.0020 billion instructions
  averaging A−B and C−D within each block. [Charged work](evidence/continuation-charges.csv)
  fell on 44 exports and stayed fixed on 234. Managed peaks fell on ten,
  including 44.91 MiB on Mathlib and 10.88 MiB on CSLib. Cedar rose
  by 12.76 MiB. A regression test checks an invalid unselected field
  in original syntax.
* **Batched admission** saved 1.8184 ± 0.0027 billion instructions
  averaging A−C and B−D. Work and storage charges were identical for
  A and C, and for B and D, on every export. This includes passing
  the first refused row to the scalar publisher. The estimated change
  in Mathlib CPU time before worker launch was −0.398 ± 0.441 s.
* The instruction interaction D−B−C+A was −0.0027 ± 0.0043 billion.
  See the [standalone tests](evidence/captures-local.csv) under
  `production` for the separate Std comparison.

</details>

### What ran before the last worker finished?

In a [separate Proofiler recording](evidence/continuation-trace.csv)
of D, the [last export](evidence/continuation-finish.csv) was Mathlib.
Its serial checker ran for 33.86 seconds and spent 13.25 seconds ready
to run before its eight workers started at 47.11 seconds. They used
32.26–34.10 CPU-seconds each. Of 115.11 CPU-seconds outside the checker,
77.95 overlapped ready threads and 37.16 had too few runnable threads.
One unobserved thread exit can change these bounds by at most 1.47 ms.
These observations describe one 89.15-second run.

Intel PEBS sampled [10,371 last-level cache misses on retired loads](evidence/continuation-pebs.csv)
at a period of 150,001. Of these, 3,704 landed in `eval_new`. The
[two specializations](evidence/continuation-instructions.csv) show
frequent samples on a 16-byte context entry comparison and the branch
immediately following it. These counts identify places to test whether
the checker can avoid constructing values. They do not measure stalled
cycles or establish that memory bandwidth was saturated.

## What did sharing binder environments and bounding graph growth save?

**Across 278 fresh exports, the checker executed 13.4318 ± 0.0012
billion fewer user instructions.** Managed peaks fell by 283.31 MiB
on Mathlib, 226.64 MiB on CSLib and 57.67 MiB on Arena Euler. Elapsed
time and resident memory remain unresolved across all eight pairs.
Even the quieter four confirmation pairs required 593.36 ± 13.26
CPU-seconds on the new build. At that rate, a minute on eight CPUs
requires removing another 113.36 ± 13.26 CPU-seconds at full occupancy.

| [Intel, eight pairs](evidence/captures-arena.csv) | Before (`c672ac9`) | After (`9adb0a0`) | Paired change |
|---|---:|---:|---:|
| Elapsed (s) | 94.47 ± 15.34 | 96.59 ± 15.77 | +2.11 ± 11.92 |
| Child CPU (s) | 608.43 ± 15.21 | 602.62 ± 11.56 | −5.80 ± 6.84 |
| User instructions (billions) | 1,047.8667 ± 0.0010 | 1,034.4349 ± 0.0012 | −13.4318 ± 0.0012 |
| User cycles (billions) | 1,245.3 ± 17.8 | 1,231.4 ± 16.8 | −13.9 ± 15.9 |
| Peak RSS (GiB) | 5.914 ± 0.364 | 5.595 ± 0.303 | −0.319 ± 0.346 |
| Median RSS (GiB) | 3.673 ± 0.064 | 3.643 ± 0.133 | −0.030 ± 0.143 |
| Other host work (CPU-s) | 128.0 ± 116.9 | 151.9 ± 121.9 | +23.9 ± 93.2 |

**How much did contention matter?** Elapsed time changed by
+4.25 ± 34.00 s in the first four pairs. We repeated the comparison
in four more pairs, with the control first in pairs one and four.
Other host work differed by +7.71 ± 17.35 CPU-seconds in the repeat.
Elapsed time went from
84.76 ± 13.43 to 84.74 ± 9.88 s, a change of −0.03 ± 3.88 s. The
repeat saw 0.510 ± 0.423 GiB less peak RSS and 19.54 ± 13.40 billion
fewer user cycles. The table includes both series.
Mathlib finished last in 27 of the 28 release runs across all builds.

<details>
<summary>What changed in each commit?</summary>

A (`c672ac9`) has the same Rust sources as `56d991b`. B adds scope
sharing, and C adds bounded growth. We ran
four A/B blocks, four A/B/C blocks and four direct A/C blocks.
The table compares A and C only where both ran. Intervals are 95%
Student intervals on means or differences within blocks. Every run
used native O3, synthetic PGO, fat LTO, tuned mimalloc and automatic
workers with the large graph cache. All 28 runs gave 162 accepts
and 116 rejections. Process counters had 100% coverage in user mode
only. At [six billion instructions per virtual second](README.md#arena-virtual-time-and-elapsed-time),
Mathlib saved 1.1382 ± 0.0002 user-mode seconds and the suite saved
2.2386 ± 0.0002. Kernel instructions are missing from these clocks.

**B (`84b2f1b`) shares binder environments.** A body with an exact
usage mask needs only the selected outer variables. The [graph](../../src/check/environment/kernel/dag/heap.rs)
checks the domain, binder kind, body, origin, universe instance and
every captured value after a hash match. It can reuse a scope even
if unused slots differ. Compiled signatures offer only checked arguments
and build an environment on a miss. In eight A/B pairs, B saved
10.4147 ± 0.0009 billion instructions but raised managed peaks by
352.87 MiB on Mathlib and 445.36 MiB on CSLib.

**C (`9adb0a0`) bounds growth.** In [separate diagnostics](evidence/captures-growth.csv),
two CSLib graphs exceeded 4,194,304 rows in A and six did in B.
Mathlib went from four to ten. The largest overrun across these and
Arena Euler was just 11,018 rows, about 344 KiB. Doubling had reserved
128 MiB more. We keep a contiguous prefix as long as its storage,
the next doubling and a header can fit the retention quota. Larger
graphs still retire, but grow in chunks capped at 16 MiB or one prefix,
whichever is smaller. Each of the 23 observed crossings needed just
one 16 MiB chunk. The default cache uses an 8 MiB prefix and 8 MiB
chunks. The first extension there saves no payload and adds a 96-byte
directory. The live budget also counts the 32-byte header increase.

In four B/C pairs, C saved 3.0174 ± 0.0021 billion instructions.
Managed peaks fell by 636.18 MiB on Mathlib, 672.00 MiB on CSLib
and 112.00 MiB on Arena Euler. The 40 increases were at most 256
bytes each. Work charges matched B. [All changed charges](evidence/captures-charges.csv)
repeated exactly per image. Relative to A, C changed work on 94
exports. Managed peaks fell on 18 and rose on 26. The largest increase
was 14,936,624 bytes on `perf/magma-string-pair-n9`.

RSS sums simultaneous checker samples every 100 ms. The longest sampling
gap was 0.73 s. Preparation overlapped one B run in the first series,
and trace analysis overlapped the first A in the second series. We
kept all observations.

</details>

<details>
<summary>Which alternatives removed work?</summary>

[Std and CSLib trials](evidence/captures-local.csv) used native O2
except for `production`, which used the full release recipe on Std.
Percentages use paired log ratios and 95% Student intervals. They
exclude selection and build uncertainty. Some `combined` runs overlapped
inventory and commit checks.

* On Std, rebuilding a normalized scope on misses added 0.042%
  [0.041%, 0.042%] user instructions. Reusing the existing environment
  saved 1.9823% [1.9821%, 1.9825%] across six blocks. Segmenting all
  graphs saved 128 MiB but added 3.4935% [3.4929%, 3.4940%] instructions.
  On CSLib the combined changes took 5.61% [4.73%, 6.50%] longer despite
  1.7517% [1.7500%, 1.7535%] fewer instructions. This was a two-block
  pilot with 8.91 ± 24.98 more CPU-seconds of other work.
* [Generated inputs](evidence/captures-apps.csv) start with a bound
  variable and add 1,048,576 applications using children (i−1)/2 and
  (i−1)/3 rounded down. Replace every twelfth or every second row
  with a bound variable for shorter runs. In eight pairs, reserving
  space once per uninterrupted run cut instructions 6.9498%
  [6.9495%, 6.9500%] but raised cycles 3.55% [0.83%, 6.35%].
  Repeating with a third variant that reads the boundary record once
  reversed the cycle estimate for batching alone to −3.71% [−8.54%,
  +1.38%]. All three agreed on 196 valid and malformed cases.
* In four Std blocks, computing universe summaries in prepaid space
  added 0.1300% [0.1299%, 0.1301%] instructions. Walking paired binder
  bodies added 0.4477% [0.4473%, 0.4481%] instructions and 0.92%
  [0.20%, 1.65%] CPU time. Neither entered the release trial.
* In four `production` blocks over the combined checker, selecting
  visible constructor fields in typed substitutions saved 0.5855%
  [0.5853%, 0.5857%] instructions but increased CPU time by 3.48%
  [0.65%, 6.39%]. Batched admission with single boundary reads saved
  0.2347% [0.2343%, 0.2351%] instructions. Together they saved 0.8204%
  [0.8201%, 0.8206%] with an elapsed change of +0.20 ± 0.56 s.
  The [full-suite comparison](#what-did-field-selection-and-batched-application-admission-save) above follows this screen.

[Separate counters](evidence/captures-probes.csv) on Std help explain
the difference. Typed field selection succeeded 342,214 times in
500,908 attempts. Original syntax still checks every field. The paired
walk followed at most one differing operand per rigid application for
up to 32 edges. Only 90,114 of 592,588 probes finished directly. Of
1,334,330 examined edges, 1,192,211 belonged to probes that returned to
graph conversion. Source misses fell by 39,234 but total source requests
rose by 35,270. The next comparison experiment needs to avoid reopening
the same operands when it reaches an unresolved head.

We also counted [repeated program words](evidence/captures-words.csv)
across successful invocations on Std. Within each invocation, match
entire postfix subexpressions including absolute argument positions
and literals. Capturing binders also need the same checked prefix length.
Count the union of repeated word ranges. Only 471,759 of 23,100,474
signature words and 232,896 of 17,588,368 definition words repeated.
These are dynamic word counts. Their execution costs can differ.

</details>

<details>
<summary>Why did a small export finish after Mathlib?</summary>

In a [separate Proofiler trace](evidence/captures-trace.csv) of the
combined build, Mathlib launched its team at 72.70 s. Before launch,
the checker spent 38.15 s running and 34.54 s ready. The eight workers
ran for 33.45–35.91 CPU-seconds each. Across all exports, 706 of 801
CPU-seconds outside the checker overlapped runnable work. Host counters
attributed 804 CPU-seconds to other activity. Those quantities overlap.

[Mathlib finished at 164.38 s](evidence/captures-finish.csv), but the
suite lasted 179.10 s. The last check, `perf/ite-taken-branch-bad`, used
4.91 CPU-seconds and spent 173.86 thread-seconds runnable. Its background
lane inherited Linux idle priority. Thread times can overlap. User-only
sampling cannot distinguish all causes of sleep.

In [four exploratory pairs](evidence/captures-priority.csv), we kept the
three foreground lanes unchanged. In D, the five background lanes ran
under normal Linux scheduling with nice +10, roughly one eighth of
the ordinary weight per lane. C uses the original idle policy. The
actual orders were CD, DC, CD, CD with the last two C runs occurring
before both D runs. Export sizes below 8 MiB qualify for the background
queue. Their last finish moved from 57.48 ± 85.32 to 10.95 ± 2.45 s.
Mathlib finished last in all eight checks. Elapsed time changed by
−20.91 ± 29.98 s. Other host work was lower in every D run, by
173.96 ± 222.06 CPU-seconds on average. That confounds the comparison.
Keep the current scheduling policy pending a controlled contention test.

</details>

## Can the checker reuse a universe argument directly?

**Reusing universe arguments and application heads saved 5.536 ± 0.140
billion instructions across 278 checks.** Mathlib used 0.649 ± 0.015 fewer
virtual seconds. We could not resolve a change in elapsed time or RSS.
The checker still needs to save about 19 seconds to reach one minute.

A constant instance stores canonical universe arguments in order. When
substitution reads a parameter, it returns that exact argument. Looking
up its representative a second time repeats work. A successor or maximum
can create a new level and still needs the lookup. The checker keeps
raw substitution available to comparisons that use it. Tests cover a
repeated successor with a distinct source ID, a compound level, reordered
arguments, and a theorem using a 17-parameter axiom with one wrong argument.

| [Intel, eight pairs](evidence/instances-arena.csv) | Before (`d1ccd79`) | After (`56d991b`) | Paired change |
|---|---:|---:|---:|
| Elapsed (s) | 79.93 ± 1.61 | 79.29 ± 0.65 | −0.65 ± 1.52 |
| Task CPU (s) | 589.8 ± 7.0 | 586.2 ± 4.0 | −3.6 ± 5.9 |
| Retired instructions (billions) | 1,063.250 ± 0.163 | 1,057.714 ± 0.040 | −5.536 ± 0.140 |
| Mathlib, virtual (s) | 87.207 ± 0.019 | 86.557 ± 0.007 | −0.649 ± 0.015 |
| All exports, virtual (s) | 177.208 ± 0.027 | 176.286 ± 0.007 | −0.923 ± 0.023 |
| Peak RSS (GiB) | 5.83 ± 0.21 | 5.81 ± 0.14 | −0.01 ± 0.24 |
| Median RSS (GiB) | 3.58 ± 0.06 | 3.56 ± 0.02 | −0.02 ± 0.05 |

[By export](evidence/instances-exports.csv) · [Changed resource charges](evidence/instances-charges.csv)

We ran two four-build comparisons in four balanced blocks each, followed
by four direct pairs in order AD, DA, DA, AD. All **40 runs** used native
O3, synthetic PGO, fat LTO and tuned mimalloc. Each checked 278 fresh
exports with 162 accepts and 116 rejections. The table combines A and D
from the universe comparison with the direct pairs. Each ± gives a 95%
Student interval for the mean or the difference within pairs. The
[Mathlib clock](README.md#arena-virtual-time-and-elapsed-time) uses Arena's
rate of six billion instructions per second. The suite clock applies the
same rate to the sum over all exports.

<details>
<summary>Which changes survived the full checks?</summary>

A is `d1ccd79` throughout. Each row compares four pairs within a trial.
B, C and D are specific to each trial. The direct pairs repeat the
universe comparison with only the starting and final builds.

| Trial | Change | Elapsed (s) | Mathlib virtual (s) | Suite instructions (billions) |
|---|---|---:|---:|---:|
| Programs | B − A | −0.95 ± 3.57 | −0.085 ± 0.029 | −1.289 ± 0.369 |
| Programs | C − B | +0.76 ± 3.42 | +0.172 ± 0.033 | −0.045 ± 0.163 |
| Programs | D − C | −1.46 ± 1.90 | −0.551 ± 0.025 | −4.455 ± 0.182 |
| Universes | B − A | −0.86 ± 3.66 | −0.547 ± 0.046 | −4.423 ± 0.431 |
| Universes | C − B | +0.90 ± 2.15 | −0.065 ± 0.016 | −1.065 ± 0.185 |
| Universes | D − B | +0.23 ± 2.47 | −0.104 ± 0.019 | −1.135 ± 0.229 |
| Direct | D − A | −0.67 ± 1.79 | −0.648 ± 0.017 | −5.514 ± 0.150 |

* **Programs.** In [two diagnostic checks](evidence/instances-probes.csv),
  the synthetic function type lookup hit just 21 times in 708,607
  probes on Std and 61 in 2,495,692 on CSLib. B reused the owning
  lambda's inference slot. It saved instructions, but Mathlib's
  managed peak rose by 280 MiB. This repeated even in the second trial.
  Managed capacity includes workers' separate peaks. It differs from
  simultaneous resident memory. C widened substitution programs from
  32 to 64 words. Peak RSS fell by 0.25 ± 0.11 GiB relative to B.
  Mathlib needed 0.172 ± 0.033 more virtual seconds. D reused canonical
  parameters on top of C.
* **Universes.** B reused canonical parameters alone. C also used the
  lambda's inference slot. D instead passed the head row already read
  by the application spine walk to the usual variable and context
  checks. A, B and D matched exactly on work and managed capacity for
  every export. We kept B (`38bfaff`) and its extension D (`56d991b`).
  Both removed work without increasing managed memory.

All runs had 100% process and host counter coverage. Other processes
used 16.4–48.4 CPU-seconds. A formatting check overlapped B in the third
universe block. Removing that entire block changes the eight-pair result
to −0.28 ± 1.48 s and −5.492 ± 0.113 billion instructions. The package
reported one throttle event each during C and D in the fourth universe
block. We kept all observations.

The charges file lists exports where lambda ownership or wider
programs changed either quantity. The two lambda variants had identical
charges. Adding canonical substitution to the wider programs preserved
theirs. The export file groups inputs below 1% of the first control's
instructions per trial. Individual export times overlap.

</details>

<details>
<summary>What did the smaller tests and Proofiler predict?</summary>

The 141 [local checks](evidence/instances-local.csv) use fresh Std inputs,
except for `universe` on CSLib. `native` and `handling` use the full build
recipe. Other trials use O2 without PGO or LTO. We checked 1,758 generated
inputs before timing each group. The two full comparisons also covered
144 shared and discarded terms and 110 binder and universe cases.

* `first` deferred Pi chains or used lambda ownership. `scopes` and
  `native` compared wider programs with and without captured and original
  domains. The isolated width pilot omitted the second header read
  charge. The full comparison charges it. `identity` tested predicting
  consecutive decimal IDs and exact small keys for nodes, environments
  and zero bindings. `seed` initialized variable types or neutral
  reductions early, or reused a head row. `universe` compared canonical
  substitution with two shortcuts for single-parameter instances.
* `application` and `handling` tested an iterative application walker,
  reusing the head row, and separating the application path. The walker
  avoided 5.15 million recursive calls on Std and 36.71 million on CSLib.
  Its explicit stack and dispatch still raised Std user instructions by
  3.7355% [3.7352%, 3.7358%] in the optimized build. Separating applications
  saved 0.606% in the quick build and cost 0.346% in the optimized one.
  Local comparisons pair log ratios by block. Intervals describe
  repetition within a build and exclude uncertainty from selecting variants.

[Proofiler](evidence/instances-traces.csv) measured one baseline and both
D builds separately. In the universe trial, Mathlib's team started at
41.74 s. Its eight workers ran for 32.43–34.13 CPU-s each. Of 33.48 CPU-s
with too few runnable threads, 24.18 came before that team started.
[Inlining detail](evidence/instances-inline.csv) uses another recording of
the program trial's D source with debug line tables. Of about 159 worker
CPU-s sampled in `eval_new`, only about 14 landed at the AVX2 mask
extraction and 12 at application operand reads. The file groups the eight
largest sites per selected enclosing function and combines the rest.
Each thread's sampled time is weighted by its running time. A load can
stall before the sampled instruction. These locations guide the next
experiment and do not establish the cost of a single instruction.

</details>

## Can the checker save memory and instructions together?

**Peak RSS fell by 2.49 ± 0.45 GiB and the checker executed
10.365 ± 1.777 billion fewer instructions.** The change in wall time
remains uncertain. Counts include kernel instructions.
Only the [Mathlib clock](README.md#arena-virtual-time-and-elapsed-time)
uses the leaderboard workload. The suite clock applies the same rate of
six billion instructions per second to all 278 checks.

| [Intel, four blocks](evidence/clock-arena.csv), mean ± 95% interval | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 81.83 ± 2.65 | 80.56 ± 3.48 | −1.27 ± 5.19 |
| Task CPU (s) | 603.6 ± 18.7 | 589.7 ± 11.9 | −13.8 ± 28.2 |
| Mathlib, virtual (s) | 88.033 ± 0.055 | 87.205 ± 0.009 | −0.828 ± 0.052 |
| All exports, virtual (s) | 178.941 ± 0.294 | 177.214 ± 0.033 | −1.727 ± 0.296 |
| Peak RSS (GiB) | 8.30 ± 0.09 | 5.81 ± 0.51 | −2.49 ± 0.45 |
| Median RSS (GiB) | 5.58 ± 0.27 | 3.58 ± 0.06 | −2.00 ± 0.29 |

Each build adds one change to its predecessor.

* **A** is `02b1f41`. **B** (`2b63b5d`) lets Linux move mappings
  when the CLI grows blocks of at least 2 MiB aligned to 4 KiB or
  less. Workers can return them directly to the kernel.
  With mimalloc, this saved 2.34 ± 0.63 GiB of peak RSS and
  16.9 ± 2.0 GiB of host writes. Total instructions changed by
  +0.43 ± 1.79 billion. With [glibc 2.44](evidence/clock-glibc.csv),
  B saved 0.38 ± 0.27 GiB of peak RSS and 7.72 ± 0.44 billion
  instructions. Elapsed time changed by −1.75 ± 6.36 s.
* **C** (`a08bd91`) looks up a body by its captured value or
  enclosing scope before creating the newest binding. A hit can
  skip the allocation and lookup of the environment. This saved
  5.85 ± 0.55 billion instructions.
* **D** (`5c1e12b`) skips seven intermediate table sizes on
  the first overflow of a sparse graph index page. The next table
  has one slot per possible owner in that page. This saved
  4.95 ± 0.26 billion instructions.

Together the changes saved 12.782 ± 0.004 billion user-mode
instructions. [By export](evidence/clock-exports.csv),
Mathlib and CSLib saved 0.828 ± 0.052 and 0.336 ± 0.092 virtual
seconds respectively. The CSV groups exports below 1% of the
first control’s instruction count as `others`.
All 162 accepts and 116 rejections matched. [Work or managed
capacity](evidence/clock-changes.csv) changed on 45 inputs between
A and D. Mathlib’s managed peak fell by 83.5 MiB, while Con Leche’s
rose by 9.3 MiB. An input near a budget could change outcome.

**The remaining gap** is larger than the idle time. At the measured
CPU cost, dividing the work perfectly across eight logical processors
would still take 73.72 ± 1.48 s. This estimate holds processing speed
fixed. The last sample before Mathlib launched workers came at
41.70 ± 1.49 s, with 261.6 ± 1.9 CPU-s of Mathlib work still to do.

<details>
<summary>What limited elapsed time?</summary>

In a separate [Proofiler run per build](evidence/clock-traces.csv),
Mathlib started eight workers at 44.32 s in A and 41.84 s in D.
In D, the checking thread spent 33.03 s running and 8.81 s ready to
run before that point. It recorded no I/O or synchronization waits
there. Each worker then consumed 33.28–34.96 CPU-s. Together they
spent 43.86 CPU-s ready to run. A ready thread may be competing
with work on another export. Adding threads would not remove that work.

[Cycle samples from A](evidence/clock-sites.csv) suggest a reason to
test on more than Std. In the two copies of `eval_new` including
inlined code, Std had 10,901 samples in the original-expression path
and 6,726 in the typed-template path. CSLib reversed the order, at
53,239 and 82,074. We distinguished the template copy by its call to
`template_call`. These are single profiles.

[Top-down counters on Std](evidence/clock-slots.csv) illustrate the
risk of reading a percentage alone. The front-end share rose by
0.36 ± 0.27 percentage points, while the estimated number of
undelivered slots fell by 0.118 ± 0.114 billion. Total slots fell
1.64 ± 0.99 billion, including 0.42 ± 0.27 billion fewer lost to bad
speculation. These are system-wide estimates. Each of four blocks
rotated four separate event pairs with a common cycle counter.
Use twice the sum of `thread_any` cycles for slots on this four-wide
CPU with two hardware threads per core. Divide each event by its own
panel’s slots. For bad speculation take issued minus retired slots
plus twice the recovery cycles, each normalized separately. Multiply
each fraction by the block mean slot count for that build.
Other processes contribute to these measurements.

</details>

<details>
<summary>How were the changes selected and tested?</summary>

The [Std trials](evidence/clock-local.csv) compare each prototype
against the control in its own block. The `combined` trial starts
with B. With delayed binding and page promotion together, total
instructions fell 1.47% [1.45%, 1.50%] over six blocks. The elapsed
interval ranged from −2.2% to +14.3%. A separate packed value layout
saved 7.4% [3.3%, 11.3%] of peak RSS and cost 2.58% [2.57%, 2.59%]
more user instructions.

Two follow-ups used D as the control in six more Std blocks. A
64-word substitution program (`wider`) saved 0.428% [0.415%, 0.441%]
of instructions. Reusing just the compiled result when argument
types were already known (`result`) saved 0.112% [0.085%, 0.140%].
The elapsed changes were +0.051 ± 0.225 and +0.063 ± 0.213 s.
Both remain local experiments.

The [allocator trial](evidence/clock-allocator.csv) crossed A and B
with tuned mimalloc and glibc. On Std the same change saved
0.227 ± 0.034 GiB of peak RSS with mimalloc and cost 0.034 ± 0.026 GiB
with glibc. The [earlier full pilot](evidence/clock-pilot.csv)
used a different mapping binary and saved 1.99 ± 0.74 GiB with
mimalloc. Its data are separate from the final comparison.
The second glibc run of B overlapped a local formatting check and
recorded 55.3 CPU-s of other host work. We kept the run.

All full comparisons use fresh checks of the 278 exports at
`0dd08822` on an i5-10210U with native O3, synthetic PGO, fat LTO,
three foreground files and automatic proof teams. The four-build
comparison used mimalloc 3.7.1 in orders ABDC, BCAD, CDBA and DACB.
Each build occupied every position once and immediately followed
each other build once. The separate two-build runs used AB BA BA AB.
We sampled aggregate resident memory every 100 ms. Task CPU sums
the checkers’ `task-clock` counters (`task_s`). The commit messages
give child CPU (`cpu_s`), which also includes the perf wrappers.
The instruction counters had full coverage. The intervals are
nominal 95% Student intervals on runs, within-block differences or
paired log ratios. They quantify run variation with these binaries.
Local trials are exploratory.

</details>

## Should the reader count application uses?

Each new application used to update its two children. It recorded
whether a nested call had only one non-operator use. The ordinary
checker could then skip its inference memo. Most proof work now runs
in the value graph, which never used those hints. Even that work paid
for writing the hints during parsing.

The [reader](../../src/syntax/expressions.rs) now leaves existing
expressions alone. The [ordinary checker](../../src/check/environment/kernel/infer.rs)
uses the regular checked argument path. It still checks a discarded
argument and compares the inferred type with the required domain.

**The change saved 7.12 ± 2.08 billion instructions over 278 fresh
checks.** Wall time and resident memory changes remain uncertain.

| [Four Intel pairs](evidence/edge-arena.csv), mean ± 95% interval | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 83.01 ± 1.50 | 82.12 ± 2.20 | −0.89 ± 3.45 |
| Checker CPU (s) | 611.19 ± 6.71 | 608.64 ± 13.56 | −2.55 ± 19.84 |
| Mathlib, [virtual](README.md#arena-virtual-time-and-elapsed-time) (s) | 87.584 ± 0.003 | 86.889 ± 0.041 | −0.695 ± 0.041 |
| All exports, virtual (s) | 177.580 ± 0.093 | 176.393 ± 0.272 | −1.187 ± 0.347 |
| Peak RSS (GiB) | 9.02 ± 0.15 | 8.84 ± 0.63 | −0.18 ± 0.77 |
| Median RSS (GiB) | 5.77 ± 0.34 | 6.01 ± 0.07 | +0.24 ± 0.40 |

On Std the [first pilot](evidence/edge-local.csv) disabled the writes
while leaving the consumer in place. It saved 0.924% [0.920%, 0.927%]
of user instructions. Removing both saved 0.982% [0.978%, 0.986%].
In six [separate counter pairs](evidence/edge-events.csv) the checker
used 0.098 ± 0.049 fewer CPU-seconds before its workers appeared.
Branch misses fell 1.92% [1.72%, 2.12%] across all threads. Retired
loads missing L3 changed by −0.01% [−0.69%, +0.67%]. The samples that
first drew attention to the child loads did not predict a clear
reduction in total cache misses.

**Memoizing more calls has a cost.** Con Leche needed 75.1 MiB
more managed capacity and 584 ± 2 million more user instructions.
The managed peak rose by 13.3 MiB for Mathlib and fell by 21.2 MiB
for CSLib. [Work or capacity changed](evidence/edge-changes.csv)
on 22 exports. All 162 accepts and 116 rejections matched. A proof
close to a resource limit could still change outcome.

<details>
<summary>Where did the time go?</summary>

[Proofiler](evidence/edge-traces.csv) recorded one additional full
run per build. Mathlib’s checking thread ran for 35.21 and 33.45 s
before launching the team. It spent 9.60 and 8.34 s ready to run.
I/O and synchronization together took less than 1 ms in each case.
The eight workers started at 44.80 and 41.78 s. Their aggregate
ready time rose from 30.1 to 53.1 CPU-s. The busiest worker ran for
34.7 s in the second trace and the least busy for 32.5 s. The earlier
start coincided with more overlap with other teams. These two traces alone
cannot establish the effect on elapsed time.

In the reader comparison A is `5e81b8b` and B is `958de26`.
The i5-10210U used native O3, synthetic PGO, fat LTO,
mimalloc 3.7.1, three foreground files
and automatic proof teams. The order was AB BA BA AB. All events
had full coverage. We sampled aggregate RSS every 100 ms.
The intervals use Student’s t on runs, paired differences or paired
log ratios. Local trials are exploratory. Std worker startup uses
the last observation before the thread count rose, sampled every
10 ms. We excluded a separate counter run with inheritance disabled.
It measured only the launcher thread.

The full runs used 7.238 ± 0.010 billion fewer user instructions.
Host reads changed by +9.5 ± 17.5 GiB and writes by +1.4 ± 3.3 GiB.
The package recorded no new thermal throttle events. At this service
rate, even perfect occupancy would take 76.08 ± 1.69 seconds.

</details>

## Can a faster checker score worse on Arena?

**Yes. Grouping [graph lookups](../../src/check/environment/kernel/dag/directory.rs)
by operand cut elapsed time from 82.49 ± 1.09 s to 81.31 ± 1.70 s.**
In six Intel pairs the revised index saved 1.18 ± 0.87 s and
0.39 ± 0.13 GiB of median RSS. Peak RSS and CPU time remain
uncertain. We kept the revision (`4cc6e41`) for elapsed time and
memory use. The cost is a worse [Arena clock](README.md#arena-virtual-time-and-elapsed-time)
on Mathlib, from 86.898 ± 0.029 to 88.008 ± 0.009 virtual seconds.

On the current build, even perfect use of eight logical CPUs at this
service rate would take 74.79 ± 1.60 s. Reaching 60 s still requires
saving 118.33 ± 12.78 CPU-s at full occupancy.

| Paired change, mean ± 95% interval | [Pages](evidence/edge-pages.csv) | [Revised growth](evidence/edge-growth.csv) |
| --- | ---: | ---: |
| Elapsed (s) | +0.43 ± 2.78 | −1.18 ± 0.87 |
| Checker CPU (s) | −1.91 ± 12.81 | −6.34 ± 10.89 |
| Mathlib, virtual (s) | +0.69 ± 0.10 | +1.11 ± 0.04 |
| All exports, virtual (s) | +1.98 ± 0.50 | +2.36 ± 0.35 |
| User instructions (billions) | +12.618 ± 0.007 | +15.310 ± 0.004 |
| Host reads (GiB) | −43.71 ± 25.07 | −56.03 ± 13.55 |
| Host writes (GiB) | −12.24 ± 3.49 | −18.47 ± 1.88 |
| Peak RSS (GiB) | −0.67 ± 0.88 | −0.74 ± 0.83 |
| Median RSS (GiB) | −0.35 ± 0.37 | −0.39 ± 0.13 |

Each column compares a different index with fresh runs of `958de26`
using the same procedure as the reader comparison. The first index
used four pairs. For the revision we added BA and AB after seeing
that the control faced more competition in the first three pairs.
All 278 verdicts matched in all 20 runs. Memory traffic
includes other processes. The [first](evidence/edge-page-changes.csv)
and [revised](evidence/edge-growth-changes.csv) indexes each changed
work or managed peak on 43 exports. The case files give changes in
work units, bytes, billions of instructions and task-clock seconds.
The `ci95` columns give the half-width of the paired interval.

The first version needed 624 MiB more managed capacity for Mathlib
and 970 MiB more for CSLib. Allowing for the next growth of each
array as well as the hash tables changed those differences to
−172 MiB and +196 MiB. This is the capacity charged by the checker.
It sums peaks that workers may reach at different times.

**Which clock changed?** The [elapsed decomposition](variation.py)
attributes +1.088 ± 0.015 s to additional user instructions,
−1.88 ± 1.35 s to CPU cost per instruction and −0.39 ± 0.75 s to
time above the eight-thread CPU floor. These terms add up before
rounding. The decomposition alone cannot tell us what made an
instruction cheaper.

Across 14 runs of the same `958de26` binary, elapsed time was
82.23 ± 0.64 s. The sample standard deviation was 1.35% of the
mean. For Mathlib virtual time it was 0.039% (86.896 ± 0.020 s).
These use B in the reader study and A in both index studies.
The paired comparisons above use only their own controls.

**How stable is the elapsed result?** The first four pairs gave
−0.88 ± 1.30 s. In the fifth pair the revised build averaged
16.43 W package power versus 15.26 W and finished 2.17 s earlier.
Leaving that pair out gives −0.98 ± 0.92 s. We included all six.
Other processes used 1.85 ± 7.53 fewer CPU-s during the revision.
One package thermal event occurred during its third run. The
intervals are nominal, given the decision to collect more data
after inspecting the first three pairs.

**Why can RSS fall while the charged peak rises?** On CSLib the
[largest observed process high-water mark](evidence/edge-peaks.csv)
fell 0.64 ± 0.26 GiB even as managed capacity rose. At the suite’s
peak, CSLib contributed 0.64 ± 0.25 GiB less. Mathlib’s own high-water
mark changed by −0.24 ± 0.29 GiB. We sampled each process’s
`VmRSS` and `VmHWM` every 100 ms. The `at_peak` columns use
the sample with the largest sum of resident sizes. The `high`
columns use the highest recorded watermark per process. Summing
those would overstate concurrent memory. For example, a fourth
process (`perf/magma-list-pair-n21`) contributed over 0.9 GiB at
the peak in control run three and revised runs five and six.

<details>
<summary>How did we distinguish locality, memo reuse and growth?</summary>

We grouped graph keys by an operand’s ID. The hash and the full
equality test stayed the same. An application already computes the
largest ID over its head and arguments. Regrouping a call preserves
that maximum. An environment extension took the larger of its parent
and value IDs. Binders used the domain, projections used the target
and ascriptions used the larger child. Keys without a graph operand
used page zero. [Graph segmentation](https://arxiv.org/abs/1608.01362)
suggested grouping nearby IDs. [Go’s map design](https://go.dev/blog/swisstable)
illustrates growing individual tables independently.

At one indexed key per ID, 4,096 IDs need 8,192 slots in a
power-of-two table at a maximum load of three quarters. That takes
64 KiB, a quarter of this host’s L2 cache. More keys can share a
range. Each full page grew independently.

**What changed on Std?** In six [counter pairs](evidence/edge-loads.csv)
the first index reduced user-mode loads missing L3 by 13.18%
[12.63%, 13.72%] and user cycles by 2.15% [1.00%, 3.29%].
The revised index reduced them by 12.96% [12.57%, 13.34%] and
1.61% [1.19%, 2.02%]. In four separate blocks the revised index
added 1.947% [1.944%, 1.950%] user instructions. Elapsed time changed
by +0.075 ± 0.444 s. We included the unusually fast first control
run (3.48 s).

The [diagnostic builds](evidence/edge-index.csv) agreed with the timed
builds on work and managed peaks for the cases shown. The control and
the first partitioned index made 21,852,408 successful lookups and 13,206,658 unsuccessful
ones each on Std. The largest index grew from 32 to 34.15 MiB while
the overall managed peak fell by 18.92 MiB. On Con Leche there were
nine more hits out of 52 million probes. Both had 513 unsuccessful
graph attempts. Even with the same hash, different candidates can
change the work charge for exact collision checks.

On CSLib the largest retained graph grew from 399.9 to 447.8 MB.
Smaller replacements for each page reduced the allowance for future
growth. A retained graph can still double a much larger array of
nodes or edges. We tested reserving space for the largest single
growth across the tables and arrays. Arrays charge just the increase
in logical capacity on doubling. Tables charge the full replacement.
This brought the largest retained graph back to 400.0 MB. The three
builds all completed 362,528 graph attempts and stopped 2,857.
These counters come from separate O2 runs. The third counter build
isolated the growth rule. The timed revision also combined page
selection with hashing and inlined insertion while keeping growth
out of line.

In the [Std samples](evidence/edge-samples.csv), 13,062 of 42,106
sampled load misses in named checker functions landed on candidate
index probes in `5e81b8b`, then 13,184 of 43,358 in `958de26`.
We identified a 256-bit memory `vpcmpeqd` followed by `vmovmskps`
with a shift by six in the preceding five instructions. This pattern
can match unrelated code. Separate user-mode precise events sampled
every 250,001 cycles, 1,201 L3 load misses or 3,511 mispredicted
branches. Use these as leads only. Each event had a single run per
build, and some records arrived out of order.

In [Proofiler](evidence/edge-traces.csv), C is the first partitioned
index and D uses the revised growth rule. In D the Mathlib team
started at 44.3 s. Its eight workers ran for 33.4–35.2 s apiece.
Of 31.1 CPU-s with too few runnable threads, 24.3 came before the
team launch. Better distribution of these workers’ jobs cannot
recover that time.

</details>

<details>
<summary>What else did we try on Std?</summary>

All [local trials](evidence/edge-local.csv) compare each policy with
arm A in its own block. `control` is the original image and `no-hint`
is the simpler checker. The trial names group these experiments.

* `launch` compared independent hash products, folding universe
  summaries over source rows, removing edge writes and combining
  predicates on those writes. `plan` tested segmented signature
  programs, linked application siblings and name ordering.
* `nodes` tested giving each lambda its own synthetic Pi, placing
  non-application nodes beside an operand, encoding zero extensions
  directly and grouping related hashes. `simple` tested packing name
  storage, caching variable ranks and removing the hint consumer too.
* `work` compared two ways to partition the index, a key with two
  captured values and checking unused arguments without materializing
  their values. The last saved 96.3 MiB of managed capacity but used
  5.833% [5.829%, 5.837%] more user instructions and 4.55%
  [2.35%, 6.80%] more CPU. `replay` tried the last application at
  each compiled call site, checking its head and every argument.
* `aggregate` retested pages with and without lambda ownership.
  Early page pilots failed a size assertion when diagnostic counters
  were enabled. These builds kept the size identical across modes.
  `fused` used the same two designs with the simpler reader.
  `growth` isolated the retention change before the inlining changes.
  For the [load counters](evidence/edge-loads.csv), `miss` compared
  the two early partition schemes and `pageevents` and `growevents`
  measured the two designs tested on Arena.

Each local group matched its control on 1,758 generated inputs,
allowing work and memory charges to change. Before each full comparison
we also checked 144 combinations of nested, shared and discarded calls
up to depth 512, including wrong domains and invalid discarded arguments.
The release image hashes identify the builds. The local intervals
describe variation within a trial, without adjusting for selection.

</details>

## Can the evaluator skip decoding empty binding masks?

**Yes. It saved 11.74 ± 0.73 billion instructions over 278 fresh
checks.** The change in wall time remains uncertain. Mathlib finished
last in every run and accounted for about half the instruction savings.

| Six Intel pairs, mean ± 95% interval | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 82.71 ± 1.49 | 83.05 ± 2.87 | 0.34 ± 3.34 |
| Checker CPU (s) | 608.93 ± 9.09 | 606.95 ± 16.35 | −1.98 ± 19.30 |
| Mathlib, virtual (s) | 88.557 ± 0.021 | 87.566 ± 0.027 | −0.991 ± 0.038 |
| All exports, virtual (s) | 179.482 ± 0.049 | 177.525 ± 0.102 | −1.957 ± 0.122 |
| User instructions (billions) | 1069.924 ± 0.004 | 1058.059 ± 0.005 | −11.865 ± 0.005 |
| Peak RSS (GiB) | 8.93 ± 0.09 | 8.82 ± 0.27 | −0.11 ± 0.27 |
| Median RSS (GiB) | 5.81 ± 0.17 | 5.79 ± 0.13 | −0.02 ± 0.23 |

A [graph lookup](../../src/check/environment/kernel/dag.rs) has to
distinguish the bindings an expression can read. Each syntax row
stores a mask of the first 32 binding positions or a range. Both use
zero when no bound variable escapes. In that case the lookup now
selects the empty environment and the zero capture immediately.
It skips decoding the representation and counting set bits. A term
with no loose variables can still use universe parameters. The key
still distinguishes universe instances and original syntax from
substituted syntax.

On Std this saved 0.431 ± 0.003 billion user instructions in
[four blocks](evidence/capture-local.csv) and 0.430 ± 0.001 billion in
another four. In [eight further pairs](evidence/capture-branches.csv),
user cycles changed by −0.90% [−2.21%, +0.42%] and branch misses by
+0.12% [−0.10%, +0.33%]. These counters give little support to a large
branch penalty on Std.

### How much could better scheduling recover?

At the observed CPU cost, keeping eight threads busy throughout would
give 75.87 ± 2.04 s. Even then, reaching a minute would require removing
126.95 ± 16.35 CPU-s of service. Starting useful work earlier can close
part of the gap. We also need to reduce the work itself or make each
instruction cheaper.

The [paired breakdown](variation.py) puts the effect of fewer user
instructions at −0.847 ± 0.013 s, CPU time per instruction at
+0.60 ± 2.42 s and time above the eight-thread floor at +0.59 ± 1.68 s.
These terms add up to the elapsed change before rounding. The last
term includes competition from other processes.

In a [separate Proofiler recording](evidence/capture-traces.csv), the
four physical cores each delivered 150.3–151.9 CPU-s across their two
hardware threads. Mathlib ran for 34.9 s and waited ready for 7.3 s
before starting its proof team. That interval accounted for 29.5 of
36.0 CPU-s with fewer than eight runnable checker threads. The workers
then used 32.5–34.4 CPU-s each. These observations describe one run.

### How we measured the change

The [full runs](evidence/capture-arena.csv) used the i5-10210U, eight
unpinned logical CPUs, native O3, synthetic PGO, fat LTO and mimalloc.
In `capture`, A is `0ecda91` and B is `6275c39`. The first
four pairs ran AB BA BA AB. Other processes used 21.5 more CPU-s
during B in pair three. We kept all runs and added BA AB to assess
variation. Every run checked all 278 exports afresh with 162 accepts
and 116 rejects. Work and managed peak matched on every export.

[Arena](README.md#arena-virtual-time-and-elapsed-time) prices six
billion retired instructions at one virtual second on Mathlib.
We also report the same calculation on all inputs. The unqualified
counter and the separate user-mode counter had 100% coverage.
Intervals use paired Student differences or paired log ratios for
percentages. Each arm's own interval uses its repeated observations.
They describe run variation for fixed images. The local comparisons
are exploratory and intervals do not adjust for selection.

<details>
<summary>What did the other evaluator designs save?</summary>

In the [full comparisons](evidence/capture-arena.csv), `scope` used
the same control A for two candidates, in ABC CBA BAC CAB order.
The `saved_s` column gives seconds since the first report.
The [work and managed peak changes](evidence/capture-changes.csv)
are repeatable for each image. Neither candidate ships.

**B checked formal uniqueness with the universe summary.**
Each parameter name contributes at most one bit. Aliases contribute
the same bit. A population equal to the parameter count therefore
proves uniqueness. A [counter build](evidence/capture-scopes.csv)
skipped 700,072 of 765,706 map setups on Mathlib. Charged work fell
on 236 exports. All managed peaks matched. Yet the release added
0.684 ± 0.008 billion user instructions and took 0.56 ± 3.92 s longer.

On CSLib alone the release added 110 ± 5 million user instructions.
The compiler inlined a level substitution into one copy of `eval_new`,
whose size grew from 28,950 to 35,324 bytes. To check for effects of
recompilation, we also [ran both scope paths in one executable](evidence/capture-fixed.csv).
We selected the path at runtime, kept both functions out of line and
verified the work and managed peak against their respective releases.
B **saved** 172 ± 3 million user instructions on CSLib in four pairs.
Code generation matters enough to reverse the comparison. This test
does not isolate the effect of a single inlining decision.

**C encoded a one-variable stack in the handle.** Zero still meant
empty. Singletons counted down from the high end of the ID space,
and allocated rows counted up from the low end. Std saved 19.8 MiB
of managed peak, CSLib added 219.6 MiB, and the full time changed by
+0.06 ± 4.96 s.

A [separate CSLib run](evidence/capture-heaps.csv) logged graph sizes
at retirement and large allocations, matching both releases' charges.
Two graphs ended at 4,194,326 and 4,197,276 rows. Each had just crossed
the 4,194,304-row boundary, adding 128 MiB of row capacity. Their binding
tables each needed 16 MiB less. The managed total sums the workers'
individual peaks, which can occur at different times. Thread IDs are
local to each run. Use each thread peak once, even if it retired
several graphs.

In the local `growth` trial we added a contiguous capacity halfway
between each pair of powers of two. On C this recovered exactly
128 MiB, but CSLib took 0.63 ± 0.51 s longer than with C alone.
With the original bindings it saved no managed capacity. Both versions
used more instructions. A lower logical peak can come with extra copies.

The other local trials tested carrying one argument outside the binding
table (`overlay`), reusing verified application prefixes (`checked`),
marking direct variable edges (`edge`), materializing a shared prefix
(`cut`), copying it from an earlier call (`slice`) and building the
unreduced source graph for identity templates (`source`). For example,
`overlay` cut Std time by 2.14% [0.67%, 3.60%] in four blocks.
On CSLib the change was −1.06% [−2.92%, +0.85%] in six blocks and
user instructions rose 2.292% [2.291%, 2.293%].

We also tested outlining the reader (`outlined`), dispatching on
the lowest binding (`mask`, `lowbit`), examining the tag only for
open rows (`tag`), training only on the automatic worker profile
(`worker`) and adding argument-swapping lambdas to the generated
congruence proofs (`higher`). All local groups included 1,758
generated inputs before timing. Results matched apart from charges.

</details>

## How often can a declaration skip a universe scope walk?

**A wider summary saved 6.68 ± 3.53 billion instructions across
278 fresh checks.** Mathlib accounted for 4.42 ± 0.35 billion.
Elapsed time changed by −0.86 ± 3.73 s. Both elapsed time and RSS
remain uncertain.

| Intel Arena, mean ± 95% interval | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 84.75 ± 1.73 | 83.89 ± 2.74 | −0.86 ± 3.73 |
| Checker CPU (s) | 618.46 ± 6.36 | 614.09 ± 17.00 | −4.37 ± 15.71 |
| Mathlib, virtual (s) | 89.334 ± 0.054 | 88.597 ± 0.020 | −0.737 ± 0.058 |
| All exports, virtual (s) | 180.887 ± 0.420 | 179.774 ± 0.248 | −1.113 ± 0.588 |
| Peak RSS (GiB) | 8.87 ± 0.11 | 8.85 ± 0.40 | −0.01 ± 0.33 |
| Median RSS (GiB) | 5.65 ± 0.23 | 5.77 ± 0.25 | +0.12 ± 0.42 |

The checker already records which universe names an expression uses.
The first 15 names fit in a two-byte mask. Previously, a single
later name could force a walk through an entire proof. The
[scope summary](../../src/syntax/levels/helpers/substitution/scope.rs)
now uses the upper half of the codes to name exact sets of up to 127
parameters. Each expression still costs two bytes for this summary.
A hash collision cannot replace an earlier set. A missing entry or
untracked name sends the root through the ordered check. Closedness,
parameter uniqueness and typing remain separate obligations.

A [separate counter build](evidence/widescope-roots.csv) checked
each root against both the wider set and its original 15-bit subset.
On Mathlib, coverage rose from 996,204 to 1,106,679 roots, on CSLib
from 523,257 to 580,460 and on Std from 110,082 to 112,057.
The observer matched release work and managed peak on each file.

[Charged work](evidence/widescope-changes.csv) fell on seven exports
and stayed the same on the other 271. Managed peaks matched on all
278. A file that needs a wider mask can incur 524,272 bytes of
additional managed capacity and 32,768 work units at initialization.
If the budget lacks that headroom, the summary reports unknown.
Other inputs close to their resource limit can still change outcome.

Mathlib finished last in every run. Its last sample before the team
appeared moved by −3.05 ± 6.44 s. The process had used 1.30 ± 3.08
fewer CPU-seconds at that sample. Neither change is conclusive.
In a [separate Proofiler trace](evidence/widescope-traces.csv), the
candidate spent 36.19 s running, 8.59 s ready to run and 0.003 s
waiting for I/O on the Mathlib checking thread before the team began.
The eight workers each ran for 32.7–34.4 CPU-s. Across all exports,
30.6 of the 38.9 CPU-s with too few runnable threads came before
Mathlib started its workers.

**A minute still requires less work.** Perfect occupancy at the
measured CPU cost would take 76.76 ± 2.12 s. Even with no gaps we
would have to save 134 ± 17 CPU-s on this host.

<details>
<summary>Alternatives, controls and measurement</summary>

In [six local blocks](evidence/widescope-local.csv), CSLib elapsed
time fell 3.03% [1.46%, 4.57%]. Its first worker team appeared
0.251 ± 0.095 s earlier by the last sample before the thread count
rose. We sampled every 10 ms. Std changed by −0.005 ± 0.071 s.
Each block used one of the six orders of the control, the dictionary
and an encoding with eight direct bits and four of the remaining
eight bits per extra name. That encoding saved 0.060% [0.059%, 0.061%]
of CSLib user instructions. A second scheme used seven direct bits and required
every name compatible with the remaining nine bits to be in scope.
It saved 0.031% [0.030%, 0.031%] in four pairs. The dictionary saved
0.997% [0.996%, 0.998%].

The [full runs](evidence/widescope-arena.csv) used four pairs in
AB BA BA AB order. A is `b3ca345`, B uses the dictionary. The
i5-10210U ran native O3 with synthetic PGO, fat LTO, mimalloc 3.7.1,
three foreground files and automatic proof teams. Each run checked
all 278 exports afresh with 162 accepts and 116 rejections. The
release builds agreed on 1,758 generated controls and 41 targeted
cases including aliases, duplicate formals, open roots, conflicting
sets in the same slot and names beyond the mask. Comparisons allow
changes to work and capacity charges.

[Arena virtual time](README.md#arena-virtual-time-and-elapsed-time)
divides unqualified instructions by six billion. The suite total uses
the same conversion for comparison. Counter coverage was 100%.
Intervals use Student’s t on runs, within-block differences or paired
log ratios. RSS is the sum across concurrent checkers every 100 ms.
Local comparisons are exploratory. Splitting the elapsed change by user
instructions gives −0.448 ± 0.007 s from instruction count, −0.098 ± 1.969 s
from CPU time per instruction and −0.311 ± 1.919 s from the remaining
gap. The last term includes host competition. Host reads changed by
+1.8 ± 32.5 GiB and writes by +0.2 ± 7.6 GiB.

</details>

## When does skipping a binder repeat a proof?

A loop over consecutive Pi and lambda binders avoided storing the
inner graph nodes. On [Std](evidence/binder-local.csv) it saved
88.75 MiB of managed peak, 0.101 ± 0.090 GiB of peak RSS and
0.615% [0.610%, 0.620%] of user instructions. Elapsed time changed
by −0.065 ± 0.125 s. The cost surfaced on shared
terms. Each skipped node was a place to remember a verified judgment.

The [regression test](../../tests/value_graph.rs) starts with
`P₀ = Prop`, then uses the **same expression** as the domain and body
of `Pᵢ₊₁ = ∀ _ : Pᵢ, Pᵢ`. Checking the identity over `Pₙ` took
`2n + 8` graph steps on the control and `n² + n + 8` with the
loop at the [tested depths](evidence/binder-sharing.csv). At depth
1,024 that is 2,056 versus 1,049,608. The test compares depths 32
and 128 using the existing step counter. It passed on the control
and failed on the prototype.

**Checking for a dependency on the newest variable is insufficient.**
That restriction restored sharing on the first example and on an
open tail that reads only an older binder. Different source binders
can still give the same graph judgment. Build 512 wrappers over one
512-binder tail, using `D(x) = (fun _ : Prop => Prop) x` as the next
domain. The source names differ but disappear when forming the inner
Pi. Both loops charged 13,127,339 extra work units. Processing at most
one extra Pi before returning to ordinary memoization reduced this
to 14,310. On Std, processing one extra Pi or lambda saved 51.1 MiB
of managed peak and 0.458% [0.456%, 0.460%] of user instructions.
The elapsed change was −0.123 ± 0.223 s and peak RSS changed by
+0.046 ± 0.092 GiB. These are local prototypes. Only the scaling test
is part of the checker test suite.

<details>
<summary>How to reproduce the sharing check and read the exploratory trials</summary>

```sh
cargo test --locked --features cache-stats --test value_graph shared_pi_inference
```

The sharing cases ran on two proof threads with 8 MiB of leading
spaces to enter the worker path. Work and capacity are from release
binaries. The control and unbounded step counts come from separate
counter builds with matching charges. The `fan` input captures an
outer variable under twelve binders. The `dependent` input uses
`C₀ = Prop`, `Cᵢ₊₁ = ∀ _ : D(#0), Cᵢ` and distinct wrappers
`∀ x : Prop, ∀ yᵢ : D(x), Cₙ`. A balanced binary type constructor
combines them. Invalid variants put an ill-typed argument in a
discarded position. All variants rejected them.

All three local trials used `b3ca345` as A. The `binding` trial ran
the unbounded loop, a substitution program for binder bodies and a
slot for a nonadjacent binding. The `graph` trial compiled local
lambda bodies, combined hash and vacancy tests with SIMD or loaded
a whole context row with SIMD. The `bounded` trial tried a variable
next to its domain, then a single additional Pi and finally a
single additional Pi or lambda. These lists give B, C and D in order.
The dependency guard was a scaling control only.

Each group ran ABDC BCAD CDBA DACB on the i5-10210U with native O3,
synthetic PGO, fat LTO and mimalloc 3.7.1. Each passed 1,758 generated
controls, allowing cost changes. We repeated the graph trial with two
PMU events after five events yielded under 41% coverage. The reported
trials have 100% coverage. Intervals are paired 95% Student intervals
on differences or log ratios.

</details>

## Can adjacent expressions share CPU cache lines?

The [context cache](../../src/check/environment/kernel/dag.rs) keys each result
by expression slot, captured binding and universe instance. The previous
hash scattered neighboring slots across the table. Adding a fixed offset
for each binding and instance keeps those slots together. Four 16-byte
entries fit in a 64-byte line. Lookups still verify the stored key
on every hit. Capacity, growth and substitution rules are unchanged.

**Adding the offsets saved 2.33 ± 0.92 billion instructions** across
278 fresh checks. Mathlib accounted for 0.264 ± 0.032 of the 0.388 ± 0.154
virtual seconds saved. Elapsed time and RSS changes remain uncertain.

| Mean ± 95% interval | Before | After | Paired change |
| --- | ---: | ---: | ---: |
| All exports, elapsed (s) | 85.31 ± 0.84 | 83.78 ± 2.67 | −1.52 ± 3.19 |
| All exports, CPU (s) | 622.47 ± 4.84 | 613.94 ± 12.16 | −8.53 ± 14.08 |
| Mathlib, virtual (s) | 89.663 ± 0.025 | 89.398 ± 0.015 | −0.264 ± 0.032 |
| All exports, virtual (s) | 181.473 ± 0.131 | 181.085 ± 0.024 | −0.388 ± 0.154 |
| Peak RSS (GiB) | 8.78 ± 0.06 | 8.90 ± 0.14 | +0.13 ± 0.19 |
| Median RSS (GiB) | 5.75 ± 0.13 | 5.69 ± 0.15 | −0.06 ± 0.21 |

**Why is the wall time still above one minute?** At the measured
CPU cost, perfect use of eight logical CPUs would take 76.74 ± 1.52 s.
To finish in 60 s we need to save at least 134 ± 12 CPU-s at this
rate. In a [separate Proofiler run](evidence/context-traces.csv), the
eight Mathlib workers each ran for 33.5–35.6 CPU-s. Of 41.5 CPU-s
with too few runnable threads, 34.5 came before they started. Even
halving their 276.1 CPU-s and dividing the rest evenly from the
observed start at 44.84 s gives a 62.1 s finish. That projection
holds the start time fixed and assumes no further waiting.

<details>
<summary>What changed in the cache and on the CPU?</summary>

On Std the [context hit rate](evidence/context-counters.csv) barely
moved, from 64.393% to 64.395%. CSLib went from 54.033% to 54.034%
and Con Leche from 64.216% to 64.234%. We collected the counters
separately from timings. On the same Std export,
[L2 demand-read misses](evidence/context-l2.csv)
fell 6.03% [5.13, 6.93] and user cycles fell 2.19% [1.72, 2.66].
These CPU events cover the process. They cannot isolate a particular
load. In the [instruction runs](evidence/context-std.csv), Std elapsed
time fell 1.15% [0.25, 2.04] and user instructions fell 0.131%
[0.128, 0.135].

The full runs saved 2.653 ± 0.013 billion user instructions. Splitting
the [elapsed change](README.md#arena-virtual-time-and-elapsed-time)
by those instructions gives −0.190 ± 0.002 s from instruction count,
−0.876 ± 1.761 s from CPU time per instruction and −0.458 ± 2.012 s
from the remaining gap. Host memory reads fell by 48 ± 30 GiB and
writes by 7.6 ± 3.8 GiB. The memory counters cover the whole machine.
Other host CPU use changed by −7.6 ± 18.6 CPU-s.

**Placement also changes which keys collide.** Combining the slot
and offsets with XOR saved 19.53 ± 11.44 CPU-s on full Arena. Elapsed
time changed by −2.64 ± 3.38 s. One additional declaration needed a
retry in `bugs/rec-missing-ih`. Logical work there rose 8.11%.
Addition preserved the original retry count and peak charge on that input.

[Work or managed memory charges](evidence/context-charges.csv) changed
on 160 exports. The largest work increase was 0.192% on
`perf/prop-struct-projections`. The largest managed peak increase was
2.25 MiB on CSLib. These charges affect which inputs fit a resource
budget. RSS in the table measures concurrent processes every 100 ms.

[Five rules](evidence/context-small.csv) checked the 271 smallest
exports in a diagnostic build. The control uses the old product hash.
XOR and addition keep the old binding and instance multipliers.
Two further variants fold the source block number into the slot
or the binding before mixing. A block has the initial table size.
Addition had the fewest context misses and raised no input's work by
more than 0.20% in that subset. The release builds reproduced the
diagnostic work and peak charges on all 271.

The [full runs](evidence/context-arena.csv) used four pairs per
comparison in AB BA BA AB order. A is always the `2de4419` checker.
B is either XOR or addition, as indicated by the comparison column.
The i5-10210U ran native O3 with synthetic PGO, fat LTO, mimalloc 3.7.1,
three foreground jobs and automatic workers. Every run checked all
278 exports afresh, accepted 162 and rejected 116. Each build passed
1,758 generated controls. [Arena virtual seconds](README.md#arena-virtual-time-and-elapsed-time)
use unqualified instructions. Std instruction blocks ran ABDC BCAD
CDBA DACB, with A–D as in the five-rule comparison. Std L2 blocks
used all six orders for control, XOR and hashed four-row groups,
then AB BA BA AB for control and addition.
Counter coverage was 100%. Intervals use Student’s t on runs, paired
differences or paired log ratios. The Std comparisons were exploratory.

</details>

## What did the two clocks tell us?

**Checking for loose variables saved 7.63 ± 0.01 billion user instructions.**
The [expression store](../../src/syntax/expressions.rs) represents them
with a bitmap or a range. Both encode absence as zero. Five decisions in
the evaluator need only that test. They can skip decoding the depth and
counting leading zeros.

We compared the `8a63643` kernel (A) with the direct test (B) in
[four full pairs](evidence/loose-arena.csv), AB BA BA AB. Every run
checked 278 fresh exports, accepted 162 and rejected 116. Work and
managed peaks matched for every export. The i5-10210U used native O3,
synthetic PGO, fat LTO, mimalloc 3.7.1, three foreground files and
automatic worker counts. All events had 100% coverage.

| Seconds, mean ± 95% Student interval | A | B | Paired B − A |
| --- | ---: | ---: | ---: |
| Mathlib, [Arena rate](README.md#arena-virtual-time-and-elapsed-time) | 90.442 ± 0.035 | 89.702 ± 0.048 | −0.740 ± 0.021 |
| Other 277, same rate | 93.005 ± 0.348 | 92.476 ± 0.171 | −0.529 ± 0.192 |
| All 278, same rate | 183.447 ± 0.383 | 182.178 ± 0.217 | −1.269 ± 0.190 |
| All 278, user-mode instructions only | 181.0745 ± 0.0020 | 179.8033 ± 0.0009 | −1.2712 ± 0.0022 |
| All 278, elapsed | 87.09 ± 2.08 | 85.93 ± 1.66 | −1.16 ± 2.14 |

The elapsed change is uncertain. Peak RSS changed by −0.03 ± 0.39 GiB
and median RSS by +0.04 ± 0.15 GiB, sampling concurrent checkers every
100 ms. Neither host reads nor writes changed conclusively.

**What would get us below 60 seconds?** B used 628.1 ± 12.1 child CPU-s.
Even with perfect occupancy, we need to remove 148.1 ± 12.1 CPU-s at
that service rate. Mathlib finished last every time. Its first sample
with workers came at 46.1 ± 2.9 s, with 277.3 ± 5.1 CPU-s left.
Halving this remaining work and splitting it perfectly eight ways
projects a finish at **63.3 ± 2.9 s**. That estimate takes the time
of the preceding two-thread sample relative to first sighting and adds
one sixteenth of the remaining task clock at the first ten-thread sample.
The widest sample gap was 132 ms. Move dispatch earlier as well as
reducing evaluator work.

In one separate [Proofiler capture](README.md#proof-timelines), the
eight Mathlib workers each ran for 33.8–35.7 CPU-s. Across the suite,
32.6 of 39.2 CPU-s with too few runnable threads came **before** those
workers started. The Mathlib checker itself spent 37.9 s running and
11.0 s ready but waiting to run. These observations distinguish a late
start from uneven worker loads. One trace cannot establish repeatability.

<details>
<summary>Can we start workers earlier or make their code fit better?</summary>

**Earlier work can leave a new gap.** We kept the same checker
(`2de4419`), three foreground lanes and five background lanes. A starts
the three largest inputs first. B reserves the first two, then chooses
the smallest large input at least as big as the remaining bytes divided
by six available logical CPUs. This moved Con Leche ahead of Euler.
Both orders still checked all 278 exports and matched every decision,
work charge and managed peak.

In [one Proofiler trace per order](evidence/order-traces.csv), B
increased mean running threads from 5.43 to 6.38 during seconds 4–8.
During seconds 12–16 they fell from 7.81 to 3.90. The first team
finished before the next was ready. Mathlib workers began at 48.95
and 49.75 s. In [two separate full pairs](evidence/order-arena.csv)
(AB, BA), elapsed time changed by +1.18 ± 8.58 s. The Mathlib virtual
clock changed by +0.09 ± 0.19 s, all exports by +0.87 ± 3.32 s
and the user-only total by +0.0007 ± 0.0089 s. These are 95% paired
Student intervals. Other host work varied, including formatting during
the first A run. Two pairs leave the timing effect unresolved.

**Fewer instruction-cache misses did not establish an elapsed gain.** We
[outlined](evidence/demand-sizes.csv) `read` and `mk` (layout B),
`derive`, `require_type_equal`, `projected_type` and `applied_type` (C), or both (D). B reduced the combined size of
`eval_new` and `derive_miss` from 135,711 to 98,428 bytes. Sizes sum
the named symbols from `nm -S`. Zero means no standalone symbol.
On Std, D reduced [instruction-cache misses](evidence/demand-fetch.csv)
by 15.87% [14.88, 16.85] and undelivered micro-ops by 2.51%
[2.07, 2.95]. User instructions rose 5.56% [5.55, 5.57] and CPU
time rose 1.79% [1.22, 2.36]. We kept the existing inlining.

[Std trials](evidence/demand-std.csv) used four blocks per group,
ABDC BCAD CDBA DACB. A is the unchanged checker. Settings match the
full comparison above. We collected `instructions` and `instructions:u`
together, then `icache_64b.iftag_miss:u` and `idq_uops_not_delivered.core:u`
in separate layout runs. Coverage was 100%. Intervals on percentage
changes use paired log ratios and are exploratory. Each group also
matched the control on 1,758 generated inputs, allowing cost changes.

* **Scope** parsed constant records directly (B), used scope summaries
  before creating a checking session (C) or delayed open template
  arguments (D). B and C each saved less than 0.06% of user instructions.
  D increased elapsed time by 3.66% [1.72, 5.65].
* **Graph** reused signature checks according to argument dependencies
  (B), checked private applications without building a result where
  possible (C) or started two operand probes together (D). CPU time
  rose 1.30% [0.06, 2.56], 4.20% [3.35, 5.06] and 4.48% [3.17, 5.81].
* **Demand** reused the parent's resolved binding for short calls (B),
  compiled signatures around individual unsupported domains (C), or
  tried reduction before synthesizing proof types (D). C and D saved
  0.109% [0.105, 0.113] and 0.186% [0.182, 0.189] of user instructions.
  Neither resolved elapsed time. B added 1.96% [1.95, 1.97].
* **Placement** classified three decimal spans with two overlapping AVX2
  loads (B), kept consecutive expression IDs together (C) or hashed
  four-row blocks (D). B added 0.054% [0.051, 0.057] of user instructions.
  D took 1.90% [0.83, 2.98] longer. We took C to full Arena.
* **Closed** probed argument contexts before reading syntax for closed
  applications (B), included closed prefixes (C) or added prefetches
  there (D). User instructions rose 0.123% [0.119, 0.128],
  0.185% [0.180, 0.190] and 0.579% [0.575, 0.583].

</details>

<details>
<summary>Which alternatives did we test on Std?</summary>

The [individual measurements](evidence/clocks-local.csv) record the
execution order within each of four blocks per experiment. A is the
unchanged kernel in each block. Screen results are exploratory, with
nominal 95% intervals on paired log ratios. The full suite above includes
Std and uses fresh runs.

* **Evaluator** tested consecutive argument spans (B), checked signature
  prefixes (C), identity universe substitution (D), an empty context key
  outside the key space (E), the direct binding test (F) and retaining
  the head row after walking an application (G). F saved the most user
  instructions, 0.640% [0.635%, 0.645%]. The full suite used this binary.
* **Index** tested in-place growth (B), outlining growth (C) and both
  (D). D saved 16 MiB of managed peak and used 0.677% [0.671%, 0.682%]
  more user instructions. Its elapsed change of −11.4% [−18.7%, −3.4%]
  was sensitive to the run set. An earlier four blocks of the same
  binaries gave +5.0% [−4.7%, +15.6%]. We retain their times separately
  as `index-sensitivity` and omit multiplexed counts at 66% coverage.
* **Pilot** tested avoiding a repeated argument hash (B), delaying
  binding until the body of a known call (C) and using the universe
  coverage bitmap to check parameter uniqueness (D).
* **Private** used the direct binding test as control. Skip context
  publication for an apparently single-use application in original
  terms (B), typed templates (C) or both (D). Charge skipped subtrees
  to the existing conflict guard. C used 0.441% [0.440%, 0.443%] fewer
  user instructions. D used 2.372% [2.369%, 2.375%] more.

Pilot and private used native O2 builds without PGO or LTO. The other
two experiments used the same release settings as the full comparison.

</details>

### Did fewer instructions buy us time?

We kept `2de4419`. The next build skipped the capture mask on closed
expressions and simplified the arithmetic for neutral applications.
Across [four fresh pairs](evidence/reader-arena.csv) in the same AB BA
BA AB order, it saved **1.04 ± 0.51 virtual seconds** on the 278 exports,
including **0.396 ± 0.048** on Mathlib. Elapsed time went from
87.26 ± 3.94 to 88.29 ± 1.17 s. The paired change of **+1.03 ± 3.24 s**
allows both a speedup and a material regression. The first three pairs
alone gave +2.01 ± 1.61 s. All runs matched verdicts, charged work and
managed peaks. The intervals are 95% Student intervals.

Mathlib finished last every time. The last sample before its workers
appeared shifted by +1.62 ± 2.62 s and the time remaining by
−0.60 ± 2.76 s. Host memory reads rose by 14.5 ± 18.8 GiB. These data
cannot isolate a cause. In a second Proofiler trace, this time on the
candidate, 30.2 of 35.6 CPU-s with too few runnable threads again
preceded the Mathlib workers.

<details>
<summary>How did the Std trials compare?</summary>

The [Std measurements](evidence/reader-std.csv) retain the order and
build digest for each of four blocks. Compare against A within a block.
Intervals below use paired log ratios at 95% without adjusting for
multiple comparisons. Only `probe` and `reuse` used native O2 without
PGO or LTO. All other experiments used the full release settings.

* `probe` and `application` tested reading application operands early
  during universe checks, skipping empty captures, keeping the head
  row from the spine walk and checking the application tag first.
  Keeping the head saved 1.216% [1.215, 1.217] of user instructions
  in the pilot. The release version using the row's own ID added
  0.019% [0.015, 0.024].
* `reader` tested the capture and neutral changes separately and
  together. The combination (D) saved 0.853% [0.850, 0.857] of user
  instructions. We also disabled edge hints and neutral hints separately
  to measure the work each avoids.
* `branches` and `lines` compared that same combination with the control.
  Counting two events at a time gave full coverage. L2 line fills
  increased by 2.66% [1.13, 4.21]. The changes in user cycles (+0.14%
  [−0.76, 1.05]) and branch misses (−0.16% [−0.59, 0.27]) were
  inconclusive. These are Std counters only.
* `reuse` and `reuse-pgo` tried skipping covered children before
  scheduling, comparing previously reduced terms and caching a
  function type on its lambda. Skipping children saved 1.035%
  [1.032, 1.038] of user instructions in the pilot but just 0.029%
  [0.026, 0.033] in the release build.

</details>

### How stable are the clocks under load?

In [three full checks](evidence/intel-clocks.csv) of the same `8a63643`
binary, elapsed time ranged from 135.2 to 196.8 s. Other host work
occupied 2.56 to 4.10 logical CPUs on average. Both instruction counters
and `task-clock` recorded 100% coverage on every export. We used the
i5-10210U, synthetic PGO, native O3, fat LTO, mimalloc 3.7.1, three
foreground files and automatic proof teams. The inputs were on tmpfs.

| Seconds, mean ± 95% Student interval | Mathlib | All 278 |
| --- | ---: | ---: |
| Elapsed | 156.5 ± 79.3 | 157.7 ± 84.4 |
| Virtual, Arena event (`instructions`) | 91.30 ± 0.89 | 188.08 ± 5.84 |
| Virtual, user mode (`instructions:u`) | 89.8382 ± 0.0007 | 181.0760 ± 0.0013 |
| CPU service (`task-clock`) | 355.9 ± 23.3 | 734.4 ± 66.8 |

Use the user-mode count to find small changes in evaluator work. Check
the unqualified event too. Work moved into the OS can disappear from
the user count. The same fixed instruction cost applies to both series.
The variation between them shows how much the choice of event matters.
Every elapsed measurement includes process launch and the perf wrappers.
The full-suite timer also includes comparing all reports.

### Did the application hash save time?

The [application hash change](../../src/check/environment/kernel/dag/heap.rs)
reduced instructions on [all 278 exports together](evidence/hash-slices-arena.csv).
We measured `8b77ab3` and `8a63643` in four blocks, AB BA BA AB, using
native O3, synthetic PGO, fat LTO and mimalloc on the i5-10210U. Values
are means ± 95% Student intervals. The change uses within-block differences.

| Seconds | Before | After | Change |
| --- | ---: | ---: | ---: |
| Mathlib, virtual (user) | 91.8438 ± 0.0005 | 89.8374 ± 0.0008 | −2.0064 ± 0.0011 |
| Full suite, virtual (user) | 184.8375 ± 0.0008 | 181.0747 ± 0.0013 | −3.7629 ± 0.0015 |
| Full suite, elapsed | 140.89 ± 18.15 | 133.72 ± 7.66 | −7.17 ± 16.25 |

These [virtual times](README.md#arena-virtual-time-and-elapsed-time)
apply Arena's 6 billion instructions per second to **user-mode** counters.
The public runner requests unqualified instructions. Mathlib accounted
for 49.6% of the candidate's counted work. The [isolated Std and Euler
checks](evidence/hash-slices-local.csv) also saved instructions.

At the measured service rates, the [paired decomposition](README.md#timing-variation)
assigned −1.85 ± 0.07 elapsed seconds to fewer instructions, +2.04 ± 3.19
to CPU cost per instruction and −7.36 ± 15.65 to time outside checker
service. Other host activity consumed 284–490 CPU-seconds per run.
This leaves the wall-time effect unresolved. A separate Proofiler capture
found 162.6 CPU-seconds of runnable wait among Mathlib workers. It would
be a mistake to attribute those waits to a lack of proof work.

## How much CPU time must we save?

**Intel Arena took 84.66 ± 2.75 s** on `23abf38` after
[compiling more signatures and skipping directory lookups](#which-graph-operations-can-we-skip).
The [four paired runs](evidence/graph-plans-arena.csv) for the second
change show lower memory traffic. The time difference remains uncertain.

At 624.55 ± 8.67 CPU-s per suite, even perfect scheduling on eight
logical CPUs would take 78.07 ± 1.08 s at the measured service rate.
Reaching a minute would require saving at least **144.55 ± 8.67 CPU-s**.
The ± values are 95% Student intervals on the mean.

## Which graph operations can we skip?

The first change removes the domain separator opcode. Each set bit
of a [signature header](../../src/check/environment/kernel/dag/program.rs)
marks the last word of an expression, including the result. Counting
the set bits gives the arity. The first domain is already evaluated.
The checker still checks every argument before using it in later types.
Regression tests exercise both ends of the range, including a bad last
argument in a 32-argument call.

On Std the bitmap saved 1 MiB of managed peak at the old compilation
cutoff. Letting the compiler use all 32 words for expressions raised that
peak by 10 MiB relative to the original. This enabled 100,177 more
signature executions and avoided 1,439,235 context probes. The
[probe counts](evidence/graph-plans-probes.csv) are separate diagnostic
runs. The two-word design and an additional reuse check had no clear
time advantage over the single word in the same four blocks.

For the second change, an [application](../../src/check/environment/kernel/dag/heap.rs)
must be newer than its head and all its arguments. The next row after
the newest of these is an exact location to try, independent of how
the arguments were grouped. If that row does not exist, no matching
call exists. If a different call already owns it, the directory still
resolves every other key. We compare all edges for a hit and charge
the extra scans for conflicting candidates. On Arena's Euler export,
14,458,531 calls hit that first row. Total directory probes for
nodes and bindings went from 101.92 million to 76.38 million.

We used four blocks per comparison on the i5-10210U with native O3,
synthetic PGO, fat LTO and mimalloc. Each [full run](evidence/graph-plans-arena.csv)
checked 278 fresh exports with 162 accepts and 116 rejections. In
the domain comparison A is `d3ec4e1`, B is two words, C adds reuse
and D is `12236c7`. The [individual exports](evidence/graph-plans-local.csv)
omit the reuse arm and use C for the bitmap. The application comparison
uses a fresh `12236c7` as A and `23abf38` as B in both files.
Brackets give 95% intervals on paired log ratios.

| Intel Arena | Time change | CPU time | Instructions | L2 fills | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| Signature bitmap | −0.32% [−3.16, +2.61] | −0.02% [−1.69, +1.67] | −0.590% [−0.591, −0.589] | +0.91% [+0.39, +1.44] | −1.80% [−6.01, +2.60] |
| Direct application lookup | −2.53% [−7.33, +2.52] | −1.71% [−4.23, +0.88] | −0.474% [−0.4744, −0.4733] | −1.34% [−2.17, −0.50] | −0.68% [−6.07, +5.02] |

For the second change, median RSS fell 4.20% [0.43, 7.82].
Host reads fell 6.14% [1.68, 10.40] and writes 5.99% [3.82, 8.11].
These include traffic from other processes. Branch misses rose 4.50%
[4.40, 4.59]. The work meter includes extra comparisons of matching
heads and arities. Charges rose by at most 0.52% on 121 exports and
fell on two.

Direct lookup reduced the managed peak on 15 exports and raised
it on five. Cedar saved 172 MiB and Mathlib needed 123 MiB more.
The checker charges allocations across all workers. The probe counts
alone cannot explain where the peaks moved. The [Proofiler traces](evidence/graph-plans-timeline.csv)
give one observation per build. On the final build, Mathlib's
eight workers ran for 34.06 to 35.91 CPU-s each. The four physical
cores accumulated 154.63 to 158.26 scheduled seconds per core across
both siblings over the full suite. There were too few runnable threads
for 38.21 CPU-s. Worker samples in `eval_new` still accounted for
about 184 CPU-s, including inlined operations. These are single-trace
observations, subject to sampling error and throttling.

### Do these changes transfer to Zen 3?

The [latest Windows comparison](evidence/graph-wrapper-zen.csv) includes
the quotient fix in `8b77ab3` and all changes since `2da6d19`. It measures
their combined effect. The [earlier comparison](evidence/graph-plans-zen.csv)
ends at `23abf38`.

| Zen 3 | Pairs | Seconds | Time change | Instructions | Peak RAM |
| --- | ---: | ---: | ---: | ---: | ---: |
| Arena | 4 | 28.66 → 27.60 | −3.70% [−4.48, −2.92] | −1.10% [−1.14, −1.05] | −4.56% [−5.73, −3.37] |
| Navier–Stokes | 4 | 24.82 → 24.12 | −2.80% [−3.31, −2.29] | −0.98% [−1.02, −0.94] | +4.03% [+1.71, +6.41] |
| Both short GRH proofs | 2 | 39.66 → 38.04 | −4.09% [−5.93, −2.22] | −1.48% [−1.67, −1.28] | −0.56% [−7.99, +7.47] |
| formal-math (10) | 4 | 73.83 → 72.43 | −1.91% [−2.19, −1.62] | −1.43% [−1.46, −1.39] | +5.30% [+3.60, +7.02] |

Both builds used synthetic PGO and fat LTO. They matched all 278 Arena
verdicts and accepted every other proof shown. Each pass sums time and
instructions and takes the largest peak working set. Brackets give 95%
Student intervals on paired log ratios. Two pairs give little information
about variability. Navier–Stokes also used more managed capacity, rising
from 12.40 to 13.21 GiB in every pair under the 16 GiB limit.

The 27 published OpenAI proofs took 133.11 → 128.67 s in one pass.
The overview keeps the broader OpenAI comparison while source checks run.

Both builds accepted all 56 Alpoge exports. A single paired pass took
623.71 → 604.44 s, retired 17.7283 → 17.5263 trillion instructions
and peaked at 8.40 → 8.12 GiB. One pass gives no run-to-run interval.
Both builds declined Fermat's Last Theorem at record 664,430,506 under
the 16 GiB managed limit. Its time is excluded.

## How much work remains after the evaluator replacement?

In the original comparison, Arena took 83.32 ± 0.70 s after the compact
proof fix (`2da6d19`).
At the measured CPU cost, even perfect scheduling on eight logical
CPUs needs 78.55 ± 0.40 s. A minute requires saving at least
**148.43 ± 3.20 CPU-s** (23.62 ± 0.39%) at that service rate.

We used the [same pair of revisions as on Zen 3](README.md#paired-branch-measurements).
Each of [eight fresh runs](evidence/compact-parent-arena.csv) checked
all 278 exports on the i5-10210U with native O3, synthetic PGO, fat LTO
and mimalloc. All matched 162 accepts and 116 rejections. The order
was AB, BA, BA, AB. The ± values give 95% Student intervals on means.
Brackets give 95% intervals on paired log changes. This comparison
includes all intervening changes. The [separate shortcut test](evidence/compact-recovery-arena.csv)
isolates the last code change.

| Intel Arena | `17db52a` (A) | `2da6d19` (B) | Paired change |
| --- | ---: | ---: | ---: |
| Wall time (s) | 123.27 ± 2.13 | 83.32 ± 0.70 | −32.41% [−33.98, −30.81] |
| CPU time (s) | 947.07 ± 9.62 | 628.43 ± 3.20 | −33.64% [−34.44, −32.84] |
| Instructions (billions) | 1494.090 ± 0.007 | 1120.255 ± 0.005 | −25.021% [−25.022, −25.020] |
| L2 fills (billions) | 52.13 ± 0.20 | 24.86 ± 0.13 | −52.30% [−52.47, −52.14] |
| Peak RSS (GiB) | 10.31 ± 0.36 | 9.13 ± 0.29 | −11.36% [−14.88, −7.70] |
| Median RSS (GiB) | 5.21 ± 0.23 | 5.85 ± 0.12 | +12.44% [+6.16, +19.10] |

## Which checking paths can we remove?

Kefir now uses the value graph by default. We removed both the old
closure machine and the separate evaluator for closed types. Graph failure
can still mean an unfinished proof. The ordinary rules discharge those
obligations and supply evidence for rejections.

### Would eliminating all retries get us under a minute?

The [four Proofiler traces](evidence/compact-timeline.csv) of
`2da6d19` suggest we also need to reduce work **inside** the graph.
The checker occupied 93.99 ± 1.10% of the eight logical CPUs. The four
physical cores averaged 156.9, 158.5, 156.5 and 158.2 scheduled seconds
per check across both siblings. Too few runnable threads accounted for
34.4 ± 3.4 CPU-s. Even perfect occupancy would need 78.30 ± 0.15 s at
the measured rate in these traces. This calculation uses child CPU time.
An interrupt can consume scheduled time without charging a child.

Workers used 526.8 ± 0.8 scheduled seconds. We attributed 404.7 ± 3.1
to samples landing in graph code. As an optimistic test, remove every
remaining worker sample and all unsampled worker time, including useful
library work. The estimate still exceeds the 480 CPU-s budget by
24.2 ± 3.5 CPU-s. The [previous build](evidence/cleanup-timeline.csv)
also exceeded the budget in this test. It assumes a constant service
rate and unchanged graph work.

[`eval_new`](../../src/check/environment/kernel/dag.rs) handles a missed
context lookup. It accounted for 192.3 ± 2.0 scheduled seconds, including
inlined operations. A miss can be a first visit or a rebuild.

The estimate weights each thread's leaf samples by its scheduled time.
We alternated periods of 43,000,019 and 31,000,013 cycles in ABBA order.
Across the four runs, 30,476 to 41,585 throttling events per trace
and inlining limit attribution. The 95% intervals measure run variation.
They exclude systematic sampling error. Uncertain exits accounted for
at most 12 ms of CPU time per capture. All 278 verdicts and charges
matched the untraced build.

In [eight separate full checks](evidence/compact-topdown.csv), the
front end accounted for 29.38 ± 0.14% of slots, bad speculation for
14.38 ± 0.04%, retiring for 36.61 ± 0.08% and the back end for
19.62 ± 0.22%. The [earlier measurements](evidence/cleanup-topdown.csv)
gave a similar breakdown. Four blocks alternated the supply and recovery groups
in ABBA order. Each group covered its entire run. On this four-wide
Intel CPU with two hardware threads per core, use twice the sum of
`thread_any` cycles as the slot count. The two retiring estimates
differed by −0.01 ± 0.13 percentage points. These counters include
other host work (10.9 ± 2.9 CPU-s per run). They cannot tell us how
much a code change will save.

### Would retaining every context row help?

Across all 278 exports, [the direct cache](evidence/compact-context.csv)
evicted 396.8 million entries. Counting evictions alone overstates the
opportunity. Of 428.2 million direct build attempts, 387.0 million
had no earlier usable publication in the same table. Only **9.63%**
had one. Those repeats covered **3.51% of the logical steps** inside
direct builds. These fractions describe the observed lookup sequence.
Retaining more entries could change later lookups and their cost.

We recorded every successful publication in a separate set owned by
the same graph. At each direct miss we looked up the expression slot,
captured binding and universe instance before descending. We also
counted an original available to an identity template. The converse
would skip premises of the original. Each outermost repeated build
owns its whole step interval, so nested repeats count once. A failed
attempt adds no entry. The diagnostic never returned a value from
the extra set.

The [protected lookup](../../src/check/environment/kernel/dag.rs) is
live. After expensive collisions it recovered 28.9 million values in
76.8 million queries (37.65%). We counted these separately from direct
builds. The next experiment should reduce the cost of constructing a
value on its first visit. Expanding the direct cache only targets
repeated work.

Two independent diagnostic passes gave identical counts on every
export. The totals include 2,845 nonempty graphs across 239 inputs.
Hits, misses and admissions agreed with the existing cache counters.
All 278 verdicts, work charges and managed peaks matched the release
build. The additional sets consume real memory outside that ledger.
We excluded these runs from all timing and RAM comparisons.

### What was live?

On six [large Arena inputs](evidence/graph-coverage.csv), 1,367,158
worker attempts succeeded on the graph. All 13,154 misses succeeded
on the next path. Deleting that path would discard real work. The
separate closed-type evaluator completed just 34 equalities on those
same inputs. Those now use ordinary conversion.

The largest cause of replay was expanding a compact natural number into
successive predecessor calls. We compared three policies on Std, Cslib
and Mathlib. Each row is one diagnostic pass over the three files.
Counts describe attempts, so a retry can appear twice.

| Policy | Graph misses | Resolved on worker | Unfinished on worker |
| --- | ---: | ---: | ---: |
| Stop at 64 | 10,568 | 10,568 | 0 |
| Remove the guard | 2,262 | 2,244 | 18 |
| Allow a step when the recursive result is unused | 9,735 | 9,735 | 0 |

The unguarded run spent over 3.59 billion steps in the 18 unfinished
attempts. The third policy used the binder mask to skip recursion when
the successor branch ignored its induction hypothesis. On these inputs
that avoided 833 misses. We withdrew the change after checking a proof
outside Arena.

### Why did fewer graph misses make a later proof slower?

On Zen 3, [two balanced pairs](evidence/compact-retry.csv) isolated
the shortcut on the compact proof from lsernau/grh-lean. Removing it
(`9527903` → `d63e066`) cut time from 39.59 to 22.64 s, a change of
−42.83% [−45.31, −40.23]. Instructions fell 10.56% [10.48, 10.64].
Both builds checked 204,583 declarations each time. These are PGO and
fat LTO builds with 95% intervals on paired log ratios. The small
sample makes the time interval sensitive to individual runs.

We then logged worker attempts in [21 diagnostic runs](evidence/compact-diagnostic.csv).
Each policy ran once with counters and without PGO. Durations in that
file locate delays within a run. They do not enter the speed comparison.

| Change from the earlier evaluator | Worker steps at declaration 138,928 | Storage failures | Serial recovery | Parallel recovery at 153,061 |
| --- | ---: | ---: | ---: | ---: |
| Neither change | 2,374,077 | 0 | — | — |
| Rigid normalization only | 2,374,077 | 0 | — | — |
| Large natural cases only | 33,937,454 | 2 | 15.96 s | 0.66 s |
| Both changes | 33,937,454 | 2 | 15.97 s | 0.67 s |

Declaration 138,928 never used the shortcut. Its first attempt exhausted
worker storage and the cold retry failed again after 47,740,548 steps.
Enabling the shortcut only for earlier symbol 891328 reproduced both
storage failures. Excluding that symbol also reproduced them. Earlier
work on the same lane can change later costs. These tests do not
identify a particular displaced cache entry. Declaration 153,061 hit
the worker step limit and needed a separate parallel check.

The other runs restricted which branches could use the rule or capped
their continuation using the existing 16,384-step argument budget.
The stricter test for two unused bindings restored the original work
charge here by admitting zero cases. We removed the shortcut in
`2da6d19`. A regression test checks the graph decision at 63, 64 and
`u64::MAX` separately from the final verdict on valid and invalid proofs.

On Intel, [four fresh pairs](evidence/compact-recovery-arena.csv) compared
`9527903` (A) with `2da6d19` (B) in AB, BA, BA, AB order. All eight
runs matched 162 accepts and 116 rejections. The extra instructions
are measurable. The time and RSS differences remain uncertain.

| Full Arena | A | B | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall time (s) | 84.13 ± 2.96 | 83.62 ± 0.84 | −0.59% [−3.86, +2.80] |
| CPU time (s) | 627.74 ± 5.59 | 627.88 ± 2.01 | +0.02% [−0.92, +0.97] |
| Instructions (billions) | 1114.681 ± 0.002 | 1120.259 ± 0.005 | +0.5005% [+0.4999, +0.5010] |
| L2 fills (billions) | 25.02 ± 0.05 | 24.93 ± 0.07 | −0.37% [−0.62, −0.11] |
| Peak RSS (GiB) | 9.00 ± 0.55 | 8.79 ± 0.26 | −2.35% [−7.83, +3.46] |
| Median RSS (GiB) | 5.81 ± 0.19 | 5.73 ± 0.08 | −1.37% [−5.55, +3.00] |

### What did cleanup cost?

We ran two [four-block experiments](evidence/cleanup-arena.csv) on the
i5-10210U with native O3, synthetic PGO, fat LTO and mimalloc. Each
invocation checked all 278 exports and matched 162 accepts and 116
rejections. Compare within each block. The first series starts from
`e9d2c3b` and the second remeasures `d3663fd`. Each change below is
relative to its immediate code predecessor, except the combined row
which compares the last three edits together against the fresh control.
Brackets give 95% intervals on paired log ratios.

| Change | Seconds | Time change | Instruction change | Peak RSS change |
| --- | ---: | ---: | ---: | ---: |
| Remove unused modes and copies (`b959724`) | 88.23 ± 1.46 | +1.01% [−4.08, +6.37] | −0.1049% [−0.1053, −0.1045] | −1.92% [−7.09, +3.54] |
| Remove closed-value evaluation (`d3663fd`) | 87.34 ± 5.42 | −1.07% [−5.58, +3.66] | +0.0002% [−0.0011, +0.0016] | −1.96% [−8.34, +4.87] |
| Simplify report failures and pre-scan (`5a994b2`) | 89.10 ± 11.56 | +1.60% [−7.07, +11.07] | +0.0001% [−0.0004, +0.0006] | −0.49% [−7.24, +6.76] |
| Normalize against rigid heads (`d63e066`) | 88.95 ± 10.53 | −0.13% [−17.31, +20.63] | +0.0001% [−0.0008, +0.0010] | +1.71% [−3.49, +7.19] |
| Skip replay for unused induction results (`9527903`) | 86.23 ± 8.70 | −3.00% [−16.86, +13.16] | −0.4976% [−0.4984, −0.4968] | −2.59% [−9.93, +5.36] |
| Combined follow-up (`9527903`) | 86.23 ± 8.70 | −1.58% [−6.93, +4.07] | −0.4974% [−0.4982, −0.4966] | −1.41% [−4.06, +1.32] |

A [single-thread control](evidence/cleanup-identities.csv) applied a
monomorphic type identity 2,048 times. A raw `imax` selected ordinary
checking. Removing closed evaluation raised instructions from 15.73 M to
28.11 M. Continuing the existing head machine when only one side can
unfold brought that to 18.05 M. Against the removed evaluator, the
remaining cost was +14.76% [14.76, 14.77] in instructions and −1.93%
[−3.88, +0.06] in elapsed time including process and perf startup.
All eight pairs had the same managed peak of 1,581,542 bytes.
Gruszka agreed on 24 valid and 36 invalid projections, including
ill-typed discarded arguments and both operand orders.

### How was dead code checked?

The union of rustc dependency files covered all 233 Rust files, including
the build script and five integration suites. We forced `dead_code`,
`unused` and `unreachable_pub` warnings on the default, benchmark and
all-feature libraries, plus all-feature WASI and Windows GNU builds.
The warnings covered build identity inputs, linker settings, Linux-only
storage and public constants inside private generated modules. We kept
the generated certificates and their values intact. The build script
also retains error payloads that only appear in debug messages.

We checked imports and references across 50 Python scripts and ran all
149 benchmark tests. We checked both shell scripts and the WASM runner,
reviewed the PowerShell collector and compiled both ETW modes and the
live collector with unused-code warnings enabled. To decide whether
to remove a recovery path we also traced attempts and ran the checker
without the path. Compiling a file alone cannot show which inputs need it.

The cleanup removed unused cache modes, duplicate argument handling,
header copies, diagnostic wrappers and the unused report error payloads.
Regression tests cover ill-typed arguments, malformed and duplicate
metadata, and terminal writes that fail after emitting one byte. The
release differential set matched 665 accepts, 1,299 rejections and
80 declines for each build.

Three other paths have distinct jobs. The [record parser](../../src/decode/primitive_decode/typed.rs)
handles valid layouts outside the canonical byte patterns. The
[chunked expression store](../../src/syntax/expressions/nodes.rs)
supports targets without the native address reservation. The
[emergency report buffer](../../src/report/report_storage.rs) can still
publish a failure if preparation fails before any bytes escape. A
partial write must never trigger a second report.

### Which repeated checks could we delete?

We found a second search for a definition body after inference. At
the checked occurrence we already have the expression and its entire
binder chain. Comparing them there removes the second search. The rule
still checks every domain, including unused ones. In a one-thread Std
diagnostic this raised successful body reuses from two to three.
Removing reuse entirely raised Arena L2 fills by 1.10% [0.41, 1.78]
and one-thread Std peak RSS by 3.95% [1.78, 6.16].

The graph now takes the scoped request itself. It still verifies
visibility and the worker's universe parameters. A constructor
comparison has one caller that propagates every error. It can borrow
the same normal forms directly and return whether equality needed
normalization. A zero reduction height alone cannot answer that
question.

The second theorem index saw **zero hits in 1,104,405 lookups** on
Arena. To test rare reuse, we appended 927 singleton theorems under
fresh names to [five cases](evidence/root-checks-replay.csv) and ran
each with one proof thread. The old index then supplied 25 hits.
One index of committed declarations preserved all 875 combined hits
on the extended inputs. The originals had 68. The replay compares
`131f402` (A) with `9d396ee` (D). Only a successful installation
makes an entry visible. A hash match still requires the
same policy, declaration kind, expression roots and ordered parameters,
and a singleton group for definitions.
A [regression test](../../tests/proof_workers.rs) warms the index with a
valid definition, then checks an invalid theorem with the same roots.

In [two reference passes and one new pass](evidence/root-checks-cache.csv),
all 278 exports kept the same 304 hits per suite, matched by input.
The two old indexes missed 3,153,962 times between them. The single
index missed 1,594,820 times, in part because one probe now replaces
two. The producer index used to allocate 2 MiB each on Std, Mathlib
and Cedar. Growing on the first full bucket took 32, 128 and 512
bytes for 7, 16 and 54 entries, respectively. None of those three
managed peaks changed. Across Arena, 25 fell by 163,808 to 425,856
bytes and 253 were unchanged. Relative to `2da6d19`, charged work
fell on 121 inputs and rose on three by at most 0.085%. Relative
to the body change alone, it fell on 120 and rose on the same three.
The counters come from separate diagnostic builds. The cache file
compares `2da6d19` with `9d396ee`. Its middle work and memory columns
record the body change.

Zero hits can have other causes. The [negative checker](../../src/check/environment/kernel/negative.rs)
also searches free values in reverse. The [comparison set](../../src/decode/primitive_decode/ordinary_session/inference/driver/head_cache/key.rs)
bounds repeated visits to shared subterms. Arena never probed the
ancestor table, yet the [deep Windows check](PERFORMANCE-PARALLEL.md#does-either-change-shorten-a-check)
took 39.30 ± 1.16 s with it and 179.78 ± 1.71 s without it.

We reran the dependency audit across the 232 remaining Rust files and
the five build configurations above. Every file appeared in a compiler
dependency list. Each retained change passed 2,044 differential checks.
[Full Arena](evidence/root-checks-arena.csv) and [local controls](evidence/root-checks-local.csv)
used four blocks per comparison with the Intel build settings above.
The remove and body runs used AB, BA, BA, AB. Both started at `2da6d19`.
The index run used ABDC, BCAD, CDBA, DACB. A is `131f402`. B, C
and D add each subsequent edit in order. The table compares
successive builds. All 32 suite runs matched 162 accepts and 116
rejections. Intervals measure variation within each experiment.

| Experiment and change | Seconds | Time change | Instruction change | Peak RSS change |
| --- | ---: | ---: | ---: | ---: |
| Remove reuse (rejected) | 87.46 ± 3.60 | +0.14% [−5.34, +5.93] | +0.0017% [+0.0013, +0.0022] | +0.65% [−8.21, +10.36] |
| Check body in place (`131f402`) | 86.50 ± 5.13 | +0.80% [−4.86, +6.79] | +0.0028% [+0.0024, +0.0033] | +0.94% [−4.77, +7.00] |
| Reuse scope (`699197a`) | 85.27 ± 3.41 | +1.44% [−2.07, +5.08] | −0.0037% [−0.0047, −0.0027] | +0.97% [−3.19, +5.31] |
| Compare directly (`7a16a86`) | 85.45 ± 4.21 | +0.20% [−7.00, +7.95] | −0.0005% [−0.0017, +0.0006] | −1.10% [−4.83, +2.78] |
| Merge indexes (`9d396ee`) | 84.92 ± 1.51 | −0.59% [−5.90, +5.01] | −0.0586% [−0.0599, −0.0574] | −0.56% [−4.73, +3.78] |

The last three changes together cost 1.04% [0.09, 2.00] in elapsed
time relative to the body change in these four blocks. Instructions
fell 0.0629% [0.0618, 0.0639] and L2 fills rose 1.00% [0.32, 1.68].
We [repeated the comparison](evidence/root-checks-repeat.csv) with
`2da6d19` (A), `131f402` (B) and `9d396ee` (C) in all six orders.
All 18 runs matched all 278 verdicts. The earlier slowdown did
not reproduce. Relative to B, elapsed time changed by −0.75%
[−4.39, +3.04] and L2 fills by +0.36% [−0.24, +0.96].

| Full Arena, six blocks | Before (A) | After (C) | Paired change [95% CI] |
| --- | ---: | ---: | ---: |
| Wall time (s) | 85.50 ± 2.64 | 85.28 ± 1.86 | −0.24% [−5.13, +4.91] |
| CPU time (s) | 633.79 ± 7.98 | 635.74 ± 6.64 | +0.31% [−1.81, +2.47] |
| Instructions (billions) | 1120.2545 ± 0.0056 | 1119.5820 ± 0.0045 | −0.0600% [−0.0607, −0.0593] |
| L2 fills (billions) | 24.96 ± 0.17 | 25.05 ± 0.04 | +0.38% [−0.42, +1.18] |
| Peak RSS (GiB) | 9.07 ± 0.19 | 8.90 ± 0.17 | −1.97% [−4.54, +0.68] |
| Median RSS (GiB) | 5.82 ± 0.12 | 5.84 ± 0.15 | +0.46% [−2.46, +3.47] |

**Which cache misses increased?** The constructor comparison
change alone raised L2 fills by 2.04% [1.12, 2.97] on Arena. In
[separate runs](evidence/root-checks-misses.csv) with the same four
builds and orders, L2 code read misses rose 10.92% [5.87, 16.20] on
Std and 7.56% [6.42, 8.70] on `navier-stokes-euler`. The corresponding
demand data miss changes were +1.00% [−0.19, +2.21] and +0.05%
[−0.51, +0.62]. These counters cannot attribute the misses to a
specific function. We discarded a multiplexed pass with 66% coverage
and collected three events at 100% coverage.

We then tried [sharing machine code](evidence/root-checks-code.csv)
between original expressions and substitution templates. A is the
final index build. B shares non-applications. C shares the builder,
keeping a separate loop per argument origin. D shares both. Across
the same four orders, D reduced `eval_new` from two symbols totaling
54,295 bytes to one of 35,826 bytes. On Euler, L2 fills fell 3.44%
[2.52, 4.35], but branch misses rose 4.08% [3.83, 4.34] and time
rose 0.67% [0.09, 1.24]. We kept the specialized loops.

## What changed when the value graph became the default?

We compared two changes separately on the same Intel host. First,
`49e0c2a` replaced the optional closure evaluator and enabled the graph
for proof workers. The control was the old default build at `1de722d`.
Then `e392267` enabled bounded graph evaluation for serial proofs
and fixed a quotient comparison. Each experiment ran four
[paired passes](evidence/evaluator-arena.csv) in BA, AB, AB, BA order.
A is the control and B is the candidate. Both experiments used the same
`49e0c2a` binary.
Background CPU load varied. Compare within each pair.

| Metric | Worker graph | Paired change | Serial graph and quotient fix | Paired change |
| --- | ---: | ---: | ---: | ---: |
| Elapsed (s) | 125.04 ± 19.81 → 96.98 ± 20.11 | −22.63% [−29.35, −15.27] | 94.04 ± 0.64 → 93.85 ± 3.61 | −0.22% [−3.43, 3.09] |
| CPU (s) | 882.02 ± 27.05 → 656.72 ± 41.75 | −25.58% [−28.50, −22.53] | 650.23 ± 5.36 → 651.94 ± 10.22 | 0.26% [−1.50, 2.05] |
| Instructions (billions) | 1400.219 ± 0.008 → 1115.233 ± 0.010 | −20.353% [−20.354, −20.352] | 1115.230 ± 0.010 → 1121.424 ± 0.002 | 0.555% [0.554, 0.556] |
| L2 fills (billions) | 45.37 ± 0.50 → 25.81 ± 0.91 | −43.13% [−44.74, −41.47] | 26.02 ± 0.10 → 26.15 ± 0.22 | 0.48% [−0.22, 1.19] |
| Host DRAM traffic (GiB) | 1361.2 ± 290.1 → 1069.5 ± 276.8 | −21.66% [−29.16, −13.37] | 1025.1 ± 12.5 → 1018.8 ± 45.1 | −0.64% [−4.18, 3.04] |
| Peak RSS (GiB) | 9.28 ± 0.56 → 9.34 ± 0.51 | 0.65% [−7.03, 8.97] | 8.80 ± 0.14 → 9.10 ± 0.72 | 3.30% [−5.26, 12.64] |
| Median RSS (GiB) | 4.88 ± 0.03 → 5.95 ± 0.19 | 21.88% [18.45, 25.40] | 5.80 ± 0.09 → 5.84 ± 0.16 | 0.69% [−2.40, 3.88] |

Values are means ± 95% Student intervals. Changes use paired log ratios
with 95% intervals. These are optimized native O3 builds with synthetic
PGO, fat LTO and mimalloc. All runs matched 162 accepts and 116 rejects.
RSS sums the resident sizes of concurrent checkers. Memory controller
traffic includes other processes. Find each comparison with
`python3 -B scripts/bench/retrospective.py --find 1652B arena` or
`--find 1658B arena`.

**The worker graph accounts for the speedup.** In the first experiment,
Std fell from 16.12 ± 1.95 to 6.74 ± 0.74 s. Its managed peak dropped
from 2.49 to 1.80 GiB, while Mathlib's rose from 5.13 to 5.85 GiB.
The [Windows measurements](README.md#paired-branch-measurements) compare
the combined change with a separate working revision.

**Failed speculation still costs time.** An unbounded serial attempt
could use up the work needed to finish a valid proof. The serial reader
now stops the attempt after the existing argument budget. A miss pays
for that work and checks the original proof. In eight [serial control
pairs](evidence/evaluator-serial.csv) the forced iterator at depth 16
took 11.78% [11.77, 11.79] more instructions and had the same managed
peak of 2,883,110 bytes.

Run each script with an output path after its arguments, then check the
export with `--proof-threads=1`. The cases are `forced_controls.py 16`,
`unused_index.py 16` and `beta_controls.py 512 1`. Local wall times
include perf startup.

**Mathlib finished last in every pass of the current build.** We estimate
that Mathlib reached ten threads at 48.09 ± 1.59 s. Even if its
remaining work halved and ran perfectly across all eight threads,
its finish would be 66.07 ± 1.60 s.
In a separate [Proofiler trace](evidence/evaluator-trace.csv), Mathlib
workers used 34.9–37.2 CPU-s each. Before the team started, 29.68 of
40.91 CPU-s of missing runnable work had already accrued across the
suite. The reader spent 38.58 s running and 7.53 s runnable but waiting
for a CPU. Samples attributed about 197 CPU-s across all workers to
`eval_new`, including inlined operations. This one trace locates work.
It cannot predict the gain from removing a lookup.

### How can a proof take longer with less CPU work?

We checked the 3SUM end statement on the same two revisions as the
[Windows comparison](README.md#paired-branch-measurements). On Intel,
[four pairs](evidence/compact-3sum.csv) in single-pass mode reproduced
the slowdown. `17db52a` (A) took 7.70 s and `2da6d19` (B) took 8.54 s,
up 10.78% [6.18, 15.58]. CPU time fell 27.61% [26.03, 29.15],
instructions fell 4.731% [4.728, 4.735] and peak RSS fell 10.35%
[6.92, 13.65].

In [four separate pairs of Proofiler traces](evidence/compact-3sum-trace.csv),
the seventh worker finished earlier while the last worker needed more CPU
time. Start and finish times are relative to the trace start. The ±
values give 95% Student intervals across blocks.

| Intel 3SUM | A | B | Paired difference |
| --- | ---: | ---: | ---: |
| Start of worker activity (s) | 1.13 ± 0.07 | 1.23 ± 0.07 | +0.09 ± 0.14 |
| Seventh worker finished (s) | 7.54 ± 0.17 | 6.79 ± 0.13 | −0.76 ± 0.27 |
| Last worker finished (s) | 7.83 ± 0.20 | 8.41 ± 0.11 | +0.58 ± 0.31 |
| Time with one worker left (s) | 0.29 ± 0.06 | 1.63 ± 0.08 | +1.34 ± 0.06 |
| Last worker on CPU (s) | 6.67 ± 0.21 | 7.17 ± 0.10 | +0.50 ± 0.31 |

Total observed worker synchronization time averaged under a millisecond
per run on both builds. The traces identify an imbalance. They do not
show which checks on the last worker could run independently.

#### Earlier graph comparison

On Anthropic's 3SUM end statement the Windows checker ran slower despite
retiring fewer instructions. We replayed the same export on Intel in
single-pass mode, comparing `1de722d` with `e392267`. The Windows control
was `17db52a`. Both Intel builds agreed with the Windows verdict,
declarations and assumed axioms. In [four Intel pairs](evidence/evaluator-3sum.csv),
elapsed time **rose 9.23% [2.51, 16.38]**, while CPU time **fell 11.07%
[6.17, 15.72]**. Intel instructions rose 2.173% [2.171, 2.176] and L2 fills
fell 26.22% [23.23, 29.10]. Process peak RSS changed by −0.33% [−7.34, 7.20].

In [one separate trace per build](evidence/evaluator-3sum-trace.csv),
the reader started eight workers after 1.29 and 1.34 s. The last
worker used 6.79 and 7.70 CPU-s respectively. The time from the
second-to-last worker's finish to the last rose from 0.86 to 1.54 s.
No worker showed a synchronization wait.

In [two additional diagnostic runs](evidence/evaluator-3sum-attempts.csv)
we recorded declaration checks lasting at least 10 ms. The worker
with the last recorded check handled 195 and 202 such checks, totaling
4.41 and 4.64 s. The longest took 197 and 193 ms. Both runs matched
the release verdict and resource charges. The threshold hides shorter
checks, so finish rank refers to the last recorded check on each
worker.

### Does spreading a family of checks across workers help?

We tried block-cyclic scheduling in the namespace planner. For `n`
workers we split the estimated work into `n²` blocks and assigned
block `i` to worker `i % n`. A family spanning one worker's share of
the weight could then reach every worker. We kept source order within
each worker and left the memory-constrained range planner alone.

On the 3SUM end statement, the gap between the last two workers
shrank from 1.55 to 0.03 s in [separate traces](evidence/stripes-trace.csv).
In [four pairs](evidence/stripes-local.csv) elapsed time fell from
9.23 to 7.20 s (−22.06% [−33.83, −8.19]). CPU time rose 29.48%
[21.74, 37.72], L2 fills rose 13.15% [8.45, 18.04] and peak RSS rose
29.66% [24.74, 34.77]. Four other formal-math controls ran two
pairs each. All five cases used more instructions and managed memory.

In [four full Arena pairs](evidence/evaluator-arena.csv) (`cyclic1660`),
the same change took 91.43 ± 5.73 → 93.36 ± 4.53 s (+2.13% [−1.44, 5.83]).
Instructions rose 0.665% [0.664, 0.666] and peak RSS changed by
+2.84% [−0.40, 6.18]. All 278 verdicts matched in each pass.
We kept the existing planner. The faster 3SUM finish cost extra work
and memory, and we measured no clear gain on the full suite.

## What did the binder loop buy?

When a statement and its proof start with the same binders, the
[loop](../../src/check/environment/kernel/dag/typing.rs) checks each
shared domain once unless formation is already established. Each pair
counts toward the depth limit until the body check returns.
A theorem's statement must have sort Prop. Since
`imax(u, v) = 0` exactly when `v = 0`, the last sort answers that question.
Ordinary type inference still constructs the exact product universe.

**The gain depends on depth.** A is the eight-lane control. B removes
the unused universe construction. C also removes the recursive call per
binder. The optimized images used native O3, fat LTO, synthetic PGO, mimalloc
and automatic teams. Intervals are nominal 95% Student intervals
on the run means and paired differences. Percentages use paired log ratios.

| [32,768 binders](evidence/binders-deep.csv), six blocks | Elapsed | Instructions | Process peak RSS |
| --- | ---: | ---: | ---: |
| B versus A | −5.57% [−9.36, −1.62] | −1.6869% [−1.6870, −1.6868] | −20.01% [−20.50, −19.53] |
| C versus A | −12.45% [−16.40, −8.31] | −2.049% [−2.050, −2.049] | −32.86% [−33.41, −32.32] |
| C versus B | −7.29% [−8.94, −5.60] | −0.368% [−0.369, −0.368] | −16.06% [−16.68, −15.45] |

Generate the input with `python3 -B scripts/bench/paired_binders.py 32768 input.ndjson`
and run `IN=input.ndjson ./kefir --axiom-policy=allow-all-declared-axioms`.
Unreferenced rows after the theorem bring the file to the
8 MiB worker threshold. All six orders ran once each. Direct timing
and peak RSS came from a small parent using `wait4`. Separate counter
runs used identical files and binaries. All three charged 6,096,128
bytes at peak. A Python parent's inherited high-water mark had hidden
the process RSS difference in a preliminary run.

**Where can an outcome change?** [All three builds](evidence/binders-checks.csv)
accepted the valid chain at four depths. Neither a wrong body nor a
theorem at an arbitrary universe passed. Try `--case wrong` and
`--case universe`. With `--deep-name`, depth controls the number of
components in a universe parameter's name. At 65,533 only B and C
accepted a valid definition. A hit the structure limit while forming
an unused universe. All three accepted at 65,532 and declined at
65,534. No limit changed.

**How far did it travel?** [Two Std pairs](evidence/binders-screens.csv)
in the quick O2 build saved 0.676% [0.674%, 0.677%] of instructions for
C. Elapsed time was unresolved. A general scheme for deferring product
universes saved just 0.057% [0.042%, 0.072%] beyond B in a separate
comparison. A prototype that batched writes to expression storage
saved 0.293% [0.292%, 0.293%]. Neither showed a clear CPU gain.

Across [all 278 exports](evidence/binders-arena.csv) C cut instructions
by 0.321% [0.319%, 0.322%] and L2 fills by 1.34% [0.88%, 1.79%].
The elapsed change was −0.10 ± 11.02 s in ACB and BCA, then
−1.93 ± 5.86 s with the same images in CA and AC. Show the stages
with `python3 -B scripts/bench/retrospective.py --find 1623C arena`.

| Four paired blocks | A | C | C − A |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 88.87 ± 3.48 | 87.85 ± 1.74 | −1.01 ± 2.12 |
| CPU (s) | 640.33 ± 2.72 | 636.73 ± 5.28 | −3.60 ± 5.66 |
| Instructions (billions) | 1,118.811 ± 0.008 | 1,115.224 ± 0.010 | −3.586 ± 0.013 |
| Peak RSS (GiB) | 8.983 ± 0.151 | 8.888 ± 0.352 | −0.094 ± 0.502 |
| Median RSS (GiB) | 5.977 ± 0.241 | 5.759 ± 0.136 | −0.218 ± 0.233 |

Mathlib finished last every time. Its task clock fell 2.84 ± 2.36 CPU-s.
The other 277 together changed by −0.80 ± 5.24 CPU-s. Other processes
used 5.76 ± 16.61 fewer CPU-s and whole-host memory traffic changed by
−12.57 ± 21.49 GiB. The data leave both elapsed and RSS effects open.
Each build passed 2,044 differential tests. All ten runs matched 162
acceptances and 116 rejections. B and C had identical work and managed
peak charges. Eleven exports used less work than A. Nine had lower
managed peaks and two had higher ones.

### Why did less work need more managed memory?

One Mathlib worker crossed a growth boundary by **179 rows**. Worker 3
discarded its first graph at job 135,911 with A, holding 4,084,709 rows.
C kept it until job 137,492, with 4,194,483 rows. Its row array doubled
from 128 to 256 MiB. Its total peak grew 85.38 MiB. Comparing the
[worker allocations](evidence/binders-retention.csv) separately accounts
for the difference.

I replayed the old discard jobs with C on workers 2, 3 and 5 for Mathlib
and worker 1 for Arena Euler. Only one discard per affected worker needed
an override. In the CSV, R represents this replay. All eight workers
completed. The coordinator charge plus their individual peaks matched
each managed peak to the byte.

| Managed peak change from A | C | C with old discard jobs |
| --- | ---: | ---: |
| Mathlib | +94.68 MiB | −12.35 MiB |
| Arena Euler | +6.03 MiB | −2.43 MiB |

The diagnostic observers matched the optimized versions' work and peak
charges before replay. The intervention used hindsight. It establishes
that the longer lifetimes mattered. It supplies no timing estimate and
doesn't predict where to discard an unseen graph.

Two more [Std experiments](evidence/binders-screens.csv) tested growth
policies with C as control. Reserving rows in groups of six, doubling
the group count like the index (1630), saved 48.14 MiB of managed peak
capacity. Process peak RSS **rose** 8.57% [7.73%, 9.42%]. Growing by
2 MiB pages beyond the first page (1631) saved 209.58 MiB of managed
capacity but added 3.08% [3.07%, 3.09%] instructions. The RSS change
was −8.98% [−20.92%, +4.76%]. Both tests used two O2 pairs.

[One capacity check per input and layout](evidence/binders-storage.csv)
found that 1630 saved 70.37 MiB on Mathlib but added 157.33 MiB on
Arena Euler. Pages saved 384.02 and 123.14 MiB respectively. They added
7,019,928 work units on Mathlib and saved 3,030,596 on Euler. The
checks ran concurrently with the normal graph retention policy. Use
them for charges and verdicts only. Keep both layouts experimental.
The next memory test
should separate the cost of page lookup from changes in graph lifetime
by replaying the same discard jobs wherever capacity permits.

### What could close the remaining gap?

Mathlib reached ten threads at an estimated 47.00 ± 0.81 s for C,
using the midpoint between samples at most 109 ms apart. Even halving
its remaining CPU cost and sharing it perfectly gives a finish at
64.79 ± 0.86 s. The whole suite would still need 14.40 ± 5.29 CPU-s
removed elsewhere. Reproduce both bounds with
`python3 -B scripts/bench/retrospective.py --budget 2`, row 1623.

In the [Proofiler traces](evidence/cross-trace.csv), samples in
`eval_new` represented 151.80 CPU-s in A and 150.25 CPU-s in a
separate reader and cache prototype. I sampled [retired loads on
control A](evidence/binders-loads.csv) with `perf record`, user mode,
precise L2 and L3 miss events every 30,011 occurrences. In one check
per proof, `eval_new` accounted for 630 of 2,087 L3 miss samples on
Std and 4,283 of 11,749 on CSLib. The samples include inlined context
and structural lookups. A sample count cannot measure stall time.
Follow a substitution through its consumer and test whether one compiled
operation can remove visits to **both** tables. Compare against the same
operation constructing each intermediate. Keep the reader's release time
and the last finish in view.

## Can more instructions make checking cheaper?

The [new directory](../../src/check/environment/kernel/dag/directory.rs)
places eight full hashes and eight one-based IDs in one 64-byte group.
An AVX2 build compares the hashes together. Other targets use a scalar
loop. Each candidate still needs an exact match in the arena. Both
layouts charge eight bytes per entry and grow at three quarters full.

[Four pairs](evidence/lanes-arena.csv) compare the integrated change
with single-slot probing in BA, AB, AB, BA order. The checker saved
**26.14 ± 22.27 CPU-s** despite executing more instructions. Elapsed
time changed by −2.19 ± 7.67 seconds. Wall time and memory remain
inconclusive.

| 278 exports | Control | Eight lanes | Paired change, % [95% CI] |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 92.65 ± 9.47 | 90.46 ± 5.32 | −2.27 [−9.90, +6.00] |
| CPU (s) | 668.68 ± 25.99 | 642.53 ± 11.59 | −3.89 [−6.99, −0.69] |
| Instructions (billions) | 1,117.473 ± 0.004 | 1,118.807 ± 0.006 | +0.119 [+0.119, +0.120] |
| L2 fills (billions) | 26.65 ± 0.52 | 25.70 ± 0.32 | −3.54 [−4.92, −2.15] |
| Branch misses (billions) | 8.55 ± 0.03 | 7.39 ± 0.02 | −13.60 [−13.86, −13.33] |
| Peak RSS (GiB) | 9.11 ± 0.18 | 9.08 ± 0.35 | −0.31 [−5.28, +4.91] |
| Median RSS (GiB) | 5.94 ± 0.19 | 5.90 ± 0.15 | −0.67 [−2.90, +1.61] |

* **Where did CPU time fall?** Task clock changed by −16.15 ± 18.82 CPU-s
  on Mathlib and −10.49 ± 5.25 CPU-s across the other 277 exports. Subtract
  Mathlib before taking paired differences. The table uses process CPU
  time. Other host work changed by +10.13 ± 44.84 CPU-s and
  total memory controller traffic by −85.01 ± 173.75 GiB.
* **Why look past instructions?** Four [Std pairs](evidence/lanes-screens.csv)
  used 4.57% less CPU [0.89%, 8.10%] with 0.436% more instructions
  [0.432%, 0.439%]. The separate prototype saved 24.42 ± 6.56 CPU-s
  across Arena in four pairs. Its elapsed change of −5.38%
  [−10.79%, +0.36%] was inconclusive. On Std, [top-down measurements
  of that prototype](evidence/lanes-topdown.csv) show that slots lost
  to bad speculation fell by 3.18 ± 1.72 billion. Backend-bound slots
  changed by +0.74 ± 3.15 billion. [Both event groups](PERFORMANCE-STUDIES.md#would-a-faster-instruction-cache-fix-a-frontend-bottleneck)
  and memory traffic include the whole host. The experiment combines
  grouping and vectorization. It cannot assign the savings to either
  alone.

All 16 [runs](evidence/lanes-arena.csv) used native O3, synthetic PGO,
fat LTO, mimalloc and automatic teams on an i5-10210U. Three foreground
slots and five background slots started a fresh checker per export. Intervals are
nominal 95% Student intervals, with paired changes and log ratios for
percentages. [RSS samples](evidence/lanes-memory.csv) distinguish the
concurrent peak from each export's maximum. Search the two stages of
each build with `python3 -B scripts/bench/retrospective.py --find arena 1593B`
or use `1581B` for the prototype.

Each run matched 162 acceptances, 116 rejections and the control's
per-export work and managed memory charges. All three images passed
2,044 differential tests. Growing the index may
reorder full hash collisions. A different number of unsuccessful edge
comparisons can change the work charge near a limit.

## What must move to reach a minute?

Halving only Mathlib's work after its team starts would still leave
**18.43 ± 8.93 CPU-s** to remove elsewhere and require starting the
team **5.69 ± 2.40 s earlier**. The constraints overlap. Reproduce
the projections from the four integrated runs with
`python3 -B scripts/bench/retrospective.py --budget 2` and read row 1593.

[Two separate Proofiler recordings](evidence/lanes-trace.csv) test a
more generous assumption. Double the speed of **every proof worker**
while keeping launches fixed. In the integrated trace, the suite's
CPU requirement would fit in 46.90 s. Mathlib's team still needs at
least 64.26 s from suite start, even with perfect balancing after
launch. The prototype gives 46.29 s and 63.31 s. These are bounds from
one trace per build, without error bars.

Before its team started, the Mathlib reader ran for 36.11 s on the
integrated build and was ready to run for 10.05 s. At least one proof worker
ran during 10.02 s of that wait. Kefir occupied all eight logical
CPUs during just 3.84 s of it. Overlap alone cannot tell us how much
time a priority change could recover. [An earlier priority test](PERFORMANCE-RETROSPECTIVE.md#did-an-earlier-start-bring-the-last-finish-forward)
brought dispatch forward but extended the tail.

## Did the reader and the constant cache save work together?

**They saved 11.58 ± 0.07 billion instructions but finished 0.21 ± 0.11 s
later.** Keep the current implementation. The same eight-lane control
as above took **85.71 ± 3.44 s** and **636.17 ± 33.34 CPU-s** in two new
runs. Even at full occupancy that leaves 156.17 ± 33.34 CPU-s to remove.

The reader (B) represented sparse sets of universe parameters with a
bounded dictionary, keeping two bytes per expression. The evaluator
(C) reused a constant under different substitutions when its name and
ordered actual levels matched. On CSLib this found [5,332,819 matches
in 14,077,915 probes](evidence/cross-counts.csv). D combined both edits.
Each change is relative to the unchanged control A in the same block.

| [Full Arena](evidence/cross-arena.csv) | Instructions (billions) | CPU (s) | Elapsed (s) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| Reader | −5.861 ± 0.038 | +1.851 ± 75.388 | +2.345 ± 19.062 | −0.021 ± 0.642 |
| Constant cache | −5.729 ± 0.015 | −2.608 ± 33.239 | +1.927 ± 1.118 | +0.125 ± 0.845 |
| Both | −11.582 ± 0.074 | −4.416 ± 30.305 | +0.211 ± 0.114 | −0.127 ± 2.015 |

**What added up?** Compute `(D − C) − (B − A)` inside each block with
`python3 -B scripts/bench/retrospective.py --cross`. The interaction was
+0.007 ± 0.021 billion instructions and −4.06 ± 18.06 s elapsed. The
instruction savings nearly added up. A time interaction remains uncertain.
For both changes together, L2 fills moved by −0.011 ± 1.472 billion,
whole-host memory traffic by +6.3 ± 30.8 GiB and other CPU work by
+6.72 ± 11.24 s. These observations cannot identify what offset the
saved instructions.

**Where did the time go?** Mathlib finished last in all eight runs.
With both edits it reached ten process threads 1.35 ± 1.87 s earlier
and took 1.56 ± 1.99 s longer from there to completion. The widest sampling
bracket was 105 ms. Moving the estimated start of the team also changes
the length of its remaining work. Measure uncertainty at the finish directly.

Orders were ACDB and BDCA with the same Intel build recipe and automatic
teams. Every image passed 2,044 differential cases and matched all 278
verdicts. Against A the combined image changed work charges on 17 exports
and managed peak charges on 42. The differences repeated exactly. These
nominal 95% Student intervals have only one degree of freedom. The narrow
elapsed interval measures agreement within this reversal. It gives
little information about future builds or competing workloads.

**Would redistributing work help?** In a separate [Proofiler recording](evidence/cross-trace.csv)
of D, Mathlib's eight workers ran for 34.41 to 36.26 CPU-s each. They
spent 56.72 thread-seconds ready for a CPU and 0.052 waiting for
synchronization. The machine lacked enough runnable work for about
36.53 CPU-s across the whole check, including 29.65 before that team
started. The Mathlib reader itself spent 34.64 s running and 9.52 s
ready. Moving already available jobs between workers cannot fill the
early gap. Doubling every worker's speed at the recorded launch times
would still put the earliest Mathlib finish at 61.99 s. This is a bound
from one trace. One uncertain exit window spans less than 8 ms.

### Did evaluating substitutions backwards help?

Only against a version that paid for matching anyway. When a known result
was available, the evaluator walked the substitution backwards against
its ordered edges. It could skip construction on an exact match. All
original premises still had to pass. On Std, [two O2 pairs](evidence/cross-screens.csv)
saved 0.900% [0.897%, 0.903%] of instructions relative to matching and
building anyway. Against the original evaluator, instructions rose
0.186% [0.162%, 0.210%].

Follow the next consumer in the [separate CSLib diagnostic](evidence/cross-counts.csv).
The checker made 4,650,486 matches and eliminated 5,519,132 successful
structural lookups but only 1,066 insertions. Compiling whole open expressions on repeated use
instead removed 3,429,357 source misses but added 4,143,380 successful
structural lookups and 11 ordinary replays. These are net changes from
one run per version, without timing estimates. Target work that becomes
unnecessary all the way through verification.

The [50 short checks](evidence/cross-screens.csv) also tested reading
sibling arguments early and storing the length of consecutive bindings
in the parent link. Replacing the lexical display with those links cost
2.03% CPU [1.16%, 2.91%] on Std. Keeping the display for long walks
changed CPU by +0.73% [−0.68%, +2.16%]. Treat all these O2 comparisons
as exploratory. Each uses two reversed blocks and paired log ratios.

## How far did the preceding graph have to go?

The eight preceding controls took 92.03 ± 2.24 seconds on all 278 Intel
Arena exports using the optional graph. These [fresh checks](evidence/graph-carry-arena.csv)
leave **181.88 ± 3.63 CPU-seconds** to remove at perfect utilization.
[Halving Mathlib's work after its team starts](PERFORMANCE-RETROSPECTIVE.md#could-mathlib-alone-get-us-to-a-minute)
still leaves 32.80 ± 3.18 CPU-s to remove elsewhere and requires
starting the team 6.46 ± 1.81 s earlier. These constraints overlap.
[Longer graph retention](PERFORMANCE-RETROSPECTIVE.md#which-changes-survived-the-larger-proofs)
saved 36.43 ± 0.07 billion instructions but increased Mathlib's managed
peak from 6.18 to 14.21 GB. Keep that policy experimental.

The earlier [substitution compiler comparison](PERFORMANCE-RETROSPECTIVE.md#what-reached-the-full-suite)
measured 90.76 ± 3.47 s with its own build and controls.
In that experiment's trace, even halving worker time in construction,
inference and comparison requires starting Mathlib's team about nine
seconds earlier. The [current plan](PERFORMANCE-RETROSPECTIVE.md#next-experiments-in-order)
targets both limits.

## How much did replacing the ordinary worker save?

The first integrated value graph took 100.73 ± 5.62 seconds.
In [four fresh pairs](evidence/value-graph-integrated.csv) it cut elapsed
time by **16.5% [9.5%, 22.9%]** relative to the ordinary worker.
Peak resident memory rose 19.1% [12.2%, 26.5%]. The graph remained optional
during the subsequent work on live storage and other proof families.

| All 278 exports | Ordinary | Value graph | Paired change, 95% CI |
| --- | ---: | ---: | ---: |
| Elapsed (s) | 120.57 ± 3.86 | 100.73 ± 5.62 | −16.48% [−22.89%, −9.54%] |
| CPU (s) | 859.16 ± 2.94 | 688.45 ± 11.73 | −19.87% [−21.40%, −18.32%] |
| Instructions (billions) | 1,400.211 ± 0.006 | 1,167.977 ± 0.003 | −16.586% [−16.586%, −16.585%] |
| Peak RSS (GiB) | 8.02 ± 0.23 | 9.55 ± 0.31 | +19.10% [+12.17%, +26.46%] |
| Median RSS (GiB) | 5.32 ± 0.14 | 6.44 ± 0.07 | +20.99% [+18.20%, +23.84%] |

A is the ordinary worker at `324331b`. B includes the four changes below
through `3388f6c` with `value-dag` enabled. We ran BA, AB, AB, BA on
the i5-10210U using all eight logical CPUs, native O3, synthetic PGO and
fat LTO. Each run returned 162 acceptances and 116 rejections. Each
binary passed the same 2,044 differential cases. The ± figures are
nominal 95% Student intervals on means or paired differences. Percentage
changes use paired log ratios. These estimates describe this machine
and workload.

## What still stands between us and a minute?

* **Total work.** With the two foreground readers above, perfect occupancy would
  take **86.06 ± 1.47 s**. Eight logical CPUs can supply 480 CPU-s
  in a minute. We need to remove at least **208.45 ± 11.73 CPU-s**
  (30.27 ± 1.18%), or 40.38 ± 3.26% if occupancy stays the same.
* **When work can start.** Mathlib reached eight process threads at
  32.68 ± 1.28 s. Giving it all eight CPUs from that point at
  fixed cost would put its finish at **73.02 ± 1.98 s**.
  Each estimate uses the midpoint of the [sampled transition](PERFORMANCE-RETROSPECTIVE.md#what-would-a-minute-require).
  This constraint overlaps the total work requirement.

With three foreground readers and [inline equality](PERFORMANCE-RETROSPECTIVE.md#does-a-smaller-equality-table-keep-the-same-graphs-alive),
the graph took **94.83 ± 3.33 s**. At that run's mean CPU cost, full
occupancy would take **86.71 ± 0.55 s**. Reaching a minute requires
**30.80 ± 0.44%** less CPU work even then. Mathlib's estimated finish
with all eight CPUs from team launch was **85.93 ± 1.77 s**. Compare
this change with its own three-reader control (97.41 ± 3.59 s).
The paired elapsed difference of −2.58 ± 5.40 s remains uncertain.

**Faster workers also need earlier work.** In a separate 95.56 s
Proofiler trace of that three-reader executable, Mathlib released its
team at 48.75 s. Consider halving all worker service with a visible frame
in construction, type derivation or comparison, counting each sample
once. That puts the service floor at 54.99 s. Keeping the observed gaps
puts elapsed time at 63.35 s. Even with all eight CPUs after launch,
Mathlib alone would finish at **70.34 s** if launched at the same time.

The team had 313.84 CPU-s of work, including an estimated 282.21 CPU-s
in that union. At half cost for the eligible work, it needs at least
`(313.84 − 282.21 / 2) / 8 = 21.59` s. To finish by 60 s it would
have to start by **38.41 s**, 10.34 s earlier. The launch and service
constraints overlap. These are scenarios from one trace, assuming fixed
cost elsewhere and perfect sharing after launch. Remeasure both after
changing the worker or the reader.

The [next four pairs](PERFORMANCE-RETROSPECTIVE.md#which-savings-reached-arena)
tested sharing long binding paths in the graph. That saved 21.603 ±
0.004 billion instructions. The elapsed difference was −0.92 ± 4.12 s.
In a [second trace](PERFORMANCE-RETROSPECTIVE.md#would-balancing-the-workers-be-enough)
with that change, the same scenario required a start by 38.43 s.
The [reader pipeline](PERFORMANCE-RETROSPECTIVE.md#why-did-lower-memory-on-std-turn-into-a-higher-arena-peak)
and the [compiler](PERFORMANCE-RETROSPECTIVE.md#what-would-an-instruction-cutoff-have-missed)
then tested these two constraints separately.

## Which changes helped?

These four changes form a chain. I checked the executable hashes. Each
candidate became the next control. Each row shows the change from its
own control in four fresh pairs of all 278 exports. Keep the comparisons
separate because they ran under different loads.

| Change to the evaluator | Elapsed (s) | CPU (s) | Instructions (billions) | Peak RSS (GiB) |
| --- | ---: | ---: | ---: | ---: |
| [Check a whole proof in one graph](evidence/value-dag-arena.csv) | −6.26 ± 11.17 | −87.23 ± 21.64 | −142.93 ± 0.01 | +1.80 ± 0.42 |
| [Store the first binding beside its parent](evidence/value-bindings-arena.csv) | −3.60 ± 5.15 | −34.52 ± 13.31 | −17.79 ± 0.02 | −0.55 ± 0.37 |
| [Reuse checks of universe parameters](evidence/value-scope-arena.csv) | −3.91 ± 6.99 | −30.65 ± 14.77 | −58.80 ± 0.01 | −0.17 ± 0.28 |
| [Share original syntax with templates, 1181](evidence/value-graph-trials.csv) | −3.14 ± 5.07 | −12.12 ± 8.19 | −12.71 ± 0.02 | −0.14 ± 0.54 |

The graph saved the most work and introduced the main memory cost.
The binding layout saved about as much CPU time as reusing universe
checks, despite removing far fewer instructions. A ranking by
instructions alone would undervalue the layout. None of the four
elapsed intervals individually resolves the direction of the change.

The [value graph](../../src/check/environment/kernel/dag.rs) now runs
by default for eligible serial and worker checks. The feature names above
apply to their pinned revisions. See the [closure evaluator archive](PERFORMANCE-CLOSURES.md)
for the retired prototype.

**Earlier projections**
The following projections use the earlier worker. At `46480df`, [four fresh checks of all 278 exports](PERFORMANCE-PARALLEL.md#does-this-help-the-intel-minute) on the i5-10210U took **148.21 ± 3.49 s** and **1,076.77 ± 5.66 CPU-s** (95% Student intervals). Eight logical CPUs at full occupancy allow 480 CPU-s in a minute. At the observed occupancy the allowance falls to about 436 CPU-s. The projections below use two recordings at `2c73254`. The application and sequence recurrence observers use that same source. The later [online prediction](#can-the-worker-choose-a-sequence-in-advance) and [value access](#how-long-does-a-new-value-need-its-payload) experiments use the checker source at `46480df`. Event counts agree on every export. Transferring time fractions across builds is a modeling assumption.

**Account for how many files can start together.** The [two foreground slots](#can-two-file-slots-carry-this-work) limit which large exports can overlap. At an assumed 5× inside the new evaluator with both callbacks and direct proof classification, even the best file order needs 61.73–63.55 s at the recorded launch delays. Test faster first visits and earlier dispatch together.

**Make both checking and comparison cheap on the first visit.** Eliminating all [repeat visits to a source row](#what-if-every-return-to-a-source-row-were-free) still leaves about 89 seconds at full occupancy. Short sequences [often recur](#how-short-does-a-sequence-have-to-be-to-repeat), but [predicting them in advance](#can-the-worker-choose-a-sequence-in-advance) reaches much less work. A new evaluator needs to eliminate [table and binding accesses](#would-cheaper-dispatch-alone-be-enough) while checking an application, instantiating its result and comparing types. It also needs to get Mathlib's team started early enough.

**Allow fallback inside a declaration.** A [study of all 32 combinations of five kernel services](#how-much-of-the-kernel-must-a-replacement-handle) found that a 5× faster evaluator covering everything except native natural arithmetic would miss the minute if it had to finish a whole job. Taking over smaller calls could fit if we also cut idle time. [Returning immediately after the old helper](#can-the-fast-evaluator-call-the-old-one-and-continue) reaches more work. The 5× factor is a design assumption.

**Price the next evaluator before building it.** [Checking arguments to a constant plus all conversions](PERFORMANCE-APPLICATIONS.md#how-cheap-must-an-operation-become) accounts for about 90% of worker CPU time. With 64 idle CPU-seconds, the target allows 210.6–212.0 CPU-seconds for this work. A design that speeds up its own path 5× needs to cover more than 95% of those two parts. [Specializing pairs of constant heads](PERFORMANCE-APPLICATIONS.md#could-a-proof-pattern-replace-a-whole-derivation) misses too much even when we credit every first occurrence.

**Charge for scheduling.** [Replaying 5.93 billion operations](PERFORMANCE-SIMD.md) on the two Proofiler timelines leaves about six CPU nanoseconds per request for new overhead if the operations themselves get 4× faster. Taking the fullest queue spent 38 ns even in the cheapest case. Pushing to a stack of full batches reduces dispatch costs, but then a whole batch can cost only 1.27 times one scalar call on average.

[Give each worker sample to just one operation](PERFORMANCE-APPLICATIONS.md). Building and accessing values takes about half of worker CPU time. Typing and comparison account for nearly all of the rest. A prototype finished 95.81% of the comparisons it attempted before constructing the outer application, yet saved only 5.43% of new values across the whole suite. Count the extra requests it creates for operands as well.

Use [Proofiler](README.md#proof-timelines) to find what can disappear together. Recheck the arithmetic on a complete capture whenever the algorithm, service rate or start times change. Large percentages from overlapping call paths cannot be added. The [phase experiment](PERFORMANCE-DISCOVERY.md#which-parts-need-to-get-faster-together) shows why making conversion free still misses the deadline.

## What would fit in a minute?

**Aim to make repeated applications and all definitional comparisons four times faster, and start Mathlib earlier.** Together these regions account for [93.34 ± 0.20% of worker CPU time](#what-is-left-if-it-works). Speeding them up by 3× would use the whole minute even with near-perfect occupancy. A 4× change gives the scheduler room to work.

| Speedup in both regions | CPU time divided by eight | With recorded gaps | Longest worker including launch |
| ---: | ---: | ---: | ---: |
| 3× | 59.9–60.1 s | 73.9–76.4 s | 62.9–66.2 s |
| 4× | 50.2–50.4 s | 64.2–66.7 s | 57.5–60.8 s |
| 5× | 44.4–44.6 s | 58.4–60.9 s | 54.2–57.5 s |

These [Proofiler projections](evidence/architecture-joint-target.csv) use two full timelines and two thread CPU sampling periods. The ranges show sensitivity across the four combinations. For each export use `eligible` equal to [all time in comparison plus the time spent on repeated applications outside comparison](#how-much-must-comparison-improve), divided by worker time. Set `fixed` to one minus that fraction and run `budget --split`. Each sample counts once. All 267 inputs without these workers keep their full cost.

For a 4× prototype, use two additional checks.

* **Unused capacity.** A full minute allows 480 CPU-seconds. At 50.4 seconds of fully occupied time, about 77 CPU-seconds remain. The recordings lost 110–132 CPU-seconds. Aim for at most 64, or eight wall seconds spread over the pool. That would leave about 1.6 seconds for setup and other costs at the slower end of the model.
* **Mathlib launch.** The longest worker still needs about 20.3 seconds of CPU after dispatch. Start the team within 38 seconds of the suite start and measure how long the worker waits to run after that. Even a busy pool can leave the limiting worker waiting too long.

These are separate constraints on one schedule. Do not add the savings. These targets allow a small margin on this host. Recalculate them from a new timeline on different hardware. Only a complete fresh run can establish that the changes compose.

## Can the same work just run faster?

In [three complete checks](evidence/architecture-energy.csv), the production image at `2c73254` used almost the entire configured 15 W sustained package allowance. The machine was on AC with a 27.98 s averaging window. Keep the power settings fixed across the comparison.

| Across 278 checks | Total | Measured rate | Rate at 60 s with unchanged totals |
| --- | ---: | ---: | ---: |
| Package energy | 2,210 ± 53 J | 14.954 ± 0.025 W | 36.83 ± 0.88 W |
| Memory controller reads + writes | 1,803 ± 39 GiB | 12.199 ± 0.029 GiB/s | 30.04 ± 0.65 GiB/s |

At 15 W, 60 s buys 900 J. That would require roughly **59% less package energy**. The package and DRAM domains are reported separately. A faster run may use a different frequency, draw on a short boost or avoid background work. Treat sustained power as a modeling assumption.

Add this option to the [Arena command](README.md) for a separate run on this host.

```sh
--system-events power/energy-pkg/,power/energy-ram/,power/energy-cores/,cycles,ref-cycles,instructions,uncore_imc/data_reads/,uncore_imc/data_writes/
```

The three runs averaged 147.76 ± 3.47 s and 1,078.90 ± 4.21 CPU-s. Each counter covered the whole timed interval. They include **all system activity**, so keep the instruction column separate from user-only counts. Validate every input hash, outcome and both charges against the production run. No proof data or previous judgments were prebuilt.

### Check the memory traffic assumption

Follow the [STREAM sizing principle](https://www.cs.virginia.edu/stream/ref.html) with a mix closer to this checker. Each of eight unpinned Rust threads owns four 32 MiB arrays and touches every 64-byte line. In each of eight rounds add two arrays into the first twice, then all three once. That gives 20 GiB of reads and 6 GiB of writes, about the same ratio as the checker. Run the same operations in sequential order and with line index `i = (1664525 * i + 1013904223) mod 2¹⁹`, starting at zero. Keep allocation and result verification outside the barriers. Build with `rustc -O -C target-cpu=native`.

[Six order-balanced pairs](evidence/architecture-bandwidth.csv) after warm-up pair zero gave the following rates. Intervals throughout this section are two-sided 95% Student intervals on trial means.

| Access order | Useful GiB/s | Controller GiB/s | Cycles / reference cycles |
| --- | ---: | ---: | ---: |
| Sequential | 15.47 ± 0.24 | 15.66 ± 0.23 | 0.444 ± 0.012 |
| Permuted | 9.21 ± 0.18 | 10.02 ± 0.20 | 0.334 ± 0.016 |
| Checker | — | 12.20 ± 0.03 | 1.017 ± 0.004 |

Two short background samples around the calibration gave 0.31 and 0.19 GiB/s. No background rate was subtracted. Even the sequential mean would require about **48% less traffic** to fit a minute. The cycle ratios show that this calibration and the checker ran under different conditions. A new layout can change both the traffic and the rate. Compare total bytes and joules for the same finished judgments and record any change in frequency.

## Which work is big enough to matter?

**Design the experiment around a whole judgment.** Two Linux recordings of the same code found hot table lookups inside several different functions. Making the whole group free leaves too much work elsewhere. The candidate needs to avoid constructing intermediate terms, looking them up and comparing them, across many ordinary proofs. Also measure the delay to Mathlib’s first worker.

[Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/55f91f7f4ecde76b456834e7d0656d87571348ee#see-through-inlining-on-linux) can expand both the sampled instruction and its callers. Record each complete check with [Linux LBR](README.md#proof-timelines), retaining debug information in the native PGO and fat LTO build. Keep this image separate from scored runs. Its code layout differs. Both recordings matched all outcomes and work and capacity charges. To repeat the table search, run

```sh
python3 ../kefir-proofiler/proofiler.py render target/trace --inline
python3 ../kefir-proofiler/proofiler.py budget target/trace/timeline.html \
  --target 60 --factor 4 --under ::kernel::table:: ::kernel::node_index:: hashbrown:: ::_mm_movemask_epi8
```

[With ordinary symbols](evidence/architecture-inline-coverage.csv), this query found 2,056 / 52,181 and 1,269 / 31,723 samples. Expanding inlined calls on the **same recordings** found 20,408 and 12,414 (39.11% and 39.13%). Include the SIMD mask extraction deliberately, even outside the checker tables. Do not infer a slow instruction from its sampled address. Counts can include neighboring instructions or work below the selected caller.

Apply the [same searches](evidence/architecture-symbols.json) to each worker, counting overlapping calls once per sample. Keep other threads fixed. For each row, model a 4× speedup inside the selected work. Entries are seconds for recordings at 43,000,019 and 71,000,021 user cycles per sample.

| Worker work selected | All CPUs busy | Same unused CPU-seconds | Longest lane including launch |
| --- | ---: | ---: | ---: |
| Tables | 98.6 / 98.9 | 115.1 / 112.7 | 87.8 / 85.1 |
| Tables and binding access | 91.2 / 91.5 | 107.7 / 105.3 | 84.0 / 82.0 |
| Also conversion | 64.6 / 65.1 | 81.1 / 78.9 | 68.9 / 65.8 |
| Checking, inference misses, memoized evaluation and thunks (`open`) | 54.0 / 54.1 | 70.5 / 67.9 | 62.9 / 59.6 |
| Every worker dispatch | 44.0 / 44.2 | 60.5 / 58.0 | 57.8 / 54.5 |

Each column tests a separate constraint. The last starts all exports at zero and retains their individual delays to first dispatch. Mathlib limits every row. Even completely removing the selected table work leaves 85.7 / 85.9 s at full occupancy. The last row uses dispatches alone. All other rows estimate eligibility from bounded stacks with 54,442 / 33,129 perf throttling events across the captures. The two periods test sensitivity. Neither gives a run-to-run confidence interval.

## Could we skip enough repeated or exceptional work?

[Measure jobs](evidence/architecture-jobs.csv) on the seven largest inputs, in forward and reverse order. Each diagnostic O2 run saw the same 1,432,133 successful frozen jobs. Record thread CPU around each job. Time outside the measured intervals, including the observer, was 5.56 / 5.59 CPU-s out of 1,074.72 / 1,073.26. Two different questions use the same observations.

* **What if repeated declarations were free?** Group by a 64-bit fingerprint of the full tagged name. There were 758,784 groups. Grant even collisions and unrelated proofs with the same name a match. Paying only the cheapest occurrence removes 33.42% / 33.43% of job CPU. Even removing every member of every repeated group, including the first, removes 49.49% / 49.41%. A name supplies no proof. No checker consulted the groups.
* **What if we could predict the expensive jobs?** [Rank within each export](evidence/architecture-rank.csv) by the *other* run's CPU time. For a separate comparison, rank by charged work. Neither signal is free to obtain in a fresh check.

Feed the remaining CPU fraction per export to [Proofiler budget](https://github.com/SaveTheRbtz/kefir-proofiler/tree/55f91f7f4ecde76b456834e7d0656d87571348ee#could-faster-workers-meet-a-deadline) with `--remaining`. Apply each fraction uniformly to the export's workers. Leave all other exports unchanged for the rows below. The [four combinations](evidence/architecture-scenarios.csv) of two job observations and two timelines give these ranges in seconds.

| Scenario | All CPUs busy | Same unused CPU-seconds | Longest lane |
| --- | ---: | ---: | ---: |
| Pay the cheapest check per name | 96.4–96.8 | 110.5–113.0 | 89.6–92.9 |
| Delete even the first check of every repeated name | 76.8–77.2 | 90.9–93.3 | 82.0–85.3 |
| Delete the costliest 5% by previous CPU | 68.7–68.9 | 82.7–85.2 | 69.8–73.0 |
| Delete the costliest 10% by previous CPU | 53.2–53.3 | 67.1–69.7 | 60.6–63.9 |
| Accelerate the costliest 25% by 4× | 58.8–58.9 | 72.7–75.3 | 62.8–66.1 |

In the scenarios CSV, `free` deletes all repeated names, `minimum` pays the cheapest and `ordered` pays the first in descending job-count order. Their speed factor applies to all remaining workers. For `cpu` and `work`, the suffix is the percentage selected and speed applies only to those jobs. Distribution across workers, dependencies and cache effects can change. Keep the original independent checks as the acceptance test.

## Can one representation serve checking, evaluation and comparison?

Test a different unit of work. Give a block of applications its function, ordered arguments and **just the typed bindings each child uses**. Pass these views through inference, suspended substitutions and comparison without constructing a new dictionary at each transition. Distinguish the type of an argument from its unforced value. Preserve exact source and universe identity, premise order, scope, checkedness and the original work and memory limits. A projection can locate a variable. It cannot certify a judgment or decide that a discarded argument needs no type check.

[McBride's co-de-Bruijn terms](https://arxiv.org/abs/1807.04085) illustrate pruning scopes near the root. [Abel and Kraus, p. 10](https://arxiv.org/pdf/1111.0085#page=10) found nearly equal elapsed times for ordered lists and ordinary closures on their full proof input. A compact environment alone offers little reason to expect the required speedup.

### What does it cost to prepare the views?

Use the [original row's binding mask](../../src/syntax/expressions.rs) after the input graph freezes. Number the set bits of the parent in order. Each child selects positions in that tuple. Shift the body's mask right by one under a binder and retain the new variable separately if bit zero was set. Keep domains and let values in the old context. Parent and child masks are already available, so independent chunks can be processed concurrently. Never treat a missing mask as an empty one.

[Four pairs per input](evidence/architecture-setup.csv) switched the pass off (A) and on (B) in the same native O2 image. Each B built two 32-bit selections per source row plus one extra word per let. A separate inverse check reconstructed the child masks and checked the parent unions. The plan was then dropped. Setup includes allocation, worker launch, fill and release, excluding the inverse check. All original reports matched byte for byte within each comparison. The diagnostic paid for its storage separately. A production implementation would have to fit in the same managed budget as checking.

| Original input | App, lambda, Pi and let rows with short masks | Extra payload | Setup wall (ms) | Setup CPU (ms) |
| --- | ---: | ---: | ---: | ---: |
| Init | 5,902,855 / 6,074,219 | 46.87 MiB | 23.98 ± 1.40 | 147.06 ± 2.83 |
| Std | 9,235,510 / 9,814,309 | 75.83 MiB | 38.20 ± 1.45 | 236.80 ± 5.09 |

A second build kept the plan alive during Std checking and removed the inverse pass. Construction cost 239.11 ± 3.58 CPU-ms. At this rate, 232.6 million input records would cost about 5.2 CPU-s to prepare. This extrapolation ignores differences in syntax and contention. In four pairs the **whole process** changed by +0.68 CPU-s [−1.92, +3.28] and +0.055 wall seconds [−0.717, +0.828]. The checking code did not consume the plan in either experiment. Actual savings and interactions with the rest of the working set remain unmeasured.

### How much checking time could a short mask cover?

[Measure at run time](evidence/architecture-mask.csv) in a separate O2 build. On each worker sample thread CPU while a miss on an open source application is active, from inference, evaluation or delayed construction. Each sample belongs to one innermost miss, or to none. For a fallback that gives up on the entire subtree, require **every enclosing miss** to fit. This credits everything inside the chosen regions, including calls that a new evaluator might still need. No replay or crossing cost is charged.

| Input | Misses with stored mask | CPU with stored mask | CPU with a 32-bit plan | CPU with a 64-bit plan | CPU with a 128-bit plan |
| --- | ---: | ---: | ---: | ---: | ---: |
| Init | 98.14% | 84.51 ± 0.15% | 90.78 ± 0.07% | 94.15 ± 0.21% | 94.28 ± 0.20% |
| Std | 95.59% | 73.75 ± 0.13% | 85.02 ± 0.22% | 92.07 ± 0.17% | 92.63 ± 0.21% |
| CSLib | 97.72% | 83.50 ± 0.59% | 88.51 ± 0.31% | 92.430 ± 0.014% | 92.789 ± 0.001% |

A 32-bit plan here assumes the exact support can be recovered whenever the highest required index is below 32. The current mask can be absent even there. A deep child can force range-only storage before a binder reduces the range again. On Std, recovering those masks adds **0.38 percentage points of misses** and **11.27 ± 0.14 percentage points of worker CPU**. The wider columns similarly estimate eligibility by index range. An eligibility estimate includes the entire interval of a failed call as well. None measures a faster implementation.

Use the `tree` columns for this table. The `near` columns allow reentry on a narrower nested miss, `job` classifies the entire job by its widest miss and `fit` counts individual misses. Width counts were repeatable. The time columns use four runs each for Init and Std and two for held-out CSLib, with different sampling periods. The narrow intervals on CSLib only describe agreement between those two observations. They cannot account for systematic error. Intervals here and for setup are 95% Student intervals on trial means or paired differences. The observer changed total CPU by +3.06% [−4.35%, +11.06%] on Init, +2.02% [−1.44%, +5.60%] on Std and +5.56% [−11.39%, +25.74%] on CSLib, using paired log ratios. All outcomes and original charges matched. Sampling and O2 code generation can affect these fractions.

### What would justify replacing the evaluator?

Transfer the worker fraction from the two full timelines to the direct timing series. That gives 972–973 worker CPU-s out of 1,074. Add the illustrative 5.2 CPU-s for setup. The [two timeline observations](evidence/architecture-inline-coverage.csv) store eligible CPU divided by eight in the `all` rows. Divide this by the sum of eligible and other seconds to recover the worker fraction. For a fraction *f* of worker CPU sped up by *k*, subtract `worker CPU × f × (1 − 1/k)` from total CPU. Allow 480 CPU-s with perfect occupancy, 441 at current average occupancy or 384 if the current absolute idle time persists.

| Speed inside the new evaluator | Worker coverage needed at full occupancy | At current occupancy | With unchanged idle time |
| --- | ---: | ---: | ---: |
| 4× | 82% | 88% | 95% |
| 5× | 77% | 82% | 89% |

**Test a 64-position view first.** Keep the existing compact rows and compare with computing wider selections only for affected subgraphs. Test a consumer that checks a complete dependent application and uses those same views to evaluate its result type and compare it with the expected type. Measure conversions back to ordinary values, memo lookups, allocations and repeat visits. Count every fallback and every failed attempt. At 92% coverage even a fourfold improvement needs a smaller idle interval. Measure Mathlib's first dispatch and last lane again before expanding the implementation. Recheck negative premises and the full independent exports before accepting any gain.

### Does that coverage hold across all 278 exports?

**Fall back within a declaration.** Test a 64-position view for one dependent application at a time. Handle wider scopes on demand. Con Leche shows why the fallback matters. A single wide use can otherwise exclude a large amount of work that would fit.

[Two full runs](evidence/architecture-scope-inputs.csv) used the same observer at periods of 1,250,047 and 2,270,041 ns of thread CPU. All input hashes, 162 accepts, 116 rejects and both production charges per export matched. The two runs each saw 499,419,577 qualifying misses on 88 workers in 11 exports. The table shows the share of sampled worker time in an eligible region. The other 267 exports had no such workers. Their full costs remain in the model.

| Input | Existing mask | 64 positions | 128 positions | 64 with whole-declaration fallback, at most |
| --- | ---: | ---: | ---: | ---: |
| All workers | 76.20 ± 0.68% | 91.43 ± 0.13% | 93.58 ± 0.09% | 89.21 ± 0.46% |
| Mathlib | 80.91 ± 0.46% | 93.45 ± 0.28% | 94.56 ± 0.25% | 93.45 ± 0.28% |
| Cedar | 64.28 ± 0.73% | 83.65 ± 1.14% | 92.19 ± 1.59% | 79.70 ± 1.85% |
| Con Leche | 36.99 ± 1.78% | 78.92 ± 1.15% | 90.89 ± 1.16% | 54.25 ± 0.42% |

The 95% Student intervals describe repeatability over two runs of this O2 observer. In the first run 21,456 of 910,116 timer ticks were delivered late and attributed to whatever was running at delivery. In the second that fell to 12 of 511,813. The small intervals cannot exclude systematic error from sampling or instrumentation.

Local fallback requires all enclosing misses to fit (`tree`). Whole-declaration fallback requires **every** miss in the job to fit. The observer retained separate counts for time inside a matching stack and time in jobs whose misses all fit. On each worker take the smaller count as the upper bound for the intersection. For the lower bound subtract time outside all observed misses from the second count, flooring at zero. Sum those bounds across workers. The `whole_64_hi` column is optimistic even before charging for any restart.

### Would a fivefold improvement be enough?

[Cross both observations with both Proofiler captures](evidence/architecture-scope-budget.csv). For each export, set `remaining` to `1 − 0.8 × tree_64 / samples` in the [`--remaining` CSV](#could-we-skip-enough-repeated-or-exceptional-work) and use `--factor 1`. The fraction already includes the speedup. Give no credit outside worker dispatches. Use the same method for the other widths. The ranges in seconds span four scenarios before setup and transfers. They show sensitivity to the recordings.

| Region running 5× faster | All CPUs busy | Same unused CPU-seconds | Last lane including launch |
| --- | ---: | ---: | ---: |
| Existing mask | 61.4–61.6 | 75.4–77.9 | 61.6–64.9 |
| 32 positions | 53.6–53.8 | 67.6–70.1 | 57.9–61.3 |
| 64, whole declaration at best | 48.5–48.7 | 62.5–65.0 | 54.7–58.0 |
| 64, local fallback | 46.3–46.5 | 60.3–62.8 | 54.7–58.0 |
| 128, local fallback | 44.2–44.4 | 58.1–60.7 | 54.0–57.3 |

Mathlib finishes last in all four scenarios. The model applies one coverage fraction per export. Assigning Mathlib’s least favorable observed coverage to its longest worker raises the 64-position estimate for that lane to 55.2–58.6 s. Cedar and Con Leche together account for 52.19 ± 3.07% of the extra sampled time that widening from 64 to 128 positions would reach.

**Test the evaluator and the launch delay together.** At 5× with 5.2 CPU-s of preparation, the 64-position case needs to recover another **7.3–27.8 CPU-s of idle time** in the recorded schedules. Multiply the excess over 60 s in the middle column by eight and add preparation. With those gaps unchanged the new path would need to be 5.21–5.90× faster before charging for transfers.

The shorter direct runs have less idle time. Transferring the same per-export coverage, weighted by dispatched CPU, to 972.5 worker CPU-s gives about 58 s at 5× including preparation. That margin is smaller than the direct timing uncertainty alone. Measure total CPU time, Mathlib’s first dispatch and the final join in the same run before relying on the projection.

## What if every return to a source row were free?

**Frequent repeats account for a minority of the time.** A first visit can lead to a whole proof. A later visit might only construct a suspended argument. In [two fresh Arena runs](evidence/architecture-repeat-inputs.csv) both observers counted 499,419,577 open application calls after the existing fast paths. They saw exactly the same counts in each export. Each run reproduced all input hashes, 162 accepts, 116 rejects and both resource charges on all 278 exports.

| Earlier visit on this worker | Matching calls | Sampled worker time | Seconds left at full occupancy | With recorded idle time |
| --- | ---: | ---: | ---: | ---: |
| Same row, any operation | 415,739,370 | 38.95 ± 0.89% | 88.8–89.2 | 102.8–105.4 |
| Same row and operation | 341,014,806 | 32.58 ± 0.91% | 96.7–97.1 | 110.8–113.4 |
| Same row and operation in this job | 202,258,329 | 16.84 ± 0.42% | 116.4–116.7 | 130.4–132.9 |

The broadest match covered 41.12 ± 0.91% on Mathlib and 32.33 ± 0.32% on Init. Grant it a free answer even when bindings, universe arguments or checkedness differ, or when a previous attempt failed. An actual checker must establish the full judgment. The experiment never returned an answer from these matches. It measures one form of worker-local reuse. Different source rows can still represent equivalent work.

### How to count a return

Use the [same four entry sites](#how-much-checking-time-could-a-short-mask-cover) as the width experiment. Distinguish inference, evaluation including forcing, and construction of a delayed value. Give each frozen worker its own initially empty array indexed by original expression slot. A word stores the last job number and two sets of three bits, one for operations seen during the worker's lifetime and one for operations seen in that job. Test before setting the bits. Start job numbers at one. Clear the job bits on the first visit in a different job.

On entry combine the matches with those already active on the call stack. Restore the previous set on return. Count each thread CPU tick once per active category regardless of recursion. Raw columns starting with `infer_`, `eval_` or `delay_` count calls. The unprefixed columns `any`, `role` and `job_role` count ticks. The three rows overlap.

Keep this extra storage and timing code in a separate native O2 observer. At sampling periods of 1,700,033 and 2,270,041 ns, 3,021 of 725,550 and 23 of 515,193 ticks respectively arrived late. Assign those ticks at delivery. The ± values are 95% Student intervals over two runs. They describe repeatability and cannot correct for observer overhead or sampling bias.

### How fast must a first visit be?

Split the time under open application calls into two disjoint parts. Give any nested repeat priority, including its entire subtree. The remaining time inside a call goes to first visits. For each export divide each count by all its worker ticks. [Apply those fractions](evidence/architecture-repeat-budget.csv) to each of the two Proofiler timelines with `budget --remaining`. Keep other work fixed. The ranges span the four combinations of period and timeline. They are model sensitivities, with no claim of measured speedup.

Even deleting all first-visit time alone leaves 68.6–68.8 s at full occupancy. To test a mixed strategy, divide each part by its own speedup, add unchanged time, then solve for the first-visit speedup that gives 60 seconds. The [calculation](evidence/architecture-repeat-tradeoff.csv) includes the illustrative 5.2 CPU-s of setup in both total work columns. The last column preserves the delay to Mathlib's team launch and excludes extra setup on that lane.

| Speedup on repeats | First visits at full occupancy | With recorded idle time | On the longest lane |
| --- | ---: | ---: | ---: |
| 3× | 2.98–3.01× | 7.56–10.56× | 3.82–5.80× |
| 5× | 2.33–2.35× | 4.41–5.30× | 2.75–3.64× |
| Free | 1.75–1.76× | 2.72–3.04× | 1.93–2.34× |

At **5× on both**, the model gives 58.2–60.8 seconds with the recorded gaps. This is the broader scope of all open applications, including wide ones. A prototype that only speeds up repeated work still has to explain where it saves the cost of building and comparing the first result.

## Would a compiled application be enough?

**Only if it also accelerates conversion.** Use a compiler to specialize the recurring operations of applying a constant at a given arity. A program could know how to find and instantiate each Pi binder, test the arguments and compare the resulting types. Every use would still have to supply its own proof obligations, universe instance and substitutions. Measure the cost of building a program during the check. A match on the key below confers no typing authority.

### Give time to just one call

In [two full checks](evidence/architecture-calls-inputs.csv), instrument `infer_application` and `small_application` on entry. Follow the syntactic spine to its head, even past any closed prefix that ordinary inference could check separately. Count arguments. For a constant head, record how many times this worker previously saw the same name slot and arity in this export. Both operations contribute. The optimistic model lets a program compiled during one operation serve the other. Different universe instances, bindings and arguments can all select the same key.

Assign each thread CPU sample to the **innermost** of these calls. A nested bound-headed application interrupts its caller's attribution even if it runs under an eligible constant. Separately track whether any nontrivial `defeq_with` comparison is active. Direct value identity returns before that marker. Count the intersection once. Some work assigned to a caller would still need to run in callees that don't set a marker. The estimate also credits failed attempts.

Across 11 exports, 88 workers made **447,781,002 calls** in each run. Of those, 412,807,201 had a previously seen key. Summing distinct keys on each worker gives 3,237,731 possible programs. Even after 64 earlier visits, 380,976,408 calls qualify. That last group accounts for 74.73 ± 0.45% of sampled worker time. A visit measures an opportunity for specialization. It does not establish that execution would take the same path.

Both runs checked all 278 inputs and reproduced every verdict and work and storage charge. At thread CPU periods of 1,700,033 and 2,270,041 ns, 2,772 of 720,688 and 5 of 538,502 ticks respectively were delivered late. Charge them at delivery. Exclude 52,873 and 39,535 ticks inside the observer's key construction and lookup. The ± values are 95% Student intervals across the two runs. Neither the timer nor these exclusions correct for changes to code layout and memory traffic.

### What is left if it works?

[Cross the two observations with both Proofiler timelines](evidence/architecture-calls-budget.csv). Reuse the [per-export calculation](#what-if-every-return-to-a-source-row-were-free) with no benefit outside the worker intervals. A repeated call has at least one earlier visit to its key. In the data, `plain1` excludes time inside comparisons, `warm1` includes comparisons under repeated calls, and `both1` also accelerates comparisons elsewhere. The numeric suffixes give the minimum number of previous visits. All times below are modeled seconds before any extra setup.

| Work removed or accelerated | Worker time | All CPUs busy | Same unused CPU-seconds | Last lane with launch |
| --- | ---: | ---: | ---: | ---: |
| Conversion free | 55.44 ± 0.42% | 68.3–68.6 | 82.3–84.9 | 66.9–70.2 |
| Free repeats outside conversion | 37.91 ± 0.22% | 90.2–90.4 | 104.2–106.7 | 80.6–83.9 |
| Repeats including conversion under them, 5× | 87.01 ± 0.52% | 50.7–50.9 | 64.7–67.2 | 57.4–60.7 |
| Repeats and all conversion, 5× | 93.34 ± 0.20% | 44.4–44.6 | 58.4–60.9 | 54.2–57.5 |
| At least 16 earlier visits and all conversion, 5× | 90.50 ± 0.13% | 47.2–47.4 | 61.2–63.7 | 55.6–58.9 |
| At least 64 earlier visits and all conversion, 5× | 88.14 ± 0.27% | 49.6–49.8 | 63.5–66.1 | 56.7–60.0 |

### How much must comparison improve?

Give the 37.91% outside conversion a fivefold improvement. [Solve for conversion alone](evidence/architecture-calls-split.csv) using [Proofiler’s `--split`](https://github.com/SaveTheRbtz/kefir-proofiler/tree/e3a68941c7e5dc5f67538e1c8e4dcf55cffb8773#how-much-faster-must-a-second-change-be). For each export write one CSV row with the header `export,fixed,eligible`. Let *a* be the fraction of ticks in repeated applications outside comparison and *c* the fraction in any comparison. Set `fixed` to 1 − *a* − *c* + *a*/5 and `eligible` to *c*. Fractions refer to the original time. Leave all other exports alone.

```sh
python3 ../kefir-proofiler/proofiler.py budget target/trace/timeline.html \
  --target 60 --factor 5 --split split.csv
```

Conversion still needs **2.35–2.36×** even at full occupancy, **4.47–5.35×** with the same gaps, and **2.89–3.80×** to finish Mathlib's limiting lane. At 5× on both parts, divide the CPU time left before 60 seconds by the number of distinct keys. The range with the same gaps runs from a deficit of 2.20 µs per key to a surplus of 4.01 µs. A large JIT compilation per key would consume this margin quickly. Even a free program cannot make a slow comparison cheap.

[Try a more specific key](evidence/architecture-calls-local.csv). Split by operation and include the exact outer syntax tag of each argument, packed into four bits. Assign no match beyond 32 arguments. On Init, the number of distinct keys grows from 110,376 to 273,659. On Std it grows from 182,269 to 441,292. With 64 earlier visits required, coverage on Init falls from 72.02 ± 2.99% to 57.49 ± 5.06%, and on Std from 69.64 ± 0.75% to 55.51 ± 1.97%. Few distinct programs and stable control flow are different requirements.

These are separate diagnostics on the original Init and Std exports, with two pairs per case in opposite order. Even the coarser observer raised total CPU use on Init by 11.02% [10.61%, 11.43%] and on Std by 9.36% [6.79%, 11.98%]. Those are 95% Student intervals on paired log ratios. The figures above measure coverage in these observers. Use direct production runs to decide whether to ship a change.

### Which designs did we try?

The [native O2 screens](evidence/architecture-variants.csv) use two fresh pairs in opposite order per input, automatic proof workers, 24 codegen units, mimalloc, both graph features and no LTO. Each image ran on the exact same original export as its control. All verdicts and declaration counts matched. Keep changed work and memory charges visible. A probe that loses a shared identity can cost time or change which proof fits a budget. The table gives paired percentage changes and 95% Student intervals on log ratios. Counter coverage was at least 95%. L2 fills measure cache traffic at one level. Memory in the last column is the deterministic change in peak managed capacity, in percent.

| Experiment on Init | User instructions | L2 fills | Wall time | Managed peak |
| --- | ---: | ---: | ---: | ---: |
| `joined/fused` | −1.36 [−1.36, −1.35] | +1.77 [+0.82, +2.73] | +1.87 [−4.72, +8.92] | −0.57 |
| `unified/united` | −0.37 [−0.37, −0.37] | +2.38 [−0.57, +5.41] | +3.45 [−10.68, +19.82] | −7.13 |
| `acyclic/both` | +0.05 [+0.03, +0.07] | −6.89 [−12.11, −1.36] | −0.20 [−13.55, +15.20] | −6.91 |
| `stable/bank` | +7.13 [+7.12, +7.15] | −4.83 [−9.18, −0.28] | +1.02 [−10.13, +13.55] | +4.50 |
| `stable/fused` | +8.69 [+8.65, +8.73] | −6.88 [−17.24, +4.79] | +3.61 [−55.02, +138.68] | −0.94 |
| `micro/suspend` | +3.10 [+3.09, +3.11] | +4.23 [−0.30, +8.97] | +1.91 [−34.08, +57.54] | +0.76 |
| `micro/zipper` | +8.94 [+8.93, +8.96] | +4.44 [+0.79, +8.21] | +1.79 [−7.66, +12.19] | −0.39 |
| `micro/fusion` | +9.53 [+9.48, +9.57] | +2.84 [−10.20, +17.76] | +6.40 [−1.85, +15.36] | −0.45 |

* **Skip memoization on a single edge.** Mark an application when the decoder sees it as an argument. Invalidate the hint on a second edge or any other parent position. Use two otherwise unused binder bits and remove them from the logical descriptor. In a [separate diagnostic](evidence/architecture-fanout.csv), only 5.57% of checked inference requests for these open applications hit on Init, against 62.39% for other open applications. Std gave 4.90% against 58.63%. The hinted inference misses enclosed 77.66 ± 0.66% and 71.62 ± 0.05% of worker samples. Much of this time belongs to the children. Ordinary evaluation of those same candidates also had 22.37% and 16.77% hits respectively. Skipping both stores (`acyclic/both`) lost some sharing and changed work charges.
* **Pass the computed operands on.** Reuse the last completed short inference's known operands in evaluation only when both source children, the raw caller and the instance agree (`joined/fused`). Re-enter ordinary demand for missing values. This also avoids redundant node loads. On Std it saved 1.17% [1.16%, 1.18%] of instructions. Putting a checked type and evaluation in independent fields of one exact table (`unified/united`) reduced Std's charged peak by 5.87%, but measured peak RSS rose by 12.25% [2.46%, 22.98%].
* **Share an immutable frame.** Give a beta or Pi application a bank of slots. Refer to the same slots through stable prefixes under nested calls (`stable/bank`). Use the single-edge hint to issue an executable call against those slots, keeping source operands for first demand (`stable/fused`). In a [separate count](evidence/architecture-frames.csv) on Init, 411,057 slots could serve both a prefix and the program. Compare this with 9,677,543 checked Pi arguments. On Std the corresponding counts were 604,155 and 16,149,608. These ratios describe call volume.
* **Compare before constructing.** Keep the final type suspended (`micro/suspend`), compare its source with the substituted expected type (`micro/zipper`), or keep the recipe inside the inference entry (`micro/fusion`). Preserve the obligation to synthesize an intrinsic type. A missed shortcut must continue ordinary checking. Review found that the last two prototypes indexed a leaf probe differently from its writer for some universe instances. Full tags prevented false hits, but the measurements include avoidable misses. No estimate is available for the corrected implementation.

Other rows in the raw data cover packed spines and disjoint suspension IDs (`machine`), flat telescope substitutions (`blocks`), reverse indices on the values themselves (`linear`), separately growing subtables of exact memo entries (`columns`) and grouping replaceable entries by nearby value IDs (`tiles`). None establishes the large reduction in end-to-end service the minute requires. These screens cannot rule out small wall-time gains or predict a different design with the same aim.

## Can the checker predict the whole comparison?

**A frequent path can be a very short one.** Even if a checker could select the right sequence from every earlier comparison on the worker, it would cover about 23% of comparison time. The price of handling a new sequence matters much more than the call counts suggest.

A comparison can only follow a previously compiled straight-line path if it takes the required branches. Test a generous version. Give each worker a dictionary of the paths already completed in this export. Record each **outermost nontrivial** call to `defeq_with` from after the identity and entry checks to return from `defeq_inner`. Include all of its nested calls. Keep the observer separate from the production checker. No part of the checker reads a prediction.

### What counts as a match?

Record a byte for a comparison's entry mode and a byte for its exit (true, false or error). Between those, record entries to slow comparison, quick comparison, lazy delta, unfolding a value, weak head reduction without delta, forcing a recipe, the two spine comparison routines, a short application, application inference, applying several arguments and instantiating a binder. Preserve their order. Two paths match when these byte strings match exactly. Ignore operand identities, universe levels, reductions inside unmarked functions and all other branches. Even a match can still require different checks.

Keep the first 4,096 events plus one overflow marker. Skip longer paths. Admit new strings until a worker's dictionary reaches 64 MiB of payload, then continue looking up old ones. The data distinguish a new path, a match on the last path for this key, another match among the last four, a match outside the four for a known key, a match for a new key and both limits. The last three outcome columns overlap these categories. The event totals include the overflow marker.

* **Last** predicts the previous path for the same comparison mode and ordered pair of heads. Use a value's tag. Add its name slot and arity for a constant, the spine length for a local, or the structure name slot and field index for a projection. Leave suspended values unforced.
* **Four** grants a free choice among the last four distinct paths for that key. Update their order on every access.
* **Any** grants a free choice among **all** previously recorded paths on this worker, even for unrelated keys.

Count how many thread CPU ticks arrive during each top-level comparison. Attribute that count to the decision after the comparison ends. Exclude the dictionary lookup, update and key construction. Keep ticks at the boundary between reading the counter and changing the timer category as unmatched comparison time. The extra event writes inside each path still cost CPU time.

Across [two independent full checks](evidence/architecture-paths.csv) the 88 workers saw exactly **109,674,644** top-level comparisons. The paths had 6,417,628 distinct byte strings and 179,644 head keys summed over workers, after applying the recording limits. The verdicts, input hashes and both resource charges agreed on all 278 exports. Even errors are allowed in the path alphabet. Eight comparisons returned false and none returned an error.

| Prediction | Calls covered | Sampled comparison time | On Mathlib alone |
| --- | ---: | ---: | ---: |
| Last | 69.55% | 3.98 ± 0.13% | 3.56 ± 0.04% |
| Four | 81.52% | 9.64 ± 0.57% | 9.19 ± 0.30% |
| Any | 93.52% | 22.91 ± 0.09% | 20.94 ± 0.14% |
| First observation | 5.85% | 61.16 ± 1.06% | 59.32 ± 0.35% |
| Beyond recording limits | 0.63% | 15.85 ± 0.91% | 19.67 ± 0.38% |

The first three rows are nested. The call percentages are deterministic counts. Sample intervals are two-sided 95% Student intervals across the two periods used above. Of 750,501 and 557,667 ticks, 3,319 and 19 arrived late, 33,426 and 24,866 were in observation, and 314 and 209 were at comparison boundaries. The observer saw conversion for 56.52 ± 0.18% of worker time, about one percentage point more than the application observer. This difference is a warning about systematic measurement error. In [separate local checks](evidence/architecture-paths-local.csv) the comparison observer added 12.37% [0.96%, 25.06%] to total Init CPU time over two pairs. An unrelated test overlapped part of the last Std control, so use those two runs only for the counts.

### What would perfect prediction buy?

[Model two changes together](evidence/architecture-paths-budget.csv). In each export let *p* be the fraction of comparison ticks covered by that prediction. Match the two observers by CPU sampling period. Use the split above with an eligible portion *cp* and unchanged time for the remaining *c*(1 − *p*). Scale both the matching comparisons and the repeated application time outside conversion by 5×, or remove both for the limit case. Cross both periods with the two timelines. Keep the remaining work, including unmatched boundary ticks, in every model.

| Paths given a speedup | Both 5×, full occupancy | Both free, full occupancy | Both free, original idle time | Both free, last lane |
| --- | ---: | ---: | ---: | ---: |
| Last | 97.4–97.6 | 87.4–87.7 | 101.4–103.9 | 79.2–82.5 |
| Four | 94.3–94.5 | 83.5–83.7 | 97.5–100.0 | 77.0–80.2 |
| Any | 87.0–87.2 | 74.4–74.6 | 88.3–90.9 | 72.4–75.6 |
| Any plus every path beyond the limits | 78.2–78.4 | 63.4–63.6 | 77.4–79.9 | 64.6–67.9 |

The ranges in seconds reflect the four input combinations. The last row already gives credit for every unknown path beyond the recording limits. It still requires doing something about first occurrences. An algorithm that avoids comparison before it starts or reuses smaller pieces inside a new comparison can reach work that this model leaves in place.

## How short does a sequence have to be to repeat?

**A whole comparison is too large a unit for this kind of reuse.** In this projection, 8-event groups and their short tails repeated during 98.38 ± 0.15% of comparison time. For 32 events, coverage fell to 49.52 ± 0.09%. Test whether the short groups can be recognized early enough to help. The measurement knows the sequence only after executing it.

### Count partial matches

Use [the same events](#what-counts-as-a-match) and start a fresh sequence at each outermost comparison. Take nonoverlapping groups of 8, 32, 128 or 512 events in parallel over the same stream. Restart the grouping at every comparison. A final group with fewer events is a tail. Keep separate dictionaries by worker and group size, starting empty in each run. Credit only earlier groups, even if they belong to the current comparison. These events describe execution and can cross call boundaries. They omit operand identities, so they cannot serve as proof certificates.

Pack up to eight tags left to right in six bits each, starting from the word 1. That encoding is exact, including length. To combine successive words, start from zero, multiply by `0x9e3779b97f4a7c15` modulo 2⁶⁴, rotate left by 17 bits and XOR in the next word. Give even collisions in longer groups a match. Limit each dictionary to 2²² entries. The `blocked` columns record misses after saturation. No dictionary ran out of entries.

Record thread CPU ticks at the end of each eight-event group or final tail. Sum those increments for longer groups. Assign a tick to the group that ends after its delivery. Exclude the time spent probing and updating dictionaries. In [two full runs](evidence/architecture-fragments.csv) the observer recorded **2,002,416,232 events** in the same 109,674,644 comparisons. Both reproduced all 278 input hashes, verdicts, work charges and peak capacities. With thread CPU periods of 1,700,033 and 2,270,041 ns, 3,502 of 785,818 ticks and 21 of 587,849 ticks arrived late. Count these at delivery. Exclude 68,960 and 51,905 ticks respectively in the observer.

In [two reversed pairs on each smaller check](evidence/architecture-fragments-local.csv) the observer added 21.47% [15.53%, 27.71%] CPU time on Init and 17.16% [3.67%, 32.39%] on Std. These 95% intervals use paired log ratios. Do not transfer observer times directly to the optimized checker.

### Could these groups matter at the required scale?

The first two coverage columns give the fraction of comparison time spent in repeated complete groups and in those groups **plus** matching tails. Intervals are 95% Student estimates from the two runs. The matching group count includes tails. [For the three times in seconds](evidence/architecture-fragments-budget.csv) use the latter coverage with the per-export split above. Accelerate those groups by 5× and give the same speedup to repeated applications outside comparison. Ranges use the same four combinations of period and Proofiler timeline.

| Events | Matching groups | Full only | Including tails | All CPUs busy | Same unused CPU-seconds | Last lane |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 8 | 319,813,657 | 91.41 ± <0.01% | 98.38 ± 0.15% | 45.3–45.5 | 59.3–61.8 | 54.5–57.8 |
| 32 | 127,938,061 | 34.38 ± 0.78% | 49.52 ± 0.09% | 72.3–72.5 | 86.3–88.7 | 71.2–74.5 |
| 128 | 104,850,823 | 9.53 ± 0.15% | 29.96 ± 1.31% | 83.0–83.3 | 97.1–99.6 | 77.8–81.2 |
| 512 | 102,856,088 | 2.69 ± 0.38% | 25.39 ± 1.35% | 85.5–85.9 | 99.6–102.1 | 78.7–82.1 |

On the eight-event model the matching groups account for an estimated **1,697–1,700 ns of CPU time per match**, on average. Take the difference in `capacity_s` between the `plain1` 5× case and the eight-event 5× case, multiply by eight CPUs, and divide by 0.8 and the number of matches. The time comes from the original dispatches weighted by the observers. It includes all the work between events.

That gives **about 340 ns per matched group at 5×**, including its share of preparation and any checks required to follow that path. At 5× the recorded schedules range from 44.5 ns per match **over** the time allowance to 18.1 ns under it. Compute that balance as eight times (60 − modeled seconds with the same gaps) divided by the matching group count. If the applications alone achieve 5×, the matching comparison groups need 4.75–5.76× with the same gaps. Excluding the shorter tails raises that to 6.64–9.03×.

With 32 events per group, even removing the matching comparison work entirely would leave 65.4–65.7 seconds at full occupancy with the same 5× application improvement. In these traces, increasing the group size trades away too much coverage before any of the expected savings from specialization can help.

### Would a few hand-written cases suffice?

Keep a histogram of sampled **complete eight-event groups** on Init and Std in a separate observer. Rank groups by sampled ticks with ties broken by the packed word, ascending. Choose the ranking on the opposite export at the other period. [Count hits](evidence/architecture-fragment-transfer.csv) on each test export, divided by **all** its comparison ticks including tails. The `same` columns use the other period on the same export. The `other` columns give the cross-export percentages below after dividing by `conversion`. Both pairs on each export preserved the control report.

| Highest-ranked groups selected | Test on Init | Test on Std |
| ---: | ---: | ---: |
| 1 | 2.21 ± 1.86% | 2.07 ± 0.87% |
| 8 | 7.26 ± 2.56% | 6.67 ± 0.31% |
| 64 | 22.92 ± 7.49% | 19.83 ± 3.06% |
| 512 | 51.89 ± 8.97% | 45.36 ± 9.95% |

[The highest-ranked group](evidence/architecture-fragment-rank.csv) begins with a comparison of types, a quick check, a slow check, a spine comparison, a nonproof comparison, another quick and slow check and a weak head reduction. The table uses 95% Student intervals across two runs, with different training observations. Sparse sampling can misrank rarely observed groups. The ranking sees samples only, while the earlier dictionary sees every group. Even granting free execution on a match, the handful of most common sequences leaves most of the work intact.

### What to try in the checker

Test **one shared representation of a pending application and a pending comparison**. Let an instruction hold the function, a view of the source argument slots, their environment and universe substitution, and a continuation. A checked argument must still yield its own type. Keep that result and the original unforced value distinct, and allow a comparison to consume them directly. Allocate a persistent node only when another use needs the identity or the result escapes. Otherwise moving between two short operations should not require publishing, interning and looking up the same intermediate result.

[Vmgen](https://www.complang.tuwien.ac.at/anton/vmgen/html-docs/Superinstructions.html) illustrates combining several primitive instructions into one. [PEP 659](https://peps.python.org/pep-0659/) explains the cost of returning to generic execution midway through a large region. For Kefir, choose boundaries where the checker can continue with the same outstanding obligations. Generate the small operations from the kernel rules, independently of any library. At run time, inspect the actual tags and scopes. Charge work already performed on every exit. A failed guard must preserve all remaining checks and any limits in force.

Measure three quantities together on the next prototype.

1. **Time reached after guards.** Attribute time only to operations that can run through the proposed representation, excluding child checks that still use the old path.
2. **Cost per transition.** Include decoding, checking guards, passing operands, spills, failed attempts, and rebuilding shared results. Compare the total with the allowance above.
3. **Time to dispatch and finish Mathlib.** Measure this on a fresh full run with the other 277 exports present. An improvement in worker CPU can still leave the last team too little time.

Do not tune the number of events to eight. It is one tested length in a projection of the old code. A guarded operation must follow the semantics of the checker, and a new representation will change the event stream.

## Can the worker choose a sequence in advance?

**Knowing that a sequence recurs tells us little about which one to run.** Given the first event and, where available, the preceding group, the worker predicted a whole group during 25.99 ± 0.42% of comparison time. Adding the two outermost operands’ heads gave 27.61 ± 0.27%. The earlier 98% figure allowed a search for a match after the group finished.

### Test the decision before the result is known

In [two new complete runs](evidence/architecture-forecast.csv) start fresh at every outermost comparison. Use the same eight-event partition including short tails. Mark the outer return separately from a nested return. At the first event of each group, read one table using the preceding group and the known first event. The first group has no predecessor. A second table adds the outermost mode and the [ordered operand heads](#what-counts-as-a-match) observed at comparison entry. Each question gets its own 32,768 direct-mapped slots per worker, each holding a full key and the four most recent distinct groups for that key. Replace on collision. The checker always takes the original path. Only the diagnostic reads or updates the tables.

For reproduction, encode the entry modes in declaration order starting at zero, nested exits as 16–18, outer exits as 20–22 and the twelve intermediate events in [recording order](#what-counts-as-a-match) starting at 32. Add one to each tag. Pack the previous group in six bits per tag, earliest in the low bits. Shift left six and append the known tag. To locate the slot, fold in seven words in order, the mode and the two head triples (all seven zero for the first table). For each word, XOR it into the running value, multiply by `0x9e3779b97f4a7c15` modulo 2⁶⁴ and rotate left 25. Take the low 15 bits. Use value tags for constant, local, projection, indirection, sort, lambda, Pi, lambda type, arrow, natural, string and delayed value in that order, starting at zero. Use zero for absent name and length fields.

* **Latest** picks the last continuation for this key before the next event. A complete hit predicts up to seven transitions correctly.
* **Prefix** also gives the latest choice credit for the part before the first disagreement. Require at least two matching tags. Include the work from the last matching tag until the next tag, even when this work makes the prediction fail.
* **Choose from four** allows a perfect choice among the four stored continuations after observing the group. This tests a more generous dispatcher. It cannot measure an online decision.

For each event count the thread CPU ticks until the next event or return. Exclude setup, prediction and updates. The count still includes marker overhead, unobserved calls and work that would survive a correct prediction. The `best1` and `best4` columns give an additional hindsight test. For each key, choose the one or four groups with the most ticks over this very run, even on their first use. A key sampled only once scores perfectly. In the CSV, `warm`, `latest` and `four` count groups with a prediction, a complete latest match and a complete match among four. Divide `exact`, `prefix`, `any` and `choice` by `conversion` for the table below. The `paid` column counts ticks with any prediction and `contexts` counts the keys with at least one sample. No memory or warm-up limits apply to those columns.

The two periods of 1,700,033 and 2,270,041 ns reproduced **322,401,987 groups**, all [comparison counts](evidence/architecture-fragments.csv), the 278 input hashes, verdicts, work and peak capacity charges. Of 788,153 and 587,878 ticks, 3,492 and 26 arrived late and were counted at delivery. Exclude 57,958 and 43,390 in the observer. In [two reversed pairs](evidence/architecture-forecast-local.csv) on each smaller input, total CPU changed by +22.37% [−13.25%, +72.59%] on Init and +17.68% [+12.04%, +23.62%] on Std. These are 95% Student intervals on paired log ratios.

### Does recovery from a wrong prediction close the gap?

Use 95% Student intervals across the two sampling periods for the comparison percentages. [Model 5×](evidence/architecture-forecast-budget.csv) on the selected time and on repeated applications outside comparison. Use the same four combinations as above. Keep every miss and the remainder of each failed group at original cost. Assume no added overhead.

| What the worker knows | Match | Comparison time | All CPUs busy | With recorded gaps |
| --- | --- | ---: | ---: | ---: |
| Previous group | Latest | 25.99 ± 0.42% | 85.2–85.6 s | 99.2–101.8 s |
| Previous group | Prefix | 45.50 ± 0.39% | 74.5–74.8 s | 88.5–91.0 s |
| Previous group | Choose from four | 45.03 ± 0.07% | 74.7–75.0 s | 88.8–91.3 s |
| Previous group | Best prefix of four | 67.08 ± 0.75% | 62.6–62.8 s | 76.6–79.1 s |
| Also operand heads | Latest | 27.61 ± 0.27% | 84.3–84.7 s | 98.4–100.9 s |
| Also operand heads | Prefix | 42.77 ± 0.30% | 76.0–76.3 s | 90.0–92.5 s |
| Also operand heads | Choose from four | 43.19 ± 0.02% | 75.8–76.0 s | 89.8–92.3 s |
| Also operand heads | Best prefix of four | 56.13 ± 0.04% | 68.6–68.9 s | 82.6–85.1 s |

**Stop using fixed groups as the execution unit.** Even making the best of the two single-choice prefixes free leaves 68.2–68.5 seconds at full occupancy. Choosing the best prefix from four with hindsight and making it free leaves 67.3–69.8 seconds with the recorded gaps. Both cases still assume a separate 5× improvement to repeated applications outside comparison. Fixed grouping loses the chance to resume inside a miss. Test a machine that follows the actual outcome of each rule and passes its arguments straight to the next rule.

The difference matters for the choice of screening input. Adding operand heads gave 37.66 ± 0.91% for a complete latest prediction on Std, and only 22.71 ± 1.16% on Mathlib. Both were measured with the same two sampling periods. Screen the cost of an individual operation on Std and check coverage on the full workload.

### Would cheaper dispatch alone be enough?

**The new evaluator has to change how it looks up values and bindings.** Keep these operations at their original cost while granting 5× on both the rest of conversion and the repeated applications outside it. The narrowest joint search gives **66.5–67.8 seconds at full occupancy**.

In each [inline recording](#which-work-is-big-enough-to-matter), select samples with `::defeq_with` on the visible path. Within that set, count each sample once if any symbol from the [table or binding queries](evidence/architecture-symbols.json) also appears. Weight by that worker's running time per sample. Divide by eight for seconds at full occupancy. As a cross-check, add the eligible times of `tables+binding` and `conversion` and subtract their union. [The intersections](evidence/architecture-conversion-overlap.csv) are 30.53 and 30.73 seconds. These are inclusive paths. They can contain other work and miss callers truncated in the recording.

| Table and binding search | Share of visible conversion | Both other parts 5×, all CPUs busy | Required speedup here with the recorded gaps |
| --- | ---: | ---: | ---: |
| All [listed symbols](evidence/architecture-symbols.json) | 46.3–46.6% | 68.8–70.3 s | 3.95–5.86× |
| Exclude the generic SIMD mask operation | 43.4–43.8% | 67.3–68.8 s | 3.90–5.93× |
| Also exclude `hashbrown` | 41.9–42.1% | 66.5–67.8 s | 3.86–5.97× |

Combine the two recordings with the two [application observations](evidence/architecture-calls-split.csv). Let *C* be the conversion time in the latter estimate, *F* the fixed time after accelerating repeated applications, and *H* the intersection. Transfer either the absolute time of the intersection or its share of visible conversion multiplied by *C*. Model time as *F* + (*C* − *H*)/5 + *H*/*k*, where *k* speeds up the intersection. For the last column add the original unused time and solve for *k* at 60 seconds. The ranges span these choices. They describe model sensitivity. Neither changing the selection nor transferring between observers measures a speedup.

If the rest of conversion vanished entirely, the answer would depend on the search. With all symbols, *F* + *H* gives 61.1–63.0 seconds. With both exclusions it gives 58.2–59.8. A claim that lookup alone makes a minute impossible would depend on how we classify the samples. The need to reduce lookup costs at a finite 5× on the rest survives both exclusions.

## How long does a new value need its payload?

**Separate the lifetime of an ID from the lifetime of the data behind it.** Of the 295,974,758 values created inside a comparison, 77.77% had no further payload access after that comparison returned. Only 33.26% had no further access after the group in which they were created. That difference makes the whole comparison a better scope to test for temporary storage.

### Follow the row beyond a return

Track a [fresh value](../../src/check/environment/kernel/values.rs) through moves of the [retained graph](../../src/check/environment/kernel/retention.rs). At the paired append to `vals` and `meta`, record its initial kind, kernel instance, outermost comparison and group. Instrument the 187 indexing sites for those two vectors in the kernel. Count each subsequent access, including mutations. Count a delayed value under its initial kind even after it redirects. Keep a separate vector of these records in the observer. It moves alongside the retained graph. Charge the checker exactly as before. Exclude the extra vector and its 24-byte header from the checker budget. Keep the original 1,880-byte charge for the retained snapshot.

Use the [same event boundaries](#test-the-decision-before-the-result-is-known) and a separate interval for the work between successive comparisons. Use the widest observed scope for each value. A later kernel instance takes precedence over another comparison, and another comparison over another group. Leave an untouched row in its own category. The row's ID may still have been compared, passed to another function or stored in a table.

[The full pass](evidence/architecture-value-lifetimes.csv) tracked the same 109,674,644 outer comparisons, 2,002,416,232 events and 322,401,987 groups on 88 workers. It reproduced all 278 input hashes, verdicts and both resource charges. [Two further observations on each of Init and Std](evidence/architecture-value-local.csv) gave identical counts to their full-suite runs. These are counts from this checker on these files. No sampling interval applies. In [two reversed pairs](evidence/architecture-value-controls.csv) per input the observer added 30.15% [12.69%, 50.32%] CPU time on Init and 32.00% [9.55%, 59.07%] on Std, with paired 95% Student intervals on log ratios. Use this observer for access patterns only.

| Value created during a comparison | Created | Untouched | Same group only | Later in this comparison | Different interval | Later kernel |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Initially delayed | 33,892,269 | 6,456,725 | 1,176,876 | 19,593,108 | 5,411,183 | 1,254,377 |
| Bare head | 13,716,504 | 1,556,783 | 3,354,086 | 3,324,671 | 1,549,117 | 3,931,847 |
| Applied | 152,280,977 | 19,415,009 | 22,563,323 | 76,037,819 | 23,429,364 | 10,835,462 |
| Binder or arrow | 71,366,396 | 9,792,210 | 26,062,011 | 22,159,758 | 7,867,340 | 5,485,077 |
| Other | 24,718,612 | 218,341 | 7,837,827 | 10,621,323 | 3,688,861 | 2,352,260 |
| All | 295,974,758 | 37,439,068 | 60,994,123 | 131,736,679 | 41,945,865 | 23,859,023 |

The columns after the creation count are disjoint. “Different interval” includes the caller after comparison, another comparison, or both, in the same kernel instance. “Later kernel” requires another instance to access the retained row. “Applied” includes constant and local heads with nonempty spines.

The values created by callers have a different lifetime. Of 168,834,776 values created outside comparison, 76.29% were touched across an interval or kernel boundary. Restricting work to one comparison must still allow references back into that older graph.

The 464,809,534 rows represent 12.12 GiB of cumulative 20-byte values and eight-byte metadata. Even all comparison rows with no later observed touch account for only 6.00 GiB of initial payload. These totals count each row once. Peak live memory and traffic depend on reuse. The workers indexed the two arrays 8,490,732,156 times. A single row can participate in many lookups, and an indexed access need never reach DRAM.

### What would make a large change plausible?

Use a single representation through the whole comparison and the application that requested it. Test the following mechanism on the first visit to each pair of signatures.

1. Within a fresh check, decode explicit [Pi domains and results](../../src/check/environment/kernel/infer.rs) into operations on the original argument slots. Keep the caller's environment and universe instance. Stop at a binder whose shape depends on reduction. Charge any preparation and allow no unchecked signature to justify a premise.
2. Compare the producer's result with the consumer's domain before instantiating both as graph nodes. For example, given an independently typed `Eq.refl A x` and expected `Eq B a b` at matching universe levels, compare `A` with `B`, then `x` with `a` and `x` with `b`. Retain the checks on `A` and `x`. On a stuck comparison the ordinary conversion rules must still be able to use the original operands.
3. Pass operands on through nested comparisons. A value that becomes shared or escapes needs an identity and a valid owner. Update each suspended computation at most once. A reference kept by a memo table, equality witness, closure, or older value must remain valid even if this trace never reads its payload again.

[MM0's verifier](https://github.com/digama0/mm0/blob/master/mm0-c/verifier.c#L2164-L2249) supplies an example of matching a substitution against a target with a stack. [LFSC](https://homepage.divms.uiowa.edu/~ajreynol/smt09.pdf#page=7) uses argument spines and compiled side conditions. [Grégoire and Leroy](https://xavierleroy.org/publi/strong-reduction.pdf#page=4) describe comparing after weak reduction. These are mechanisms to test. Kefir must also handle dependent arguments, proof irrelevance, universes, local identity, declaration visibility and all resource limits.

Measure the number of graph publications and lookups eliminated **on first visits**, the cost of guards and fallbacks, and the cost of reconstructing shared values. Test rejected operands, mismatched universe instances and shifted locals. Include the [delay to Mathlib](PERFORMANCE-DISCOVERY.md#could-the-change-reach-a-minute) in the full evaluation. An improvement to the lifetime of the payload alone leaves open how often the checker still needs to probe a table or traverse a binding chain.

## How much of the kernel must a replacement handle?

**Keep fallback inside a declaration.** Suppose a fast evaluator can handle the existing requests except for native natural arithmetic. If it needs every call in a job to fit, it reaches **74.44 ± 0.12%** of worker CPU. Let it handle complete argument checks, inference misses and comparisons within other jobs and that rises to **91.24 ± 0.05%**. Omitting proof and eta queries too drops the latter to **67.67 ± 0.48%**. These are observed calls on the old evaluator. A different algorithm may avoid requesting some of them.

### Where would the fast path end?

In two fresh complete checks of the evaluator at `4f2e65b`, mark a call when it requests one of five services. Each bit describes a request even if the operation returns a cached answer or makes no progress.

| Bit | Service | Mark in the current evaluator |
| ---: | --- | --- |
| 1 | Beta reduction | A lambda in either [application loop](../../src/check/environment/kernel/eval.rs) |
| 2 | Delta reduction | [Unfold a value](../../src/check/environment/kernel/defeq/delta.rs) |
| 4 | Elimination | [Recursor or quotient reduction](../../src/check/environment/kernel/reduce.rs), projection, field lookup or projection typing |
| 8 | Proof and eta queries | `is_proof`, the [`arg_is_proof` wrapper](../../src/check/environment/kernel/defeq/arguments.rs), function eta or [structure eta](../../src/check/environment/kernel/defeq/eta.rs) |
| 16 | Native natural arithmetic | Recognized unary successor or binary operation or predicate before the lazy admission guard |

These hooks capture particular calls. For example, they do not classify every use of literals or implicit use of a previously checked result. An empty mask still permits substantial evaluation. In particular, [argument proof classification can bypass the wrapper](#can-the-fast-evaluator-call-the-old-one-and-continue).

Use a stack of counters private to each proof worker. Enter a frame at each [Pi argument check or inference miss](../../src/check/environment/kernel/infer.rs) and [nontrivial comparison](../../src/check/environment/kernel/defeq.rs). On return, combine the child's service bits with the parent's using OR. Credit the frame's mask with its CPU ticks minus its immediate children's ticks. Keep separate totals for entire [worker jobs](../../src/check/environment/frozen.rs), including work outside those frames.

A subtree fits when all bits of its mask are supported. Every child of a fitting call also fits. Sum **exclusive** ticks for those masks to count the union once. To count the independent entries into that union, sum **calls minus direct children** over the same masks. This counts maximal fitting subtrees even when a non-fitting parent has many fitting children. The two runs agreed exactly on **728,721,835 calls** and **1,444,142 jobs**. [Per-mask counts](evidence/architecture-tree-counts.csv)

### Would five times faster be enough?

| Unit and supported services (mask) | Worker CPU, % ± 95% CI | Entries | Capacity at 5×, s | Same gaps at 5×, s | Longest lane at 5×, s |
| --- | ---: | ---: | ---: | ---: | ---: |
| Whole job, except native arithmetic (15) | 74.44 ± 0.12 | 1,339,920 | 62.33–63.53 | 76.33–79.83 | 61.22–66.75 |
| Subtree, no marked requests (0) | 44.03 ± 0.53 | 113,179,885 | 93.05–93.85 | 107.08–110.13 | 81.33–86.36 |
| Subtree, beta and delta (3) | 53.83 ± 0.12 | 81,922,638 | 83.24–84.05 | 97.26–100.33 | 76.38–81.42 |
| Subtree, beta, delta and elimination (7) | 67.67 ± 0.48 | 58,311,588 | 69.34–70.27 | 83.33–86.57 | 68.38–73.26 |
| Subtree, except elimination (27) | 59.83 ± 0.71 | 71,540,990 | 77.34–78.20 | 91.35–94.48 | 73.90–78.27 |
| Subtree, except proof and eta (23) | 71.85 ± 0.42 | 55,139,835 | 65.17–66.10 | 79.15–82.43 | 66.73–71.52 |
| Subtree, except native arithmetic (15) | 91.24 ± 0.05 | 12,123,735 | 46.09–46.80 | 60.06–63.13 | 54.45–58.81 |
| Subtree, all five (31) | 97.36 ± 0.17 | 5,671,105 | 40.40–40.67 | 54.38–56.97 | 52.22–56.12 |

Ranges include two sampling periods, two full [Proofiler recordings](PERFORMANCE-APPLICATIONS.md#count-each-instant-once) and both extreme assignments of measured fractions to workers within each export. They are sensitivity ranges. Capacity divides total CPU seconds by eight. The lane bound adds time to first dispatch to the longest remaining worker service on each team. The unchanged gaps column also charges the original idle CPU time. These constraints overlap. Check capacity, late teams and the longest lane together. Apply the unchanged gap estimate only when retaining the old idle time.

**Two of the 32 service combinations fit with 64 idle CPU-seconds.** Assume a uniform 5× speedup inside each supported subtree. Only masks 15 and 31 meet all three constraints in all eight scenarios, including the bound from teams that start late. Every other combination exceeds the capacity of eight fully busy CPUs. With the recorded gaps only mask 31 fits. This is a requirement on a replacement that takes over entire calls. A different algorithm that avoids making a request could change the result.

With mask 15 the 64 idle CPU-seconds add eight seconds to the capacity estimate, giving 54.09–54.80 s. Mathlib sets the longest lane in every scenario. Its slowest projection leaves **1.19 s** for extra work on that lane. Across all workers, the remaining CPU budget divided by 12,123,735 entries is **3.43–3.90 μs per entry**. Averages can hide an overloaded lane. With no transition cost this design needs a 3.99–4.57× speedup inside the covered calls, or 5.01–5.80× if the gaps stay unchanged.

### What should the next prototype do?

Keep one representation of a value through checking, inference and comparison. Carry the original substitution, head and ordered arguments into unfolding, elimination and proof or eta queries. Keep the existing native arithmetic helpers. Let a caller resume at its first unsupported operation with completed arguments intact. Restarting the whole declaration puts even perfect scheduling outside the minute in the first row.

Measure the cost of first visits, including maintaining the representation, resuming, sharing and reclaiming its storage. Count any work repeated after fallback. Preserve the [depth limit](PERFORMANCE-APPLICATIONS.md#can-a-different-reducer-save-enough), argument typing and laziness on expensive discarded arguments. Recalculate coverage if the new checker changes which calls happen. Compare observed service and Mathlib's first dispatch with the bounds before expanding the prototype.

### Reproduce the bounds

The [worker data](evidence/architecture-tree-workers.csv) use anonymous ordinals within each export and observation. Missing masks have zero ticks. For each worker sum `exclusive` or `job_ticks` over rows where `mask & ~allow == 0`, then divide by that worker's `total` once. Save one row per worker with columns `export,eligible`. Use one period at a time.

```sh
python3 proofiler.py budget recording/timeline.html --target 60 --factor 5 --worker-shares shares.csv
```

[Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/b97e56db1b116c2a28c0912dc7709835a5ab9b90#could-a-single-worker-still-miss-the-deadline) assigns the largest fractions to the longest workers and then to the shortest. Each team shares a start delay in this model. The two orders give the extrema for both total service and the team's maximum. Compare the slowest worker separately in each ordering. [All service combinations and deadlines](evidence/architecture-tree-pairings.csv) also include the factor required under a limit of 64 idle CPU-seconds. The model grants perfect knowledge of whether a subtree fits and charges nothing for entering, leaving or recovering. Retention and previous memo hits may depend on work outside the chosen calls.

Use timer periods of 1,367,029 and 2,270,023 ns of thread CPU time. The first recording included 15,424 ticks reported as overruns out of 881,269 and the second 12 out of 531,931. Assign overruns at delivery. Both reproduced the parent work and peak charges on all 278 reports. Intervals on measured fractions are 95% Student intervals over the two observations. They describe repeatability only. In [reversed local pairs](evidence/architecture-heads-local.csv) the observer increased Std CPU time 7.80% [7.24%, 8.37%]. The timed reducer and its control ran without these diagnostic counters.

## Can the fast evaluator call the old one and continue?

**Calling an old helper is much cheaper in the model than abandoning its caller.** Across 5,671,105 outer calls, only 108,314 (1.91%) reached the native arithmetic guards. Giving up on those calls loses more than a quarter of worker time. Keeping the existing arithmetic and resuming after it returns leaves **96.14 ± 0.01%** of worker time in the proposed evaluator. This measures where the current kernel spends its time. We have yet to make that work faster.

The [whole-subtree calculation](#how-much-of-the-kernel-must-a-replacement-handle) knows which services a call will request before entering it. An implementation would discover some of those requests deep inside the call. Compare three ways to handle that first request.

* **Restart** gives credit only to complete outer calls that need none of the excluded helpers. Count all other calls at their original cost. This is generous to restart because a failed attempt would also spend time before it fails.
* **Stop** also credits the part before the first such request. The existing checker finishes that call from there, retaining all earlier results.
* **Resume** calls the existing helper with the current state, charges everything it does at the old rate and resumes the faster caller when it returns. Count one round trip even if the helper immediately declines. A second helper inside the first stays at the old rate.

An outer call starts at the first argument check, inference miss or nontrivial comparison with none already active. Each worker keeps a set of active helper families. Count a round trip when that set goes from containing no excluded family to containing one. At each CPU tick, give credit for resumption if an outer call is active and the set includes no excluded family. To estimate where a failed attempt would stop, record the first request for each family in the outer call. This also counts short calls with no CPU tick.

| Existing helpers | Calls that need them | CPU in complete calls that avoid them | CPU before the first request in other calls | CPU available with resumption |
| --- | ---: | ---: | ---: | ---: |
| Native arithmetic | 108,314 | 73.13 ± 0.25% | 5.98 ± 0.11% | 96.14 ± 0.01% |
| Selected proof and eta queries | 785,273 | 22.26 ± 0.05% | 12.93 ± 0.61% | 94.94 ± 0.23% |
| Both of the above | 830,827 | 16.74 ± 0.28% | 13.32 ± 0.49% | 93.86 ± 0.20% |
| Elimination | 1,151,382 | 12.36 ± 0.29% | 12.19 ± 0.42% | 84.74 ± 0.13% |
| All three | 1,276,727 | 9.74 ± 0.21% | 11.13 ± 0.35% | 82.76 ± 0.26% |

Percentages use all worker CPU as the denominator. Add the first two CPU columns for **stop**. For arithmetic alone, the corresponding capacity estimates at 5× are **63.70–64.87 s** for restart, **57.74–58.90 s** for stop and **41.55–41.91 s** for resume, assuming eight fully occupied CPUs. With stop the longest worker including launch delay still takes 59.08–64.32 s.

The proof hooks here cover `is_proof`, `arg_is_proof`, `eta` and `struct_eta`. The second is a wrapper already called under structure eta. The two [direct calls from `same_args`](../../src/check/environment/kernel/defeq/arguments.rs) to `arg_is_proof_with_type` and standalone calls to `prop_status` remain eligible unless enclosed by another excluded operation. Native arithmetic starts **after** recognizing a successor, operation or predicate. These distinctions affect how much functionality needs a fast implementation.

### How much can it cost to return?

| Existing helpers | Round trips | Longest worker including dispatch at 5× | Required speedup with 64 idle CPU-s | Extra time per round trip at 5× |
| --- | ---: | ---: | ---: | ---: |
| Native arithmetic | 1,666,445 | 52.61–56.75 s | 3.50–4.01× | 29.99–48.49 μs |
| Selected proof and eta queries | 22,801,384 | 53.64–57.62 s | 3.62–4.22× | 1.98–3.13 μs |
| Both of the above | 24,445,146 | 54.00–58.15 s | 3.72–4.37× | 1.68–2.57 μs |
| Elimination | 46,103,295 | 59.60–63.51 s | 5.19–7.20× | Already misses |
| All three | 66,788,742 | 60.85–64.70 s | 5.76–8.62× | Already misses |

The last column assumes one common incremental cost and requires every assignment within each team to fit. Ranges are sensitivities across captures and sampling periods. For the other modeled columns include both extreme assignments. Passing the bounds does not guarantee a feasible schedule.

The rate calculation uses [two recordings](PERFORMANCE-APPLICATIONS.md#count-each-instant-once), both possible extremes for worker matching and the [same helper entry points](#where-would-the-fast-path-end). The excluded families are elimination (1), proof and eta queries (2) and native natural arithmetic (4). For each row in the [worker observations](evidence/architecture-helpers-workers.csv) divide `ok`, `ok + prefix` or `fast` by `ticks` for restart, stop or resume. Use one period and one exclusion set with Proofiler's [worker shares](#reproduce-the-bounds). [All projections](evidence/architecture-helpers-replay.csv) assume a 5× improvement in the credited work, apart from the column that solves for the speedup required.

Reserve 64 idle CPU-seconds. For total capacity, divide the remaining CPU-seconds by the number of round trips. Do the same for each late group of teams with their own start time and counts. For each team, try the longest recorded worker with each measured pair of eligible fraction and return count. Divide its remaining seconds by that count. Take the smallest of all the allowances. The ranking of individual workers can change when adding a cost per return. Keep each measured fraction together with its own count.

To reproduce the last column, add a `calls` column equal to `cross` beside each eligible fraction for resume. Use the smallest [Proofiler allowance](https://github.com/SaveTheRbtz/kefir-proofiler/tree/77aa29763faad1215dd3836374a25069f62d1530#how-much-overhead-fits-on-each-call). For the combination of arithmetic and selected proof queries, enumeration of all 40,320 assignments on each team confirmed the worst total service and slowest individual worker at the limit on the second recording at the first period.

```sh
python3 proofiler.py budget recording/timeline.html --target 60 --factor 5 --worker-calls calls.csv --idle-cpu 64
```

### Where does elimination spend the time?

In [two recordings](evidence/architecture-helpers-stacks.csv), assign each worker sample to the nearest visible call among `proj`, `proj_type`, `ctor_field`, `iota`, `iota_args` and `quot_reduce`. Proofiler's [account command](PERFORMANCE-APPLICATIONS.md#count-each-instant-once) attributed **118.89 ± 17.08 CPU-s** to these regions. Add `whnf`, `whnf_core`, `force`, `eval`, `apply_many`, `defeq`, `defeq_inner`, `infer`, `infer_miss` and `check_applied_argument` to the choices. That leaves **12.99 ± 0.69 CPU-s** with the six functions. Match exact method names after `::Kernel>::` including their closures. Short stacks may hide callers. Test whether existing [projection](../../src/check/environment/kernel/eval.rs) and [recursor](../../src/check/environment/kernel/reduce.rs) code could call back into the new evaluator just to normalize the operand.

**Checks and uncertainty.** Two complete fresh runs at the [same two timer periods](#reproduce-the-bounds) agreed on 278 reports, both charges and each team's multiset of worker counts. The first recorded 14,690 overruns among 855,912 ticks, the second 12 among 510,173. Assign overruns at delivery. A synthetic clock on 1,024 nested calls including repeated entry and same-tick calls agreed with an independent stack walk. The [four Std counter pairs](evidence/architecture-helpers-local.csv) attributed +1.843% [+1.840%, +1.847%] user instructions and +4.01% [−0.10%, +8.28%] CPU time to the observer. All measured intervals use 95% Student intervals, paired on log ratios for costs. They omit systematic effects of observation. The two direct Std pairs had much wider CPU intervals [−59.47%, +210.67%].

## Can the elimination rules keep their current implementation?

**Start by keeping the rules and changing who normalizes their operands.** Calling back into the proposed fast evaluator from projections and recursors would expose 91.34 ± 0.03% of worker CPU to it when it also handles direct proof classification. That still leaves another constraint. With two large exports in flight, the best possible packing of their individual times at 5× needs **61.73–63.55 seconds**. This assumes the same delays to first dispatch as the recordings and no overhead for switching.

Take over the [outer calls above](#can-the-fast-evaluator-call-the-old-one-and-continue) and return to the existing elimination, proof, eta and native arithmetic code when needed. Allow that code to call the new evaluator to obtain weak head normal form in just two places.

* In [`proj`](../../src/check/environment/kernel/eval.rs), reduce the term whose field is needed. Keep the constructor, field, projection and budget checks in the existing implementation.
* In [`iota_args`](../../src/check/environment/kernel/reduce.rs), reduce the recursor's major premise. The same rule chooses the constructor branch and applies its arguments.

Include the second normalization after expanding a string at each site. Never switch during an excluded proof, eta or native arithmetic operation. When the callback returns, restore the caller even on failure. If a callback reaches another excluded helper, count another round trip. Each table entry uses one current call tree, with no simultaneous credit to the caller and callee.

### How much of the evaluator has to change?

Compare two boundaries. **Wrapper** (`bridge` in the data) uses the four previously marked proof and eta functions. **Classifier** (`proof`) also leaves [the direct argument classifier](../../src/check/environment/kernel/defeq/arguments.rs) and [proposition tests](../../src/check/environment/kernel/infer.rs) on the old path, including cache checks and every nested request. **All elimination** is a separate comparison where the new evaluator handles the elimination rules directly.

| Proof boundary | Callback | Eligible worker CPU | Trips into old code | Trips back into new code | Required speedup | Extra ns per round trip at 5× |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Wrapper | None | 82.57 ± 0.15% | 66,788,742 | 0 | 5.83–8.77× | Miss |
| Wrapper | Projection | 90.12 ± 0.14% | 78,803,750 | 23,527,108 | 4.16–5.02× | Mixed |
| Wrapper | Recursor | 83.78 ± 0.02% | 71,371,143 | 5,737,292 | 5.52–8.13× | Miss |
| Wrapper | Both | 91.34 ± 0.03% | 83,386,151 | 29,264,400 | 4.02–4.76× | 97.1–378.6 |
| Wrapper | All elimination | 93.96 ± 0.05% | 24,445,146 | 0 | 3.71–4.34× | 1702.2–2589.9 |
| Classifier | None | 78.09 ± 0.21% | 167,082,481 | 0 | 8.05–19.11× | Miss |
| Classifier | Projection | 85.59 ± 0.24% | 179,097,476 | 23,525,435 | 4.99–6.55× | Miss |
| Classifier | Recursor | 79.26 ± 0.46% | 171,664,882 | 5,737,292 | 7.39–16.35× | Miss |
| Classifier | Both | 86.77 ± 0.49% | 183,679,877 | 29,262,727 | 4.77–6.19× | Mixed |
| Classifier | All elimination | 89.36 ± 0.61% | 125,368,581 | 0 | 4.31–5.43× | Mixed |

The CPU column is the eligible fraction with a 95% Student interval over two sample periods. This first table lets all files start together. The ranges for required speed assume free transitions and 64 idle CPU-seconds. They cover both pairings of workers, both captures and both periods. The last column prices a uniform extra cost per round trip at 5× for every assignment within a team. "Miss" means that all four replays miss for some assignment even without overhead. "Mixed" means only some replays have that problem.

### What would have to happen on the machine?

[Replay the schedule](evidence/architecture-callback-schedule.csv) with the least favorable pairing within each team. Subtract projected CPU demand from 480 CPU-seconds. Subtract Mathlib's longest remaining worker service from 60 seconds. The latest start is relative to the **start of the suite**. Count any wait to run after that point against the same deadline. The cost sensitivity uses [38.41 ns](PERFORMANCE-SIMD.md) as a scale from an earlier queue experiment. It is a hypothetical charge here. Keep the measured fraction and call count together on each worker.

| Proof boundary, both callbacks | Eligible work speedup | CPU-s needed | CPU-s available for gaps | First Mathlib worker by |
| --- | ---: | ---: | ---: | ---: |
| Wrapper | 4× | 417.28–418.90 | 61.10–62.72 | 38.02–38.06 s |
| Wrapper | 5× | 371.84–373.44 | 106.56–108.16 | 41.16–41.20 s |
| Wrapper, 38.41 ns extra | 5× | 376.17–377.76 | 102.24–103.83 | 40.92–40.95 s |
| Classifier | 4× | 451.21–453.30 | 26.70–28.79 | 35.28–35.46 s |
| Classifier | 5× | 408.04–410.14 | 69.86–71.96 | 38.24–38.42 s |
| Classifier, 38.41 ns extra | 5× | 416.22–418.31 | 61.69–63.78 | 37.79–37.85 s |

The observed first dispatch on Mathlib came 37.24 and 40.54 s after starting its process. At the classifier boundary, even eliminating every gap after the first worker starts would leave too much lost time for a 4× design. Before **any** team started, [Proofiler's initial window](evidence/architecture-callback-gaps.csv) had already lost 40.62 and 41.09 CPU-seconds. Of these, 39.34 and 40.28 had no ready checker thread to fill them. The [earlier queue experiment](PERFORMANCE-TIMELINE.md#find-the-gap-before-choosing-a-queue) also shows why filling an early gap can increase later contention.

### Can two file slots carry this work?

The [default runner](arena.py) assigns [eleven inputs of at least 8 MiB](evidence/architecture-callback-files.csv) to two foreground slots. A slot stays occupied through the check. The worker model lets every input start at time zero. Test the extra constraint separately.

For each file, add its delay to the first worker to the longest remaining service of any of its workers. Give every worker a free CPU whenever it needs one. Ignore all other costs after launch. Assign these eleven durations to slots to minimize the latest finish. [The two-slot calculation](evidence/architecture-callback-slots.csv) tries all 1,024 partitions after fixing one file's slot. For three slots, assign the longest files first, branch on each distinct slot load and stop exploring an assignment once it cannot beat the best complete one. Allow any file order, so a queue that must serve the largest first could take longer.

| Proof boundary | Callback | Two slots at 5×, s | Three slots at 5×, s | Speedup needed with two slots | Launch speedup needed at 5× |
| --- | --- | ---: | ---: | ---: | ---: |
| Wrapper | Projection | 62.25–64.70 | 55.81–60.05 | 6.01–8.20× | 1.06–1.12× |
| Wrapper | Both | 61.73–63.55 | 55.34–59.36 | 5.73–7.09× | 1.04–1.09× |
| Wrapper | All elimination | 60.24–62.07 | 53.97–58.04 | 5.09–6.01× | 1.01–1.05× |
| Classifier | Projection | 64.56–67.04 | 58.80–62.77 | 8.57–12.74× | 1.11–1.19× |
| Classifier | Both | 64.18–65.87 | 58.31–62.27 | 7.96–10.08× | 1.10–1.15× |
| Classifier | All elimination | 62.99–64.47 | 56.90–60.97 | 6.61–7.96× | 1.07–1.11× |

The last two columns change one quantity at a time until the best two-slot partition fits. First keep the measured delays and speed up eligible worker time. Then fix the worker improvement at 5× and divide all delays to first dispatch by a common factor. Keep these bounds separate from total CPU, idle time and memory. They assume unchanged demand elsewhere. Reordering or overlapping large exports can change both their delays and their peak memory.

**How much work must disappear?** With both callbacks and the wrapper boundary, a two-slot design needs 5.73–7.09× faster eligible work if launch delays stay fixed. If the retained operations get twice as fast, the algorithm must eliminate 65.1–71.8% of eligible CPU work as well. This assumes the same savings on each worker and zero new overhead. The fraction is one minus two divided by the required factor. At 5×, shortening the first-dispatch delays by 4.1–8.1% instead would satisfy the file constraint alone.

**Test two coupled changes.** Use one worker-local value across argument checking, substitution, normalization and conversion. Keep the common proof classification lookup on that path. Pass the same value ID through the old projection and recursor code and resume directly on a normalization request. Keep the typing, visibility, resource and depth checks. In the runner, test whether a third reader can use the initial gap and release a ready proof team sooner without delaying Mathlib or raising peak memory. Also measure time to first dispatch in isolation. Moving only ready proof jobs between cores cannot fill the initial window. Check the combination on fresh inputs before drawing a speed conclusion.

### Check the measurements

Use the [observations](evidence/architecture-callback-workers.csv) for one scope, period and callback policy. Feed [Proofiler](https://github.com/SaveTheRbtz/kefir-proofiler/tree/77aa29763faad1215dd3836374a25069f62d1530#how-much-overhead-fits-on-each-call) one row per worker with `eligible = fast / ticks` and `calls = helpers + callbacks`. Both directions include the matching return. [Per-worker limits](evidence/architecture-callback-replay.csv) also show sensitivity to assigning every overrun to eligible or ineligible work on its original worker.

The [service table](evidence/architecture-callback-service.csv) supplies the inputs from both recordings in microseconds. Use the earliest `first_us` for the team delay. Each `Worker` row gives the recorded CPU time for one thread lifetime. The `Other` row gives the total non-worker CPU time and the whole capture's unused CPU time, summed over all eight logical CPUs. The worker IDs in these recordings have no correspondence with the observer ordinals. Replaying these inputs reproduced the full recordings' time and cost bounds for the [24,445,146-call example](#how-much-can-it-cost-to-return).

All four fresh Arena checks agreed on every outcome and resource charge and on 5,671,105 outer calls. Per-worker counts agreed across both timer periods within each scope. The no-callback and all-elimination totals for the wrapper scope matched the earlier observer independently. A deterministic clock on 1,080 synthetic roots matched all five policies including nested callbacks. In the [four balanced Std pairs per scope](evidence/architecture-callback-local.csv) the wrapper observer added 1.670% [1.667%, 1.673%] user instructions. The classifier observer added 2.257% [2.255%, 2.258%]. Their CPU changes were +4.92% [−0.71%, +10.87%] and +3.38% [0.93%, 5.89%]. The paired intervals are 95% Student intervals on log ratios.

Overruns accounted for 14,162 of 850,434 and 20 of 509,918 ticks in the wrapper observations and 14,576 of 856,029 and 9 of 512,251 in the classifier observations. Credit them at delivery. In the shorter-period wrapper run, charging all overruns to the old path pushes the slowest Mathlib worker to 60.14 s in one replay with both callbacks. The small confidence interval for mean coverage does not include this systematic effect.
