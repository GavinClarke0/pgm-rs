# pgm-rs

A dependency-free PGM index for sorted numeric keys. Predict a candidate range or find the first matching key. Requires Rust 1.88+.

## Build and search

```rust
use pgm_rs::PgmIndex;

let keys = [2u64, 4, 4, 9, 25];
let index = PgmIndex::builder().epsilon(2).build(&keys).unwrap();
let reader = index.bind(&keys).unwrap();

assert_eq!(reader.find(4), Some(1));  // First match
assert_eq!(reader.find(5), None);
assert_eq!(reader.lower_bound(5), 3); // Insertion position
assert!(keys[index.search(9)].contains(&9));
```

Use `u32`, `u64`, `u128`, `f32`, or `f64`. Sort floats with `total_cmp`. Empty inputs and duplicates are supported.

`search` returns a half-open candidate range using only the index. For exact lookups, bind the original sorted keys. Binding checks the length once. Rebuild the index if the keys change.

## Zero-copy archives

The builder writes [PGMR v0](https://github.com/GavinClarke0/pgm-rs/blob/main/FORMAT.md) bytes directly. Save `index.as_bytes()` and the keys separately. Both can be read from unaligned byte slices without allocating.

```rust
use pgm_rs::{ArchivedPgmIndex, PgmIndex};

let keys = [3u64, 8, 8, 25].map(u64::to_le_bytes);
let bytes = keys.as_flattened();
let index = PgmIndex::<u64>::builder()
    .build_from_le_bytes(bytes)
    .unwrap();

let view = ArchivedPgmIndex::<u64>::open(index.as_ref()).unwrap();
let reader = view.bind_le_bytes(bytes).unwrap();
assert_eq!(reader.find(8), Some(1));
```

Open once and reuse the view. `open` checks the archive and optional CRC32C. Use `open_trusted` only for previously verified bytes.

`ArchivedPgmIndex::try_from(&[u8])` borrows the archive. `PgmIndex::try_from(Vec<u8>)` takes ownership without copying, while `PgmIndex::try_from(&[u8])` makes an owned copy.

## Tuning

| Builder setting | Default | Effect |
| --- | --- | --- |
| `epsilon(n)` | `8` | Limits the range to `2n + 1` keys. Larger values usually shrink the index. |
| `routing_epsilon(Some(n))` | `Some(4)` | Controls the routing error in segments. `None` disables routing. |
| `mode(m)` | `Compact` | Stores slopes as `f32`, `f64` (`Balanced`), or a ratio (`Integer`). |
| `checksum(enabled)` | `true` | Adds a four-byte CRC32C for corruption detection. |

## Benchmarks

[Single-threaded Criterion results](https://github.com/GavinClarke0/pgm-rs/blob/main/compare/README.md#exact-lower-bound) compare `lower_bound` latency for pgm-rs (Compact), `pgm-extra`, `learned_index_lab`, C++ PGM-index and Rust’s `slice::partition_point` on one million `u64` keys.

Run `cargo bench --bench index` for the [pgm-rs suite](https://github.com/GavinClarke0/pgm-rs/blob/main/benches/index.rs). On Linux, use `./compare/run.sh` for the [Rust and C++ comparison](https://github.com/GavinClarke0/pgm-rs/blob/main/compare/README.md#run-the-benchmarks) or add `--sweep` to test 27 epsilon values.

## License

Licensed under MIT or Apache-2.0 at your option.
