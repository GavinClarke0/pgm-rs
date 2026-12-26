# Single-threaded PGM comparison

## Run the benchmarks

Both suites use Criterion. The library has no runtime dependencies. From the repository root, run a full suite or pass a filter to select cases.

```sh
cargo bench --bench index
cargo bench --bench index -- 'clustered/compact/eps8/route4/'
cargo bench --manifest-path compare/Cargo.toml --bench libraries
./compare/run.sh
./compare/run.sh 'near/clustered/eps8/lower_bound/'
./compare/run.sh --spread
./compare/run.sh --sweep --test
```

The first two commands benchmark pgm-rs alone. The third compares Rust libraries. The Linux wrapper adds C++ and needs Bash, g++, curl, sha256sum and taskset. It verifies two pinned headers, builds both languages for the native CPU with OpenMP disabled, and runs one benchmark process on the first allowed CPU. Set `CPU` to choose another.

- `--spread` changes the miss distribution. `--sweep` tests [27 epsilon settings](sweep.md). Combine them if needed. Other arguments go to Criterion. Use `--test` to check cases once, `--noplot` to skip plots or `--save-baseline NAME` and later `--baseline NAME` to compare runs.
- Criterion writes estimates under `target/criterion` or `compare/target/criterion`. Open `report/index.html` there for plots. Set `PGM_STATS=1` to print index sizes and validation details to stderr.
- Lookup times cover batches of 16,384 queries in the internal suite and 131,072 in the comparison. Throughput counts individual queries. Build times cover one complete index, with preparation, cloning for ownership-taking APIs and destruction excluded.

## Exact lower bound

Single Criterion run on CPU 10 of an AMD EPYC 7402P with rustc 1.99.0 and g++ 15.2. Cells show **median ns per query** from Criterion’s `new/estimates.json` divided by the batch size. Each case used 20 samples, a 200 ms warm-up and a one-second measurement target. The slice baseline runs once per dataset. Dashes exclude incorrect results.

| Keys | ε | Compact | C++ std | C++ partition | pgm-extra | learned_index_lab | Rust slice |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Uniform | 8 | 15.3 | 32.9 | 16.1 | 19.6 | 28.3 | 75.4 |
| Uniform | 64 | 15.4 | 55.8 | 30.9 | 19.6 | 42.1 | 75.4 |
| Clustered | 8 | 56.3 | 83.8 | 49.1 | 104.1 | 97.5 | 75.5 |
| Clustered | 64 | 73.7 | 102.6 | 60.0 | — | 122.9 | 75.5 |
| Random gaps | 8 | 48.7 | 77.8 | 45.1 | — | 92.1 | 75.6 |
| Random gaps | 64 | 49.5 | 79.9 | 47.6 | 88.5 | 82.3 | 75.6 |

## Protocol

- Rust generates one million sorted, distinct, even `u64` keys per dataset. Uniform keys have stride 10. Clustered keys have even gaps from 2 to 16 and occasional gaps of 100,000. Random gaps are even values from 2 to 65,536. Xorshift64 uses seed 42 for keys and 991 for probes.
- The default profile alternates hits with misses one above a sampled key. The spread profile keeps the same hits and draws odd values across the key span. C++ borrows the same inputs and expected ranks via [one call per batch](benches/support/cpp.rs).
- The runner checks exact ranks against a full-slice partition point and independently checks any exposed prediction windows. A valid window contains the first match or allows insertion at the expected rank, including at the exclusive end for a miss. Failed operations are excluded from timing. The unaligned archive opens outside the lookup timer.
- Routing error is 4. At a given ε, windows hold up to 2ε + 1 keys in pgm-rs and 2ε + 2 keys in C++ and pgm-extra. Routing depths also vary.
- [C++ PGM-index](https://github.com/gvinciguerra/PGM-index/tree/c6fcf3d34e55eb0061b01e2f49dfcbdb711f1407) uses one index and prediction with two [final searches](reference.cpp), `std::lower_bound` and a binary partition loop. [pgm-extra 1.3.0](https://crates.io/crates/pgm-extra/1.3.0) uses `Static::lower_bound`. [learned_index_lab 0.4.2](https://crates.io/crates/learned_index_lab/0.4.2) uses `MultilevelPgmIndex::lower_bound` and has no separate range timing here.

## Historical measurements

[Download the historical snapshot](https://github.com/GavinClarke0/pgm-rs/archive/02a751dc5a9c547044c58a26f40144f84d17d8cd.zip) for both raw CSVs and the original reports.

The remaining tables, [results.csv](https://github.com/GavinClarke0/pgm-rs/blob/02a751dc5a9c547044c58a26f40144f84d17d8cd/compare/results.csv) and [sweep.csv](https://github.com/GavinClarke0/pgm-rs/blob/02a751dc5a9c547044c58a26f40144f84d17d8cd/compare/sweep.csv) predate Criterion. They used revision `e277eab` and three runs of the former five-batch timer. The old `pgm-rs-exact` label means `ModelMode::Integer`. The benchmark harness and compiler output affect absolute times, so compare implementations within the same run.

On one million sorted `u64` keys, the updated Compact lookup took **18–44% less time** than [the previous implementation](https://github.com/GavinClarke0/pgm-rs/commit/a0af58c821d84d873242f6030be2b1f66c170e12) on the default queries at ε = 8 and 64. It was faster than the two other Rust indexes in all valid comparisons at these two settings. Against optimized C++, Compact was faster on uniform keys, close on random gaps and slower on clustered keys.

### Earlier exact lookups

Median **ns per query**, including prediction and final search. Lower is better. Both C++ columns use the same upstream index. “C++ std” finishes with `std::lower_bound`. “C++ partition” uses a binary partition loop with the same halving strategy as Rust’s `slice::partition_point`. Changing this step alone cuts the C++ time for clustered keys at ε = 8 from 84.4 to 49.8 ns.

| Keys | ε | Compact before | Compact | Compact view | C++ std | C++ partition | pgm-extra | learned_index_lab | Rust slice |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Uniform | 8 | 15.3 | 12.5 | 12.4 | 33.5 | 16.8 | 20.1 | 26.7 | 72.7 |
| Uniform | 64 | 15.2 | 12.5 | 12.4 | 58.9 | 32.5 | 20.0 | 41.4 | 72.7 |
| Clustered | 8 | 69.5 | 53.5 | 54.2 | 84.4 | 49.8 | 104.4 | 95.4 | 72.3 |
| Clustered | 64 | 105.3 | 71.3 | 70.5 | 106.2 | 61.1 | — | 121.8 | 72.3 |
| Random gaps | 8 | 65.4 | 46.2 | 46.2 | 79.3 | 46.1 | — | 88.4 | 72.4 |
| Random gaps | 64 | 84.7 | 47.4 | 47.9 | 81.8 | 48.6 | 87.6 | 81.1 | 72.4 |

Compact keeps comparisons at 64 bits for keys up to eight bytes wide. When compiled with AVX2, multi-segment lookup probes three quartiles together until at most 32 keys remain, then counts keys below the target. A 129-key window at ε = 64 needs one round of probes. Other targets and `u128` keys use binary search. Small indexes can skip routing. These changes leave the PGMR v0 bytes unchanged.

With the default x86-64 release target, Compact used **8–22% less time** than the previous version across the same six cases. At ε = 8 it took 12.3 ns on uniform keys, 60.9 ns on clustered keys and 55.0 ns on random gaps. The `near-generic` rows in [results.csv](https://github.com/GavinClarke0/pgm-rs/blob/02a751dc5a9c547044c58a26f40144f84d17d8cd/compare/results.csv) use the Rust runner built with `cargo build --release --locked` in `compare/` with `RUSTFLAGS` unset.

The largest remaining gap is clustered data at ε = 64. Compact’s prediction alone took 47.0 ns versus 40.8 ns for C++ and 44.9 ns for the previous Compact implementation. Routing on larger levels is worth profiling next. At ε = 8, Compact’s prediction took 33.6 ns versus 43.3 ns for C++, yet C++ finished the full lookup faster. The two timings come from separate loops and cannot be subtracted to isolate refinement.

Allowing each implementation to tune ε changes the comparison. In the [27-value sweep](sweep.md), C++ partition had the lowest median on all three datasets. On random gaps it reached 38.3 ns at ε = 24, while Compact reached 46.5 ns at ε = 8. See [results.csv](https://github.com/GavinClarke0/pgm-rs/blob/02a751dc5a9c547044c58a26f40144f84d17d8cd/compare/results.csv) for the fixed-ε runs, sizes and errors. Differences of a few nanoseconds can vary between runs.

### Miss distribution

The default profile alternates hits with a miss one above a sampled key. The `--spread` profile keeps the same hits and draws misses uniformly from odd values across the key span. This puts more probes in the gaps between clusters.

| Keys | ε | Compact | C++ partition | pgm-extra | learned_index_lab | Rust slice |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Uniform | 8 | 17.1 | 16.9 | 20.2 | 26.7 | 73.1 |
| Uniform | 64 | 17.0 | 31.9 | 20.2 | 38.3 | 73.1 |
| Clustered | 8 | 53.6 | 49.2 | — | 146.8 | 71.9 |
| Clustered | 64 | 70.7 | 60.7 | — | 132.3 | 71.9 |
| Random gaps | 8 | 46.4 | 46.2 | — | 87.7 | 72.4 |
| Random gaps | 64 | 48.2 | 48.6 | 87.9 | 80.0 | 72.4 |

Dashes exclude incorrect results. Per 131,072 queries, pgm-extra returned 294 wrong ranks on clustered keys at ε = 64 in the default profile. With spread misses it returned 54,158 at ε = 8 and 7,951 at ε = 64. Random gaps at ε = 8 had 9 wrong ranks under both profiles. All other implementations matched the full-slice oracle on both profiles.

### Construction and space

Clustered keys at ε = 8, default queries. Construction excludes input preparation, cloning for ownership-taking APIs, and destruction. The view borrows an archive starting at an odd address and opens it once outside the query timer. All variants use native key slices.

| Implementation | Build (ms) | Prediction (ns) | Reported index bytes |
| --- | ---: | ---: | ---: |
| Compact | 4.06 | 33.59 | 242,242 |
| Compact unaligned view | — | 34.02 | 242,242 |
| Balanced | 3.82 | 37.32 | 302,794 |
| Integer | 7.87 | 48.28 | 363,778 |
| C++ PGM | 42.33 | 43.34 | 234,816 |
| pgm-extra | 6.02 | 73.56 | 363,872 |
| learned_index_lab | 4.28 | — | 363,768 |
| Compact without checksum | 4.03 | 34.70 | 242,238 |

Compact used about 33% fewer reported bytes than either Rust competitor and about 3% more than C++ here. Accounting differs. pgm-rs reports the whole archive, C++ reports segments and level offsets, pgm-extra includes the object and allocated capacities, and learned_index_lab reports used segment storage. All exclude source keys.

### Archive validation

On the clustered workload at ε = 8, PGMR v0 reduced the default Compact header from 38 to 34 bytes. The following comparison uses the same million keys, the same segment bytes and an archive starting at an odd address.

| Archive | Index bytes | Build (ms) | Checked open (µs) |
| --- | ---: | ---: | ---: |
| FNV-1a baseline | 242,246 | 5.02 | 319.3 |
| PGMR v0 with hardware CRC32C | 242,242 | 4.87 | 54.8 |

These are medians of three runs on CPU 10 of an AMD EPYC 7402P using rustc 1.99.0 at `-O` with default target features. Each run measured 11 batches of 100 checked opens or four builds after warm-up. Checked opening verifies both checksum and record structure. The checksum adds no work to lookups after opening.
