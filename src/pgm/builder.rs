use super::format::{Header, coordinate};
use super::model::{Fit, Floating, Model, ModelMode, Rational};
use super::{Key, PgmIndex, PgmIndexError};
use std::marker::PhantomData;

/// Configure the position error and optional routing model for a [`PgmIndex`].
///
/// ```
/// use pgm_rs::PgmIndexBuilder;
///
/// let builder = PgmIndexBuilder::<u64>::new().epsilon(2).routing_epsilon(None);
/// let index = builder.build(&[10, 20, 30])?;
/// assert_eq!(index.find(&[10, 20, 30], 20), Some(1));
/// # Ok::<(), pgm_rs::PgmIndexError>(())
/// ```
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct PgmIndexBuilder<K: Key = u64> {
    key: PhantomData<K>,
    mode: ModelMode,
    checksum: bool,
    epsilon: usize,
    routing_epsilon: Option<usize>,
}

// Only configuration is stored. Float key types need no equality bound.
impl<K: Key> PartialEq for PgmIndexBuilder<K> {
    fn eq(&self, other: &Self) -> bool {
        self.mode == other.mode
            && self.checksum == other.checksum
            && self.epsilon == other.epsilon
            && self.routing_epsilon == other.routing_epsilon
    }
}

impl<K: Key> Eq for PgmIndexBuilder<K> {}

impl<K: Key> Default for PgmIndexBuilder<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Key> PgmIndexBuilder<K> {
    /// Defaults to Compact mode, checksums enabled, a position error of 8 keys
    /// and a routing error of 4 segments.
    pub const fn new() -> Self {
        Self {
            key: PhantomData,
            mode: ModelMode::Compact,
            checksum: true,
            epsilon: 8,
            routing_epsilon: Some(4),
        }
    }

    /// Select the representation and arithmetic of both model levels.
    pub const fn mode(mut self, mode: ModelMode) -> Self {
        self.mode = mode;
        self
    }

    /// Include a four-byte CRC32C checksum (default true). Disable only when
    /// integrity is checked separately. Structural validation is independent.
    pub const fn checksum(mut self, enabled: bool) -> Self {
        self.checksum = enabled;
        self
    }

    /// Set the maximum absolute prediction error in key positions.
    ///
    /// Smaller values narrow the final search, typically using more segments.
    /// Zero predicts the exact first position of every present key.
    pub const fn epsilon(mut self, epsilon: usize) -> Self {
        self.epsilon = epsilon;
        self
    }

    /// Set the allowed routing error in base segments. `None` omits the
    /// routing level. Small indexes can search the base level directly.
    pub const fn routing_epsilon(mut self, epsilon: Option<usize>) -> Self {
        self.routing_epsilon = epsilon;
        self
    }

    /// Build in one pass over nondecreasing keys. Empty input and duplicates
    /// are supported. Sort floats using `total_cmp`.
    ///
    /// # Errors
    /// Returns [`PgmIndexError::KeysNotSorted`] on a decrease or
    /// [`PgmIndexError::AllocationFailed`] if the index cannot be allocated.
    pub fn build(self, keys: &[K]) -> Result<PgmIndex<K>, PgmIndexError> {
        self.build_iter(keys.iter().map(|k| k.ordered()))
    }

    /// Build directly from unaligned little-endian keys of type `K`.
    ///
    /// # Errors
    /// Returns [`PgmIndexError::InvalidKeyBytes`] for a partial trailing key
    /// and the same errors as [`build`](Self::build) otherwise.
    pub fn build_from_le_bytes(self, bytes: &[u8]) -> Result<PgmIndex<K>, PgmIndexError> {
        self.build_iter(K::keys(bytes)?.iter().map(|b| K::read_le(b).ordered()))
    }

    fn build_iter(
        self,
        keys: impl ExactSizeIterator<Item = u128>,
    ) -> Result<PgmIndex<K>, PgmIndexError> {
        let mut header = Header::new::<K>(
            keys.len(),
            self.epsilon,
            self.routing_epsilon,
            self.mode,
            self.checksum,
        );
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(header.size)?;
        bytes.resize(header.size, 0);

        match self.mode {
            ModelMode::Compact => Self::fit::<Floating<true>>(keys, &mut header, &mut bytes)?,
            ModelMode::Balanced => Self::fit::<Floating<false>>(keys, &mut header, &mut bytes)?,
            ModelMode::Integer => Self::fit::<Rational>(keys, &mut header, &mut bytes)?,
        }
        header.write::<K>(&mut bytes);
        Ok(PgmIndex::from_parts(header, bytes))
    }

    fn fit<F: Fit>(
        keys: impl Iterator<Item = u128>,
        header: &mut Header,
        bytes: &mut Vec<u8>,
    ) -> Result<(), PgmIndexError> {
        header.max_key = Self::fit_base::<F>(keys, header, bytes)?;
        header.segments = header.record_count(bytes);
        if let Some(epsilon) = header.routing_error() {
            Self::fit_routing::<F>(header, bytes, epsilon)?;
            header.top_segments = header.record_count(bytes) - header.segments;
        }
        Ok(())
    }

    // Emit base records directly into the archive and return the largest coordinate.
    fn fit_base<F: Fit>(
        mut keys: impl Iterator<Item = u128>,
        header: &Header,
        bytes: &mut Vec<u8>,
    ) -> Result<u128, PgmIndexError> {
        let Some(first) = keys.next() else {
            return Ok(0);
        };
        let mut model = Model::<F>::new(first, 0);
        let mut max_key = first;
        let mut repeated = false;
        for (i, key) in keys.enumerate() {
            // Strictly increasing input needs only one comparison per key.
            if key <= max_key {
                if key < max_key {
                    return Err(PgmIndexError::KeysNotSorted);
                }
                repeated = true;
                continue;
            }
            let rank = i as u64 + 1;
            // A duplicate run causes a jump in lower_bound. Train its
            // right side too if there is a gap before the next key.
            // Now consecutive points either have adjacent keys or
            // differ in rank by at most one, even for a missing query.
            if repeated
                && key > max_key + 1
                && let Some(segment) = model.push::<K>(max_key + 1, rank, header.epsilon)
            {
                header.append::<K>(bytes, segment)?;
            }
            if let Some(segment) = model.push::<K>(key, rank, header.epsilon) {
                header.append::<K>(bytes, segment)?;
            }
            max_key = key;
            repeated = false;
        }
        header.append::<K>(bytes, model.finish::<K>())?;
        Ok(max_key)
    }

    // Read each base coordinate before appending to the same buffer. Keep
    // offsets rather than references across a possible reallocation.
    fn fit_routing<F: Fit>(
        header: &Header,
        bytes: &mut Vec<u8>,
        epsilon: usize,
    ) -> Result<(), PgmIndexError> {
        let mut model = Model::<F>::new(coordinate::<K>(&bytes[header.size..]), 0);
        for i in 1..header.segments {
            let offset = header.size + i * header.stride;
            let key = coordinate::<K>(&bytes[offset..]);
            if let Some(segment) = model.push::<K>(key, i as u64, epsilon) {
                header.append::<K>(bytes, segment)?;
            }
        }
        header.append::<K>(bytes, model.finish::<K>())
    }
}
