//! Prediction on the packed model levels and exact lookup in the original keys.

use super::format::{Header, coordinate};
use super::{BoundIndex, Key, ModelMode};
use std::ops::Range;

const DIRECT_SEARCH_LIMIT: usize = 64;
const LINEAR_SEARCH_LIMIT: usize = 16;

impl Header {
    pub(super) fn search<K: Key>(&self, bytes: &[u8], key: K) -> Range<usize> {
        if self.len == 0 {
            return 0..0;
        }
        let key = key.ordered();
        if key > self.max_key {
            return self.len - 1..self.len;
        }
        window(self.predict::<K>(bytes, key), self.len, self.epsilon)
    }
}

impl<K: Key> BoundIndex<'_, K> {
    #[inline(always)]
    pub(super) fn refine<T>(&self, keys: &[T], key: K, ordered: impl Fn(&T) -> u128) -> usize {
        let target = key.ordered();
        if keys.is_empty() || target > self.header.max_key {
            return keys.len();
        }
        let pos = self.header.predict::<K>(self.bytes, target);
        let range = window(pos, keys.len(), self.header.epsilon);
        // Coordinates for all keys except u128 fit in a machine word on
        // 64-bit targets. Keep comparisons inside the search at that width.
        let less = |k: &T| {
            if size_of::<K>() <= 8 {
                (ordered(k) as u64) < target as u64
            } else {
                ordered(k) < target
            }
        };
        if self.header.segments != 1 {
            let start = range.start;
            let candidates = &keys[range];
            // The fixed-width count pays off when LLVM can compare several
            // 64-bit keys at once. Keep a binary search on generic targets.
            let offset = if size_of::<K>() <= 8 && cfg!(target_feature = "avx2") {
                partition_four_way(candidates, less)
            } else {
                candidates.partition_point(less)
            };
            return start + offset;
        }
        // A single linear fit often predicts the exact position. Check the
        // preceding key even on a hit so duplicates return their first rank.
        if less(&keys[pos]) {
            if pos + 1 == range.end || !less(&keys[pos + 1]) {
                return pos + 1;
            }
            let start = pos + 2;
            start + keys[start..range.end].partition_point(less)
        } else {
            if pos == range.start || less(&keys[pos - 1]) {
                return pos;
            }
            range.start + keys[range.start..pos - 1].partition_point(less)
        }
    }
}

#[inline]
fn window(position: usize, len: usize, epsilon: usize) -> Range<usize> {
    position.saturating_sub(epsilon)..position.saturating_add(epsilon).min(len - 1) + 1
}

impl Header {
    // Dispatch once per lookup. Constant strides let partition_point probe
    // just the leading coordinate of each candidate without copying records.
    #[inline(always)]
    fn predict<K: Key>(&self, bytes: &[u8], key: u128) -> usize {
        let data = &bytes[self.size..];
        // The widths of both the key and coefficient become constants
        // inside the loop. The two floating formats can share a stride.
        macro_rules! lookup {
            ($w:literal) => {
                match (self.mode, self.narrow) {
                    (ModelMode::Compact, true) => self.position::<K, { $w + 8 }, 4>(data, key),
                    (ModelMode::Compact, false) => self.position::<K, { $w + 12 }, 4>(data, key),
                    (ModelMode::Balanced, true) => self.position::<K, { $w + 12 }, 8>(data, key),
                    (ModelMode::Balanced, false) => self.position::<K, { $w + 16 }, 8>(data, key),
                    (ModelMode::Integer, true) => self.position::<K, { 2 * $w + 8 }, 0>(data, key),
                    (ModelMode::Integer, false) => {
                        self.position::<K, { 2 * $w + 16 }, 0>(data, key)
                    }
                }
            };
        }
        match size_of::<K>() {
            4 => lookup!(4),
            8 => lookup!(8),
            _ => lookup!(16),
        }
    }

    fn position<K: Key, const N: usize, const FLOAT_BYTES: usize>(
        &self,
        data: &[u8],
        key: u128,
    ) -> usize {
        debug_assert_eq!(N, self.stride);
        let (base, top) = data.as_chunks::<N>().0.split_at(self.segments);
        if base.len() == 1 {
            return Self::evaluate::<K, N, FLOAT_BYTES>(base, 0, key, self.len);
        }
        // A direct search costs less than predicting another window on small levels.
        let candidates = match self.routing_epsilon {
            Some(epsilon) if base.len() > DIRECT_SEARCH_LIMIT => {
                debug_assert!(!top.is_empty());
                let i = predecessor::<K, N>(top, 0..top.len(), key);
                let pos = Self::evaluate::<K, N, FLOAT_BYTES>(top, i, key, base.len());
                window(pos, base.len(), epsilon)
            }
            _ => 0..base.len(),
        };
        let i = predecessor::<K, N>(base, candidates, key);
        Self::evaluate::<K, N, FLOAT_BYTES>(base, i, key, self.len)
    }

    // FLOAT_BYTES is the stored floating slope width, or zero for integer ratios.
    #[inline]
    fn evaluate<K: Key, const N: usize, const FLOAT_BYTES: usize>(
        level: &[[u8; N]],
        i: usize,
        key: u128,
        len: usize,
    ) -> usize {
        let r = &level[i];
        let narrow = if FLOAT_BYTES == 0 {
            N == 2 * size_of::<K>() + 8
        } else {
            N == size_of::<K>() + 4 + FLOAT_BYTES
        };
        let mode = match FLOAT_BYTES {
            4 => ModelMode::Compact,
            8 => ModelMode::Balanced,
            _ => ModelMode::Integer,
        };
        let limit = level.get(i + 1).map_or(len - 1, |next| {
            (Self::rank::<K>(next, narrow) as usize).min(len - 1)
        });
        let dx = if size_of::<K>() <= 8 {
            (key as u64).saturating_sub(coordinate::<K>(r) as u64) as u128
        } else {
            key.saturating_sub(coordinate::<K>(r))
        };
        Self::rank::<K>(r, narrow)
            .saturating_add(Self::slope::<K>(r, mode).predict::<K>(dx))
            .min(limit as u64) as usize
    }
}

// A predecessor can be just before the narrowed range. Subtract globally.
#[inline]
fn predecessor<K: Key, const N: usize>(level: &[[u8; N]], range: Range<usize>, key: u128) -> usize {
    let start = range.start;
    let slice = &level[range];
    let offset = if size_of::<K>() <= 8 {
        // Small routing windows fit in a few cache lines. Counting
        // independent comparisons avoids a dependent binary-search chain.
        if slice.len() <= LINEAR_SEARCH_LIMIT {
            let at_most = |r: &[u8; N]| usize::from(coordinate::<K>(r) as u64 <= key as u64);
            let mut count = 0;
            let mut rest = slice;
            while let [a, b, c, d, tail @ ..] = rest {
                count += at_most(a) + at_most(b) + at_most(c) + at_most(d);
                rest = tail;
            }
            count + rest.iter().map(at_most).sum::<usize>()
        } else {
            slice.partition_point(|r| coordinate::<K>(r) as u64 <= key as u64)
        }
    } else {
        slice.partition_point(|r| coordinate::<K>(r) <= key)
    };
    (start + offset).saturating_sub(1)
}

// Probe the three quartiles independently to shorten the chain of dependent
// loads. The lower bound stays in base..=base+len, including a miss at the end.
#[inline(always)]
fn partition_four_way<T>(keys: &[T], less: impl Fn(&T) -> bool) -> usize {
    const BLOCK: usize = 32;
    if keys.len() <= BLOCK {
        return keys.iter().filter(|k| less(k)).count();
    }

    let mut base = 0;
    let mut len = keys.len();
    while len > BLOCK {
        // Leave room to skip the last probe. For 4k + 1 candidates,
        // each of the four possible next windows needs just k keys.
        let step = (len - 1) / 4;
        let quarter = usize::from(less(&keys[base + step]))
            + usize::from(less(&keys[base + 2 * step]))
            + usize::from(less(&keys[base + 3 * step]));
        base += quarter * step + usize::from(quarter != 0);
        len -= 3 * step + 1; // Keep any remainder from the last quarter.
    }
    // Expand within the original window to give the compiler a fixed-size
    // count. Any additional keys on the left are strictly below the target.
    let base = base.min(keys.len() - BLOCK);
    base + keys[base..base + BLOCK].iter().filter(|k| less(k)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refinement_covers_every_insertion_point() {
        // Cover clipped windows, all remainders after quartering, and the
        // transition to a fixed-width final count after several rounds.
        let keys: Vec<_> = (0..=2052).collect();
        for len in (0..=140).chain(508..=516).chain(2044..=2052) {
            for rank in 0..=len {
                assert_eq!(
                    partition_four_way(&keys[..len], |&key| key < rank),
                    rank,
                    "window length {len}"
                );
            }
        }
    }
}
