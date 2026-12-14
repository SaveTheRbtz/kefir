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
