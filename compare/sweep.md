# Choosing a base epsilon

This saved sweep predates Criterion. For the million-key workloads in this [single-threaded comparison](README.md#protocol), try **ε = 6 on clustered keys** and **ε = 8 on random gaps**. Uniform keys fit in one segment at every setting. These are starting points for measuring your own keys and queries. The builder default remains 8.

![Compact lookup times and serialized sizes for ε from 0 through 16. Each point is the median of three runs on one million keys.](sweep.svg)

## Fastest measured exact lookup

Cells give median **nanoseconds per lower bound** with the winning ε in parentheses. Each implementation can use its own fastest setting. Both C++ rows use the same index but differ in the [final search](README.md#exact-lower-bound). Differences of a few nanoseconds can vary between runs.

| Implementation | Uniform | Clustered | Random gaps |
| --- | ---: | ---: | ---: |
| Compact | 12.1 (0) | 51.3 (6) | 46.5 (8) |
| Compact view | 12.0 (0) | 51.2 (6) | 46.6 (8) |
| Balanced | 12.3 (0) | 54.3 (6) | 48.5 (8) |
| Integer | 12.8 (0) | 56.1 (6) | 49.2 (14) |
| C++ std | 11.2 (1) | 73.5 (2) | 70.9 (2) |
| C++ partition | 10.5 (1) | 47.5 (3) | 38.3 (24) |
| pgm-extra | 19.9 (128) | 101.8 (3) | 73.5 (256) |
| learned_index_lab | 18.5 (1) | 90.8 (6) | 58.8 (15) |
| Rust slice | 72.7 | 72.6 | 72.9 |

Each run checked 131,072 queries per case against a full-slice lower bound before timing. Every pgm-rs mode, the unaligned Compact view, C++ PGM and learned_index_lab matched. The pgm-extra results disagreed on 18 clustered and 6 random-gap settings. Those cases have no lookup timing and are excluded from the minima. See [sweep.csv](https://github.com/GavinClarke0/pgm-rs/blob/02a751dc5a9c547044c58a26f40144f84d17d8cd/compare/sweep.csv) for individual runs, sizes and error counts.

## Compact mode

The table reports **exact lookup in ns**, **serialized index size in bytes** and **construction in ms**. Uniform PGMR v0 indexes used 50 bytes through ε = 128 and 52 bytes from ε = 256 as the error fields widened. They took about 3.5 ms to build.

| ε | Uniform ns | Clustered ns | Clustered bytes | Clustered ms | Random ns | Random bytes | Random ms |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | 12.1 | 107.6 | 5,038,850 | 15.39 | 88.8 | 5,286,578 | 15.79 |
| 1 | 12.4 | 78.4 | 857,938 | 5.50 | 69.9 | 861,522 | 5.51 |
| 2 | 12.4 | 69.1 | 421,154 | 4.49 | 59.7 | 321,682 | 4.26 |
| 3 | 12.4 | 65.2 | 311,058 | 4.24 | 58.9 | 165,986 | 3.88 |
| 4 | 12.4 | 57.9 | 271,794 | 4.13 | 51.9 | 102,194 | 3.73 |
| 5 | 12.4 | 53.8 | 256,578 | 4.10 | 55.1 | 67,602 | 3.64 |
| 6 | 12.4 | 51.3 | 249,394 | 4.08 | 47.4 | 48,642 | 3.60 |
| 7 | 12.4 | 53.6 | 245,330 | 4.07 | 47.8 | 37,202 | 3.57 |
| 8 | 12.4 | 54.0 | 242,242 | 4.06 | 46.5 | 28,818 | 3.56 |
| 9 | 12.4 | 58.1 | 239,490 | 4.06 | 47.5 | 23,122 | 3.54 |
| 10 | 12.4 | 60.7 | 237,250 | 4.06 | 49.8 | 19,154 | 3.53 |
| 11 | 12.4 | 66.1 | 234,786 | 4.05 | 50.0 | 15,794 | 3.52 |
| 12 | 12.4 | 66.1 | 232,002 | 4.04 | 48.1 | 13,090 | 3.51 |
| 13 | 12.4 | 68.5 | 229,202 | 4.04 | 49.9 | 11,554 | 3.51 |
| 14 | 12.4 | 67.9 | 226,082 | 4.03 | 47.5 | 10,002 | 3.50 |
| 15 | 12.4 | 69.2 | 222,626 | 4.02 | 49.8 | 8,754 | 3.50 |
| 16 | 12.5 | 66.7 | 218,898 | 4.01 | 55.5 | 7,714 | 3.50 |
| 24 | 12.5 | 69.2 | 187,778 | 3.95 | 56.5 | 3,570 | 3.49 |
| 31 | 12.4 | 71.0 | 159,378 | 3.88 | 57.5 | 2,130 | 3.49 |
| 32 | 12.4 | 71.2 | 155,906 | 3.87 | 57.9 | 2,050 | 3.49 |
| 48 | 12.4 | 72.3 | 104,162 | 3.74 | 49.0 | 978 | 3.48 |
| 63 | 12.4 | 80.1 | 72,482 | 3.66 | 55.9 | 546 | 3.48 |
| 64 | 12.4 | 71.2 | 70,530 | 3.66 | 47.8 | 546 | 3.48 |
| 128 | 12.4 | 82.6 | 21,074 | 3.54 | 59.0 | 194 | 3.48 |
| 256 | 12.4 | 92.8 | 5,700 | 3.51 | 51.7 | 52 | 3.48 |
| 512 | 12.4 | 92.7 | 1,540 | 3.48 | 59.9 | 52 | 3.47 |
| 1024 | 12.4 | 92.4 | 404 | 3.48 | 67.3 | 52 | 3.48 |

Smaller errors narrow the final search but require more segments for irregular data. At ε = 0, both irregular indexes exceeded 5 MB. On random gaps, increasing ε from 8 to 64 cuts the archive from 28,818 bytes to 546 bytes at almost the same lookup time. The index fits in one segment at ε = 256, where lookup checks the predicted position and its neighbor first.

Random gaps at ε = 24 are a useful case for further optimization. Compact took 56.5 ns for a full lookup versus 38.3 ns for C++ partition. Prediction alone took 29.5 and 23.5 ns respectively. Both routing and the final search over roughly 50 keys merit a closer look.

## Running the sweep with Criterion

Run `./compare/run.sh --sweep` from the repository root. The [comparison protocol](README.md#protocol) applies with routing error 4. The other libraries start at ε = 1. The sweep uses checksums for all pgm-rs builds and measures the unaligned view for Compact only. All lookups use native key slices and exclude archive opening.

The historical table uses the median of three runs pinned to CPU 10 on an AMD EPYC 7402P. Each run reports the median of five batches after warm-up. The saved CSV includes run numbers and independent range error counts.
