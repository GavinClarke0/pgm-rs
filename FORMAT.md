# PGMR v0 archive

All fields are little-endian. There is no padding or alignment requirement. The header is followed by base records and then routing records. Source keys are external. The decoder accepts v0 only.

## Header

The first eight bytes describe the layout. The writer chooses widths before emitting any records. The reader decodes them once when opening the archive.

| Offset | Bytes | Field |
| ---: | ---: | --- |
| 0 | 4 | ASCII `PGMR` |
| 4 | 2 | v0 format identifier, little-endian `u16` value `0` (bytes `00 00`) |
| 6 | 1 | Key type |
| 7 | 1 | Layout flags |
| 8 | 4 | Optional CRC32C checksum, present if H = 1 |
| P | W | Largest ordered key coordinate, or 0 for empty input |
| P + W | C | Key count, including duplicates |
| P + W + C | C | Base record count |
| P + W + 2C | E | Maximum base error in key positions |
| P + W + 2C + E | C | Routing record count, present if R = 1 |
| P + W + 3C + E | E | Maximum routing error in base segments, present if R = 1 |

```text
Layout flags at offset 7
bit     7   6 5   4 3   2 1   0
       +---+-----+-----+-----+---+
       | H |mode | logE| logC| R |
       +---+-----+-----+-----+---+
```

- H enables the checksum. P is 12 when enabled and 8 otherwise.
- The mode bits select Compact (00), Balanced (01) or Integer (10). Code 11 is invalid.
- E and C are powers of two. Codes 00, 01, 10 and 11 encode 1, 2, 4 and 8 bytes. C is the smallest such width holding the key count. E is the smallest holding both error settings. Counts and error settings must fit the reader's `usize`.
- R enables routing. If enabled, the two routing fields are always present, even when the small number of base records makes a routing level unnecessary.

The header size is `P + W + 3C + 2E` with routing or `P + W + 2C + E` without it. For example, one million `u64` keys in Compact mode with the default settings use 34 bytes.

```text
 0        4    6   7   8        12
 +--------+----+---+---+--------+
 | PGMR   |0000|02 |85 | CRC32C |  (version, type and flags in hex)
 +--------+----+---+---+--------+
12             20      24      28 29      33 34
 +--------------+-------+-------+--+-------+--+----------
 | maximum key  | keys  | base  |ε | top   |εᵣ| records …
 +--------------+-------+-------+--+-------+--+----------
```

## CRC32C

When H = 1, compute CRC32C (Castagnoli) over bytes `0..8` followed immediately by bytes `12..`. Omit the checksum field entirely from the calculation. Initialize the state to `0xffffffff`, process bytes least significant bit first with the reflected polynomial `0x82f63b78`, and XOR the final state with `0xffffffff`. Store the result as a little-endian `u32` at bytes `8..12`. The CRC32C of ASCII `123456789` is `0xe3069283`.

When H = 0, the maximum key starts at byte 8. No checksum bytes are reserved.

## Key coordinates and record widths

| Tag | Key | W | Compact | Balanced | Integer |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1 | `u32` | 4 | 12 | 16 | 16 |
| 2 | `u64` | 8 | 16 | 20 | 24 |
| 3 | `u128` | 16 | 24 | 28 | 40 |
| 4 | `f32` | 4 | 12 | 16 | 16 |
| 5 | `f64` | 8 | 16 | 20 | 24 |

Sizes are in bytes for a four-byte rank. Unsigned coordinates equal the keys. For a floating-point key, reinterpret its IEEE bits as an unsigned integer of the same width. Invert all bits for a negative sign bit, or flip the sign bit for a positive sign bit. This gives Rust's `total_cmp` ordering. External key bytes always contain the original little-endian bit patterns.

Each record begins with a W-byte start coordinate and an unsigned B-byte start rank. B is 4 if the key count fits in 32 bits, otherwise 8. Integer mode also requires the key count plus the larger error setting to fit in 32 bits to use B = 4. Both levels use the same B. The remainder depends on the mode.

| Mode | Remaining fields | Total bytes |
| --- | --- | --- |
| Compact | IEEE `f32` slope | W + B + 4 |
| Balanced | IEEE `f64` slope | W + B + 8 |
| Integer | B-byte unsigned rise, W-byte unsigned run | 2W + 2B |

Floating slopes must be finite and nonnegative. An exact run must be positive. Each level has strictly increasing start coordinates and nondecreasing start ranks, beginning at rank zero. Base ranks are positions in the source keys. Routing ranks identify base records with the same start coordinate. A base record can begin just after a repeated key to model the jump in insertion position across a gap.

An empty index has no records. Routing records are present exactly when routing is enabled and there are more than two base records. The archive ends immediately after its last record.

## Prediction

Select the last record starting at or before the query coordinate, falling back to the first. Compute the nonnegative distance from its start coordinate with integer subtraction. In floating modes, convert the distance and slope to `f64`, multiply, add 0.5 and truncate. In Integer mode use `floor(distance * rise / run)`, with a product up to 192 bits wide.

Add the predicted delta to the start rank and clip at the next start rank or final valid rank. A routing prediction narrows the search for the base predecessor. Readers can also search the base level directly, which pgm-rs does for up to 64 base records. The base window extends by the configured error on either side of its prediction, bounded by the key count. Queries above the largest key use the last position as their window. An empty index returns an empty window.
