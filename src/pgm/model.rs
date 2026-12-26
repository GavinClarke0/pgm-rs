use super::{Key, wide};

/// Storage and arithmetic used by both levels of the index. Every mode
/// enforces the configured rank error and supports exact lower bounds.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ModelMode {
    /// Store an f32 slope, widened to f64 before prediction.
    #[default]
    Compact = 0,
    /// Fit and predict with f64 slopes.
    Balanced = 1,
    /// Keep an integer ratio and compute predictions by integer division.
    Integer = 2,
}

/// The slope stored in an individual record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Slope {
    /// Rounded once to the stored single-precision value during fitting.
    Compact(f32),
    /// Double-precision slope.
    Balanced(f64),
    /// Exact ratio of a rank difference to a key distance.
    Integer {
        /// Numerator.
        rise: u64,
        /// Nonzero denominator.
        run: u128,
    },
}

/// A linear model of ranks in the ordered key space. Predictions use
/// distances from the start key. For floats these are distances between
/// positions in the total order over bit patterns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment<K = u64> {
    /// First key in the model's domain. May be a point just after a duplicate run.
    pub start_key: K,
    /// Zero-based rank of that point in the indexed sequence.
    pub start_rank: u64,
    /// The encoded model coefficient.
    pub slope: Slope,
}

// Model fitting and lookup must use exactly the same rounded distance.
// Subtract the integer coordinates before the conversion, including for
// adjacent u128 keys near the end of the domain.
#[inline]
fn distance<K: Key>(dx: u128) -> f64 {
    match size_of::<K>() {
        4 => dx as u32 as f64,
        8 => dx as u64 as f64,
        _ => dx as f64,
    }
}

impl Slope {
    #[inline]
    pub(super) fn predict<K: Key>(self, dx: u128) -> u64 {
        // A slice's length cannot exceed isize::MAX. Signed conversion
        // saturates beyond that, and the caller clips to the next rank.
        let project = |slope: f64| {
            let x = if size_of::<K>() == 8 && dx <= i64::MAX as u128 {
                dx as i64 as f64
            } else {
                distance::<K>(dx)
            };
            (x * slope + 0.5) as i64 as u64
        };
        match self {
            Self::Compact(s) => project(f64::from(s)),
            Self::Balanced(s) => project(s),
            Self::Integer { rise, run } => {
                // A trusted view may have skipped denominator validation.
                let run = run.max(1);
                if size_of::<K>() <= 8 {
                    if let Some(product) = (dx as u64).checked_mul(rise) {
                        return product / run as u64;
                    }
                    (dx * rise as u128 / run).min(u64::MAX as u128) as u64
                } else {
                    wide::mul_div(dx, rise, run)
                }
            }
        }
    }
}

pub(super) trait Fit: Default {
    fn extend<K: Key>(&mut self, dx: u128, dy: u64, epsilon: usize) -> bool;
    fn slope<K: Key>(&self) -> Slope;
}

// Intersect each point's feasible slope interval. If quantization cannot
// preserve the error bound, start a new model at that point.
pub(super) struct Floating<const COMPACT: bool> {
    low: f64,
    high: f64,
}

impl<const COMPACT: bool> Default for Floating<COMPACT> {
    fn default() -> Self {
        Self {
            low: 0.0,
            high: f64::INFINITY,
        }
    }
}

impl<const COMPACT: bool> Fit for Floating<COMPACT> {
    #[inline]
    fn extend<K: Key>(&mut self, dx: u128, dy: u64, epsilon: usize) -> bool {
        // With both terms <= 2^48 the endpoints are exact quarter-integers.
        // At a projected rank <= 2^49 + 0.25, rounding the division and
        // subsequent product costs < 0.25 in total. Leave that margin
        // before rounding the prediction to the nearest integer.
        const LIMIT: u64 = 1 << 48;
        if dy > LIMIT {
            return false;
        }
        let radius = (epsilon as u64).min(LIMIT) as i64 as f64 + 0.25;
        let y = dy as i64 as f64;
        let x = distance::<K>(dx);
        let low = ((y - radius) / x).max(self.low);
        let high = ((y + radius) / x).min(self.high);
        if high < low {
            return false;
        }
        // For smaller projected ranks, f32 conversion costs at most
        // 2^21 * 2^-24 = 1/8 rank, within the spare quarter. Even a
        // subnormal slope costs <= 2^128 * 2^-150. Above that threshold,
        // explicitly check the stored slope against the full intersection.
        if COMPACT && y + radius > (1 << 21) as f64 {
            let stored = f64::from(((low + high) * 0.5) as f32);
            if stored < low || stored > high {
                return false;
            }
        }
        self.low = low;
        self.high = high;
        true
    }

    fn slope<K: Key>(&self) -> Slope {
        let mid = if self.high.is_infinite() {
            0.0
        } else {
            (self.low + self.high) * 0.5
        };
        if COMPACT {
            Slope::Compact(mid as f32)
        } else {
            Slope::Balanced(mid)
        }
    }
}

#[derive(Clone, Copy)]
struct Ratio(u64, u128);

impl Ratio {
    fn below<K: Key>(self, other: Self) -> bool {
        if size_of::<K>() <= 8 {
            self.0 as u128 * other.1 < other.0 as u128 * self.1
        } else {
            wide::product(other.1, self.0) < wide::product(self.1, other.0)
        }
    }
}

pub(super) struct Rational {
    low: Ratio,
    high: Ratio,
    last: Ratio,
}

impl Default for Rational {
    fn default() -> Self {
        Self {
            low: Ratio(0, 1),
            high: Ratio(u64::MAX, 1),
            last: Ratio(0, 1),
        }
    }
}

impl Fit for Rational {
    fn extend<K: Key>(&mut self, dx: u128, dy: u64, epsilon: usize) -> bool {
        let low = Ratio(dy.saturating_sub(epsilon as u64), dx);
        let high = Ratio(dy.saturating_add(epsilon as u64), dx);
        if self.high.below::<K>(low) || high.below::<K>(self.low) {
            return false;
        }
        if self.low.below::<K>(low) {
            self.low = low;
        }
        if high.below::<K>(self.high) {
            self.high = high;
        }
        self.last = Ratio(dy, dx);
        true
    }

    fn slope<K: Key>(&self) -> Slope {
        let Ratio(rise, run) = if self.last.below::<K>(self.low) {
            self.low
        } else if self.high.below::<K>(self.last) {
            self.high
        } else {
            self.last
        };
        Slope::Integer { rise, run }
    }
}

pub(super) struct Model<F> {
    start_key: u128,
    start_rank: u64,
    fit: F,
}

impl<F: Fit> Model<F> {
    pub(super) fn new(key: u128, rank: u64) -> Self {
        Self {
            start_key: key,
            start_rank: rank,
            fit: F::default(),
        }
    }

    #[inline]
    pub(super) fn push<K: Key>(
        &mut self,
        key: u128,
        rank: u64,
        epsilon: usize,
    ) -> Option<Segment<u128>> {
        if self
            .fit
            .extend::<K>(key - self.start_key, rank - self.start_rank, epsilon)
        {
            return None;
        }
        let finished = self.finish::<K>();
        *self = Self::new(key, rank);
        Some(finished)
    }

    pub(super) fn finish<K: Key>(&self) -> Segment<u128> {
        Segment {
            start_key: self.start_key,
            start_rank: self.start_rank,
            slope: self.fit.slope::<K>(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_splits_when_f32_rounding_would_break_the_bound() {
        let mut compact = Model::<Floating<true>>::new(0, 0);
        let mut balanced = Model::<Floating<false>>::new(0, 0);
        let rank = 100_000_000;
        assert!(compact.push::<u64>(3, rank, 0).is_some());
        assert!(balanced.push::<u64>(3, rank, 0).is_none());
        assert_eq!(balanced.finish::<u64>().slope.predict::<u64>(3), rank);
        assert_eq!(compact.finish::<u64>().start_rank, rank);
    }

    #[test]
    fn wide_distances_and_rank_limits_preserve_error() {
        for dx in [1, 3, 1 << 64, 1 << 127, u128::MAX] {
            for dy in [
                1,
                1 << 21,
                (1 << 21) + 1,
                1 << 32,
                (1 << 48) - 1,
                1 << 48,
                (1 << 48) + 1,
            ] {
                for epsilon in [0, 1, 8, 256, usize::MAX] {
                    let mut compact = Model::<Floating<true>>::new(0, 0);
                    let mut balanced = Model::<Floating<false>>::new(0, 0);
                    compact.push::<u128>(dx, dy, epsilon);
                    balanced.push::<u128>(dx, dy, epsilon);
                    for seg in [compact.finish::<u128>(), balanced.finish::<u128>()] {
                        let rank = seg.start_rank + seg.slope.predict::<u128>(dx - seg.start_key);
                        assert!(rank.abs_diff(dy) <= epsilon as u64);
                    }
                }
            }
        }
    }
}
