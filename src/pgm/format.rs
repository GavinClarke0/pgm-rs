//! PGMR v0 uses little-endian records. No native layouts or alignment requirements.
use super::{Key, ModelMode, PgmIndexError, Segment, Slope};
use PgmIndexError::InvalidArchive;
use std::ops::Range;

const MAGIC: &[u8; 4] = b"PGMR";
const VERSION: u16 = 0;
const CHECKSUM: Range<usize> = 8..12;

fn prefix_len(checksum: bool) -> usize {
    if checksum {
        CHECKSUM.end
    } else {
        CHECKSUM.start
    }
}

fn header_size<K: Key>(
    checksum: bool,
    routing: bool,
    count_width: usize,
    error_width: usize,
) -> usize {
    let levels = 1 + usize::from(routing);
    prefix_len(checksum) + size_of::<K>() + (1 + levels) * count_width + levels * error_width
}

fn width(value: usize) -> usize {
    match value as u64 {
        0..=0xff => 1,
        0x100..=0xffff => 2,
        0x1_0000..=0xffff_ffff => 4,
        _ => 8,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Header {
    pub size: usize,
    pub stride: usize,
    pub narrow: bool,
    pub mode: ModelMode,
    pub checksum: bool,
    pub len: usize,
    pub max_key: u128,
    pub epsilon: usize,
    pub routing_epsilon: Option<usize>,
    pub segments: usize,
    pub top_segments: usize,
}

// All offsets refer to an already length-checked header or record.
#[inline]
fn read_array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    *bytes
        .first_chunk()
        .expect("field fits in the checked layout")
}

#[inline]
fn read_u64(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(read_array(bytes))
}

#[inline]
fn read_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(read_array(bytes))
}

#[inline]
pub(super) fn coordinate<K: Key>(bytes: &[u8]) -> u128 {
    match size_of::<K>() {
        4 => u128::from(read_u32(bytes)),
        8 => u128::from(read_u64(bytes)),
        _ => u128::from_le_bytes(read_array(bytes)),
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    super::crc32c::crc32c([&bytes[..CHECKSUM.start], &bytes[CHECKSUM.end..]])
}

impl Header {
    // Choose widths before emitting records. Both counts are bounded by len.
    pub fn new<K: Key>(
        len: usize,
        epsilon: usize,
        top: Option<usize>,
        mode: ModelMode,
        checksum: bool,
    ) -> Self {
        // The exact slope's numerator is at most rank_delta + epsilon.
        // Use the same integer width at both levels, including for rise.
        let error = epsilon.max(top.unwrap_or(0));
        let narrow = u32::try_from(len).is_ok()
            && (mode != ModelMode::Integer || error <= u32::MAX as usize - len);
        let rank = if narrow { 4 } else { 8 };
        let w = size_of::<K>();
        let stride = match mode {
            ModelMode::Compact => w + rank + 4,
            ModelMode::Balanced => w + rank + 8,
            ModelMode::Integer => 2 * (w + rank),
        };
        let size = header_size::<K>(checksum, top.is_some(), width(len), width(error));
        Self {
            size,
            stride,
            narrow,
            mode,
            checksum,
            len,
            max_key: 0,
            epsilon,
            routing_epsilon: top,
            segments: 0,
            top_segments: 0,
        }
    }

    // The routing setting is always stored when enabled, even when PGMR v0
    // omits the routing records on indexes with at most two base records.
    pub fn routing_error(&self) -> Option<usize> {
        self.routing_epsilon.filter(|_| self.segments > 2)
    }

    fn error_width(&self) -> usize {
        width(self.epsilon.max(self.routing_epsilon.unwrap_or(0)))
    }

    fn flags(&self) -> u8 {
        u8::from(self.routing_epsilon.is_some())
            | ((width(self.len).ilog2() as u8) << 1)
            | ((self.error_width().ilog2() as u8) << 3)
            | ((self.mode as u8) << 5)
            | (u8::from(self.checksum) << 7)
    }

    pub fn write<K: Key>(&self, bytes: &mut [u8]) {
        bytes[..4].copy_from_slice(MAGIC);
        bytes[4..6].copy_from_slice(&VERSION.to_le_bytes());
        bytes[6] = K::TAG;
        bytes[7] = self.flags();
        let prefix = prefix_len(self.checksum);
        let mut offset = prefix + size_of::<K>();
        bytes[prefix..offset].copy_from_slice(&self.max_key.to_le_bytes()[..size_of::<K>()]);
        let mut put = |value: usize, width: usize| {
            bytes[offset..offset + width].copy_from_slice(&(value as u64).to_le_bytes()[..width]);
            offset += width;
        };
        let count_width = width(self.len);
        let error_width = self.error_width();
        put(self.len, count_width);
        put(self.segments, count_width);
        put(self.epsilon, error_width);
        if let Some(epsilon) = self.routing_epsilon {
            put(self.top_segments, count_width);
            put(epsilon, error_width);
        }
        debug_assert_eq!(offset, self.size);
        if self.checksum {
            let hash = checksum(bytes);
            bytes[CHECKSUM].copy_from_slice(&hash.to_le_bytes());
        }
    }

    pub fn read<K: Key>(bytes: &[u8]) -> Result<Self, PgmIndexError> {
        if bytes.len() < 8 || &bytes[..4] != MAGIC {
            return Err(InvalidArchive("missing header or wrong magic"));
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != VERSION {
            return Err(PgmIndexError::UnsupportedVersion(version));
        }
        if bytes[6] != K::TAG {
            return Err(PgmIndexError::KeyTypeMismatch);
        }
        let flags = bytes[7];
        let mode = match (flags >> 5) & 3 {
            0 => ModelMode::Compact,
            1 => ModelMode::Balanced,
            2 => ModelMode::Integer,
            _ => return Err(InvalidArchive("invalid model mode")),
        };
        let has_checksum = flags & 0x80 != 0;
        let routing = flags & 1 != 0;
        let count_width = 1 << ((flags >> 1) & 3);
        let error_width = 1 << ((flags >> 3) & 3);
        let size = header_size::<K>(has_checksum, routing, count_width, error_width);
        if bytes.len() < size {
            return Err(InvalidArchive("truncated header"));
        }
        let prefix = prefix_len(has_checksum);
        let mut offset = prefix + size_of::<K>();
        let mut take = |width: usize| {
            let mut field = [0; 8];
            field[..width].copy_from_slice(&bytes[offset..offset + width]);
            offset += width;
            usize::try_from(u64::from_le_bytes(field))
                .map_err(|_| InvalidArchive("field exceeds platform size"))
        };
        let len = take(count_width)?;
        let segments = take(count_width)?;
        let epsilon = take(error_width)?;
        let (top_segments, top) = if routing {
            (take(count_width)?, Some(take(error_width)?))
        } else {
            (0, None)
        };
        let mut header = Self::new::<K>(len, epsilon, top, mode, has_checksum);
        if header.flags() != flags {
            return Err(InvalidArchive("noncanonical field widths"));
        }
        header.max_key = coordinate::<K>(&bytes[prefix..]);
        header.segments = segments;
        header.top_segments = top_segments;
        header.check_layout(bytes.len() - size)?;
        Ok(header)
    }

    // Both checked and trusted opens must make every record access in bounds.
    fn check_layout(&self, payload: usize) -> Result<(), PgmIndexError> {
        if !payload.is_multiple_of(self.stride)
            || self.segments.checked_add(self.top_segments) != Some(payload / self.stride)
        {
            return Err(InvalidArchive("record count does not match payload"));
        }
        if self.segments > self.len
            || (self.segments == 0) != (self.len == 0)
            || (self.len == 0 && self.max_key != 0)
        {
            return Err(InvalidArchive("inconsistent base level"));
        }
        let needs_top = self.routing_error().is_some();
        if self.top_segments > self.segments || (self.top_segments != 0) != needs_top {
            return Err(InvalidArchive("inconsistent routing level"));
        }
        Ok(())
    }

    pub fn validate<K: Key>(bytes: &[u8]) -> Result<Self, PgmIndexError> {
        let header = Self::read::<K>(bytes)?;
        if header.checksum && read_u32(&bytes[CHECKSUM]) != checksum(bytes) {
            return Err(InvalidArchive("checksum mismatch"));
        }
        let (base, top) = header.levels(bytes);
        for (level, len, routing) in [(base, header.len, false), (top, header.segments, true)] {
            let mut previous = None;
            for record in level.chunks_exact(header.stride) {
                let key = coordinate::<K>(record);
                let rank = Self::rank::<K>(record, header.narrow);
                let valid = match Self::slope::<K>(record, header.mode) {
                    Slope::Integer { run, .. } => run != 0,
                    Slope::Compact(s) => s.is_finite() && s >= 0.0,
                    Slope::Balanced(s) => s.is_finite() && s >= 0.0,
                };
                if !valid || rank >= len as u64 || key > header.max_key {
                    return Err(InvalidArchive("invalid segment bounds or slope"));
                }
                if let Some((prev_key, prev_rank)) = previous {
                    if key <= prev_key || rank < prev_rank {
                        return Err(InvalidArchive("unordered segments"));
                    }
                } else if rank != 0 {
                    return Err(InvalidArchive("nonzero initial rank"));
                }
                if routing && key != coordinate::<K>(&base[rank as usize * header.stride..]) {
                    return Err(InvalidArchive("routing key does not match base segment"));
                }
                previous = Some((key, rank));
            }
        }
        Ok(header)
    }

    pub fn record_count(&self, bytes: &[u8]) -> usize {
        let payload = bytes.len() - self.size;
        debug_assert!(payload.is_multiple_of(self.stride));
        payload / self.stride
    }

    #[inline]
    pub fn levels<'a>(&self, bytes: &'a [u8]) -> (&'a [u8], &'a [u8]) {
        bytes[self.size..].split_at(self.segments * self.stride)
    }

    pub fn append<K: Key>(
        &self,
        bytes: &mut Vec<u8>,
        seg: Segment<u128>,
    ) -> Result<(), PgmIndexError> {
        let w = size_of::<K>();
        bytes.try_reserve(self.stride)?;
        bytes.extend_from_slice(&seg.start_key.to_le_bytes()[..w]);
        let rank = if self.narrow { 4 } else { 8 };
        debug_assert!(!self.narrow || u32::try_from(seg.start_rank).is_ok());
        bytes.extend_from_slice(&seg.start_rank.to_le_bytes()[..rank]);
        match seg.slope {
            Slope::Compact(s) => bytes.extend_from_slice(&s.to_le_bytes()),
            Slope::Balanced(s) => bytes.extend_from_slice(&s.to_le_bytes()),
            Slope::Integer { rise, run } => {
                debug_assert!(!self.narrow || u32::try_from(rise).is_ok());
                bytes.extend_from_slice(&rise.to_le_bytes()[..rank]);
                bytes.extend_from_slice(&run.to_le_bytes()[..w]);
            }
        }
        Ok(())
    }

    #[inline]
    pub(super) fn rank<K: Key>(bytes: &[u8], narrow: bool) -> u64 {
        let bytes = &bytes[size_of::<K>()..];
        if narrow {
            u64::from(read_u32(bytes))
        } else {
            read_u64(bytes)
        }
    }

    #[inline]
    pub(super) fn slope<K: Key>(bytes: &[u8], mode: ModelMode) -> Slope {
        let w = size_of::<K>();
        match mode {
            ModelMode::Compact => {
                Slope::Compact(f32::from_le_bytes(read_array(&bytes[bytes.len() - 4..])))
            }
            ModelMode::Balanced => {
                Slope::Balanced(f64::from_le_bytes(read_array(&bytes[bytes.len() - 8..])))
            }
            ModelMode::Integer => {
                let half = bytes.len() / 2;
                let rise = if half == w + 4 {
                    u64::from(read_u32(&bytes[half..]))
                } else {
                    read_u64(&bytes[half..])
                };
                Slope::Integer {
                    rise,
                    run: coordinate::<K>(&bytes[bytes.len() - w..]),
                }
            }
        }
    }

    pub fn decode<K: Key>(&self, record: &[u8]) -> Segment<K> {
        Segment {
            start_key: K::from_ordered(coordinate::<K>(record)),
            start_rank: Self::rank::<K>(record, self.narrow),
            slope: Self::slope::<K>(record, self.mode),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PgmIndex;

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn wide_ranks_and_rises_round_trip_without_a_large_allocation() {
        let rank = (1usize << 32) + 64;
        for (mode, slope, stride) in [
            (ModelMode::Compact, Slope::Compact(0.0), 20),
            (ModelMode::Balanced, Slope::Balanced(0.0), 24),
            (
                ModelMode::Integer,
                Slope::Integer {
                    rise: rank as u64,
                    run: 1,
                },
                32,
            ),
        ] {
            let mut h = Header::new::<u64>(rank + 1, 8, Some(4), mode, true);
            h.max_key = 1;
            h.segments = 2;
            let mut bytes = vec![0; h.size];
            for (start_key, start_rank) in [(0, 0), (1, rank as u64)] {
                h.append::<u64>(
                    &mut bytes,
                    Segment {
                        start_key,
                        start_rank,
                        slope,
                    },
                )
                .unwrap();
            }
            h.write::<u64>(&mut bytes);
            let view = PgmIndex::<u64>::open(&bytes).unwrap();
            assert_eq!(view.record_size(), stride);
            assert_eq!(view.segments().last().unwrap().start_rank, rank as u64);
            assert_eq!(view.segments().next().unwrap().slope, slope);
            assert!(view.search(1).contains(&rank));
            let base_count = prefix_len(true) + size_of::<u64>() + width(h.len);
            bytes[base_count..base_count + width(h.len)].fill(0xff);
            assert!(Header::read::<u64>(&bytes).is_err());
        }
    }

    #[test]
    fn record_validation_is_independent_of_checksum() {
        let keys: Vec<u64> = (0..64).map(|i| i * i).collect();
        for mode in [ModelMode::Compact, ModelMode::Balanced, ModelMode::Integer] {
            for checked in [false, true] {
                let index = PgmIndex::builder()
                    .mode(mode)
                    .checksum(checked)
                    .epsilon(0)
                    .build(&keys)
                    .unwrap();
                let first = index.header_size();
                let stride = index.record_size();
                let top = first + index.segment_count() * stride;
                assert!(index.top_level_segment_count() > 0);
                for (offset, replacement) in [
                    (first + 8, 1u32.to_le_bytes()),
                    (first + stride, 0u32.to_le_bytes()),
                    (first + stride + 8, 64u32.to_le_bytes()),
                    (first + 2 * stride, 9999u32.to_le_bytes()),
                    (top, 1u32.to_le_bytes()),
                    (top + 8, u32::MAX.to_le_bytes()),
                    (first + stride - 4, 0xfff0_0000u32.to_le_bytes()),
                ] {
                    let mut bytes = index.to_bytes().unwrap();
                    if mode == ModelMode::Integer && offset == first + stride - 4 {
                        bytes[first + stride - 8..first + stride].fill(0);
                    } else {
                        bytes[offset..offset + 4].copy_from_slice(&replacement);
                    }
                    if checked {
                        let hash = checksum(&bytes);
                        bytes[CHECKSUM].copy_from_slice(&hash.to_le_bytes());
                    }
                    assert!(
                        PgmIndex::<u64>::open(&bytes).is_err(),
                        "{mode:?} offset {offset}"
                    );
                }
            }
        }
    }
}
