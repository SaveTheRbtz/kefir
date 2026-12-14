# What would get Intel Arena under one minute?

**A candidate has to remove more than half the CPU work.** On the i5-10210U, all 278 fresh checks at `2c73254` took [146.22 ± 2.86 s and 1,074.11 ± 3.72 CPU-s](PERFORMANCE-PARALLEL.md#does-this-affect-the-full-intel-check). Four order-balanced direct pairs against `63502e2` do not resolve a change in wall time. Eight logical CPUs at full occupancy allow 480 CPU-s in a minute. At the observed occupancy the allowance is about 441 CPU-s. Reaching either target also requires getting the last large job started in time.

Use [Proofiler](README.md#proof-timelines) to find what can disappear together. Recheck the arithmetic on a complete capture whenever the algorithm, service rate or start times change. Large percentages from overlapping call paths cannot be added. The [phase experiment](PERFORMANCE-DISCOVERY.md#which-parts-need-to-get-faster-together) shows why making conversion free still misses the deadline.

## Can the same work just run faster?

In [three more complete checks](evidence/architecture-energy.csv), the same production image used almost the entire configured 15 W sustained package allowance. The machine was on AC with a 27.98 s averaging window. Keep the power settings fixed across the comparison.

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
