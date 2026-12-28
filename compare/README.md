# Single-threaded pgm-rs benchmarks

## Run the benchmarks

Both suites use Criterion. The library has no runtime dependencies. From the repository root, run a full suite or pass a filter to select cases.

```sh
cargo bench --bench index
cargo bench --bench index -- 'clustered/pgm-rs-compact/eps8/route4/'
cargo bench --manifest-path compare/Cargo.toml --bench libraries
./compare/run.sh
./compare/run.sh 'near/clustered/eps8/lower_bound/'
./compare/run.sh --spread
./compare/run.sh --sweep
```

The first two commands benchmark pgm-rs alone. The third compares Rust libraries. The Linux wrapper adds C++ and needs Bash, g++, curl, sha256sum and taskset. It verifies two pinned headers, builds both languages for the native CPU with OpenMP disabled, and runs one benchmark process on the first allowed CPU. Set `CPU` to choose another.

- `--spread` changes the miss distribution. `--sweep` tests 27 epsilon values from 0 to 1024 for pgm-rs. The other indexes start at 1. You can combine both flags.
- Other arguments go to Criterion. Use `--test` to check cases once, `--noplot` to skip plots or `--save-baseline NAME` and later `--baseline NAME` to compare runs.
- Criterion writes estimates under `target/criterion` or `compare/target/criterion`. Open `report/index.html` there for plots. Set `PGM_STATS=1` to print index sizes and validation details to stderr.
- Lookup times cover batches of 16,384 queries in the internal suite and 131,072 in the comparison. Throughput counts individual queries. Build times cover one complete index, with preparation, cloning for ownership-taking APIs and destruction excluded.

## Exact lower bound

Cells show **median ns per query**. pgm-rs uses its default Compact mode (`f32` slopes) with checksums enabled. The slice baseline runs once per dataset. Dashes exclude incorrect results.

This Criterion run used CPU 10 of an AMD EPYC 7402P with rustc 1.99.0 and g++ 15.2. Each case used 20 samples, a 200 ms warm-up and a one-second measurement target.

| Keys | ε | pgm-rs (Compact) | C++ std | C++ partition | pgm-extra | learned_index_lab | Rust slice |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Uniform | 8 | 15.3 | 32.9 | 16.1 | 19.6 | 28.3 | 75.4 |
| Uniform | 64 | 15.4 | 55.8 | 30.9 | 19.6 | 42.1 | 75.4 |
| Clustered | 8 | 56.3 | 83.8 | 49.1 | 104.1 | 97.5 | 75.5 |
| Clustered | 64 | 73.7 | 102.6 | 60.0 | — | 122.9 | 75.5 |
| Random gaps | 8 | 48.7 | 77.8 | 45.1 | — | 92.1 | 75.6 |
| Random gaps | 64 | 49.5 | 79.9 | 47.6 | 88.5 | 82.3 | 75.6 |

The [Criterion samples](lower_bound.json) are keyed by benchmark ID. To check a cell, divide each sample’s elapsed time (`times`, in ns) by its iteration count (`iters`) and 131,072 queries per iteration, then take the median.

## Protocol

- Rust generates one million sorted, distinct, even `u64` keys per dataset. Uniform keys have stride 10. Clustered keys have even gaps from 2 to 16 and occasional gaps of 100,000. Random gaps are even values from 2 to 65,536. Xorshift64 uses seed 42 for keys and 991 for probes.
- The default profile alternates hits with misses one above a sampled key. The spread profile keeps the same hits and draws odd values across the key span. C++ borrows the same inputs and expected ranks via [one call per batch](benches/support/cpp.rs).
- The runner checks exact ranks against a full-slice partition point and independently checks any exposed prediction windows. A valid window contains the first match or allows insertion at the expected rank, including at the exclusive end for a miss. Failed operations are excluded from timing. The unaligned archive opens outside the lookup timer.
- Routing error is 4. At a given ε, windows hold up to 2ε + 1 keys in pgm-rs and 2ε + 2 keys in C++ and pgm-extra. Routing depths also vary.
- [C++ PGM-index](https://github.com/gvinciguerra/PGM-index/tree/c6fcf3d34e55eb0061b01e2f49dfcbdb711f1407) uses one index and prediction with two [final searches](reference.cpp), `std::lower_bound` and a binary partition loop. [pgm-extra 1.3.0](https://crates.io/crates/pgm-extra/1.3.0) uses `Static::lower_bound`. [learned_index_lab 0.4.2](https://crates.io/crates/learned_index_lab/0.4.2) uses `MultilevelPgmIndex::lower_bound` and has no separate range timing here.
