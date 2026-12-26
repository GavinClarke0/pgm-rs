//! Construction, lookup, and portable archives for sorted numeric keys.

mod builder;
mod crc32c;
mod format;
mod key;
mod model;
mod search;
mod wide;

use std::{collections::TryReserveError, fmt, marker::PhantomData, ops::Range};

pub use builder::PgmIndexBuilder;
use format::Header;
pub use key::Key;
pub use model::{ModelMode, Segment, Slope};

/// An error building or opening an index.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PgmIndexError {
    /// A key was smaller than its predecessor.
    KeysNotSorted,
    /// The supplied key slice has a different length from the indexed sequence.
    KeyCountMismatch,
    /// A byte slice contains a partial key or the wrong number of keys.
    InvalidKeyBytes,
    /// The archived key type differs from the requested type.
    KeyTypeMismatch,
    /// The archive is truncated, damaged, or structurally inconsistent.
    InvalidArchive(&'static str),
    /// The header identifies an unsupported format version.
    UnsupportedVersion(u16),
    /// The index buffer could not be allocated or grown.
    AllocationFailed,
}

impl fmt::Display for PgmIndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeysNotSorted => f.write_str("keys must be sorted in nondecreasing order"),
            Self::KeyCountMismatch => f.write_str("key count differs from index length"),
            Self::InvalidKeyBytes => f.write_str("invalid length for little-endian key data"),
            Self::KeyTypeMismatch => {
                f.write_str("archive key type differs from the requested type")
            }
            Self::InvalidArchive(reason) => write!(f, "invalid PGM archive: {reason}"),
            Self::UnsupportedVersion(version) => write!(f, "unsupported PGM version {version}"),
            Self::AllocationFailed => f.write_str("could not allocate index buffer"),
        }
    }
}

impl std::error::Error for PgmIndexError {}

impl From<TryReserveError> for PgmIndexError {
    fn from(_: TryReserveError) -> Self {
        Self::AllocationFailed
    }
}

/// An owned piecewise linear index of positions in sorted numeric [keys](Key).
///
/// The index owns only the serialized models. Keep the source keys for exact
/// lookups. [`search`](Self::search) needs only the index. Equality compares the
/// serialized representation, including the header and optional checksum.
#[derive(Clone)]
pub struct PgmIndex<K: Key = u64> {
    header: Header,
    bytes: Vec<u8>,
    key: PhantomData<K>,
}

/// A zero-copy view of a complete PGMR archive at any byte alignment.
///
/// Open a view with [`ArchivedPgmIndex::open`] or [`TryFrom`]. It has the same
/// lookup methods as [`PgmIndex`] and compares equal for identical archive bytes.
#[derive(Clone, Copy)]
pub struct ArchivedPgmIndex<'a, K: Key = u64> {
    header: Header,
    bytes: &'a [u8],
    key: PhantomData<K>,
}

/// An index paired with its original keys for repeated exact lookups.
///
/// Create a reader with [`PgmIndex::bind`] or [`PgmIndex::bind_le_bytes`].
/// The reader borrows both inputs and checks their lengths only when bound.
pub struct BoundIndex<'a, K: Key = u64> {
    header: &'a Header,
    bytes: &'a [u8],
    keys: BoundKeys<'a, K>,
}

enum BoundKeys<'a, K: Key> {
    Native(&'a [K]),
    LittleEndian(&'a [K::Bytes]),
}

impl<K: Key> fmt::Debug for BoundIndex<'_, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BoundIndex")
            .field("header", self.header)
            .finish_non_exhaustive()
    }
}

impl<K: Key> PgmIndex<K> {
    fn from_parts(header: Header, bytes: Vec<u8>) -> Self {
        Self {
            header,
            bytes,
            key: PhantomData,
        }
    }

    /// Configure both levels of the index.
    pub const fn builder() -> PgmIndexBuilder<K> {
        PgmIndexBuilder::new()
    }

    /// Build with a maximum position error of `epsilon` and default routing.
    /// Accepts empty slices and duplicates.
    ///
    /// # Errors
    /// Returns an error for unsorted keys or if the index cannot be allocated.
    pub fn build(keys: &[K], epsilon: usize) -> Result<Self, PgmIndexError> {
        Self::builder().epsilon(epsilon).build(keys)
    }

    /// Borrow and validate an archive using [`ArchivedPgmIndex::open`].
    ///
    /// # Errors
    /// Returns the same validation errors as [`ArchivedPgmIndex::open`].
    pub fn open(bytes: &[u8]) -> Result<ArchivedPgmIndex<'_, K>, PgmIndexError> {
        ArchivedPgmIndex::open(bytes)
    }

    /// Borrow previously verified data using [`ArchivedPgmIndex::open_trusted`].
    /// Skips the checksum and segment scan.
    ///
    /// # Errors
    /// Returns the same header errors as [`ArchivedPgmIndex::open_trusted`].
    pub fn open_trusted(bytes: &[u8]) -> Result<ArchivedPgmIndex<'_, K>, PgmIndexError> {
        ArchivedPgmIndex::open_trusted(bytes)
    }

    /// Validate and copy the archive into an owned index. Use
    /// [`open`](Self::open) to borrow it instead.
    ///
    /// # Errors
    /// Returns any [`open`](Self::open) error or an allocation error.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, PgmIndexError> {
        let view = Self::open(bytes)?;
        Ok(Self::from_parts(view.header, view.to_bytes()?))
    }

    /// Validate and take ownership of an existing archive without copying.
    ///
    /// # Errors
    /// Returns the same validation errors as [`open`](Self::open).
    pub fn from_vec(bytes: Vec<u8>) -> Result<Self, PgmIndexError> {
        Ok(Self::from_parts(Header::validate::<K>(&bytes)?, bytes))
    }

    /// Borrow the complete serialized index in constant time.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Transfer the serialized buffer to the caller in constant time.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

impl<'a, K: Key> ArchivedPgmIndex<'a, K> {
    /// Validate and borrow an entire archive, including any checksum and
    /// segment structure. Takes linear time in the archive size and constant
    /// space. The input may start at any byte offset.
    ///
    /// # Errors
    /// Rejects a key type or version mismatch, malformed records, or a bad checksum.
    pub fn open(bytes: &'a [u8]) -> Result<Self, PgmIndexError> {
        Ok(Self {
            header: Header::validate::<K>(bytes)?,
            bytes,
            key: PhantomData,
        })
    }

    /// Borrow an already verified archive in constant time.
    ///
    /// Checks the header, key type and lengths, skipping the checksum and
    /// segment scan. This avoids paging in an entire memory-mapped index.
    /// Damaged records can yield incorrect results. Use
    /// [`open`](Self::open) for normal validation.
    ///
    /// # Errors
    /// Rejects an invalid header, unsupported version, wrong key type or length mismatch.
    pub fn open_trusted(bytes: &'a [u8]) -> Result<Self, PgmIndexError> {
        Ok(Self {
            header: Header::read::<K>(bytes)?,
            bytes,
            key: PhantomData,
        })
    }

    /// Return the original archive slice, with the lifetime of its backing data.
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

impl<'a, K: Key> TryFrom<&'a [u8]> for ArchivedPgmIndex<'a, K> {
    type Error = PgmIndexError;

    fn try_from(bytes: &'a [u8]) -> Result<Self, Self::Error> {
        Self::open(bytes)
    }
}

impl<K: Key> TryFrom<&[u8]> for PgmIndex<K> {
    type Error = PgmIndexError;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        Self::from_bytes(bytes)
    }
}

impl<K: Key> TryFrom<Vec<u8>> for PgmIndex<K> {
    type Error = PgmIndexError;

    fn try_from(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        Self::from_vec(bytes)
    }
}

// Both kinds of index expose the same inherent methods. All algorithms work
// on a borrowed header and bytes, without a public storage parameter.
macro_rules! impl_index {
    ($name:ident<$($param:tt),+>) => {
        impl<K: Key> fmt::Debug for $name<$($param),+> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name))
                    .field("header", &self.header)
                    .finish_non_exhaustive()
            }
        }

        impl<K: Key> AsRef<[u8]> for $name<$($param),+> {
            fn as_ref(&self) -> &[u8] {
                self.as_bytes()
            }
        }

        impl<K: Key> PartialEq for $name<$($param),+> {
            fn eq(&self, other: &Self) -> bool {
                self.as_bytes() == other.as_bytes()
            }
        }

        impl<K: Key> Eq for $name<$($param),+> {}

        impl<K: Key> $name<$($param),+> {
            /// Allocate a separate copy of the serialized index.
            ///
            /// # Errors
            /// Returns [`PgmIndexError::AllocationFailed`] if the copy cannot be allocated.
            pub fn to_bytes(&self) -> Result<Vec<u8>, PgmIndexError> {
                let mut bytes = Vec::new();
                bytes.try_reserve_exact(self.as_bytes().len())?;
                bytes.extend_from_slice(self.as_bytes());
                Ok(bytes)
            }

            /// Byte offset of the first model record in the serialized buffer.
            pub fn header_size(&self) -> usize {
                self.header.size
            }

            /// Number of indexed keys, counting duplicates.
            pub fn len(&self) -> usize {
                self.header.len
            }

            /// Whether no keys were indexed.
            pub fn is_empty(&self) -> bool {
                self.len() == 0
            }

            /// Maximum prediction error for present keys, in key positions.
            pub fn epsilon(&self) -> usize {
                self.header.epsilon
            }

            /// Configured routing error in segments, or `None` for direct search.
            pub fn routing_epsilon(&self) -> Option<usize> {
                self.header.routing_epsilon
            }

            /// Number of base models.
            pub fn segment_count(&self) -> usize {
                self.header.segments
            }

            /// Number of routing models. Zero if disabled or unnecessary.
            pub fn top_level_segment_count(&self) -> usize {
                self.header.top_segments
            }

            /// Selected model representation.
            pub fn mode(&self) -> ModelMode {
                self.header.mode
            }

            /// Whether the serialized index contains a CRC32C checksum.
            pub fn has_checksum(&self) -> bool {
                self.header.checksum
            }

            /// Serialized bytes per model record, including the key.
            pub fn record_size(&self) -> usize {
                self.header.stride
            }

            /// Read base models on demand without materializing a segment vector.
            pub fn segments(&self) -> impl ExactSizeIterator<Item = Segment<K>> + '_ {
                self.header
                    .levels(self.as_bytes())
                    .0
                    .chunks_exact(self.header.stride)
                    .map(|record| self.header.decode::<K>(record))
            }

            /// Read routing models on demand.
            pub fn top_level_segments(&self) -> impl ExactSizeIterator<Item = Segment<K>> + '_ {
                self.header
                    .levels(self.as_bytes())
                    .1
                    .chunks_exact(self.header.stride)
                    .map(|record| self.header.decode::<K>(record))
            }

            /// Predict a half-open range of at most `2 * epsilon + 1` keys.
            /// It contains the first matching key. A miss can have its insertion point
            /// at either endpoint or in between. Empty input yields `0..0`.
            pub fn search(&self, key: K) -> Range<usize> {
                self.header.search(self.as_bytes(), key)
            }

            /// Return the first index with a value greater than or equal to `key`,
            /// or `keys.len()`. Supply the same sorted sequence used to build the index.
            ///
            /// # Panics
            /// Panics if the number of keys differs from [`len`](Self::len).
            #[inline(always)]
            pub fn lower_bound(&self, keys: &[K], key: K) -> usize {
                self.bind(keys)
                    .expect("key count differs from index length")
                    .lower_bound(key)
            }

            /// Return the first occurrence of `key` in the original sorted keys.
            ///
            /// # Panics
            /// Panics if the number of keys differs from [`len`](Self::len).
            pub fn find(&self, keys: &[K], key: K) -> Option<usize> {
                self.bind(keys)
                    .expect("key count differs from index length")
                    .find(key)
            }

            /// Like [`lower_bound`](Self::lower_bound) for an unaligned little-endian
            /// encoding of the original keys.
            ///
            /// # Errors
            /// Returns [`PgmIndexError::InvalidKeyBytes`] if the byte length is incorrect.
            pub fn lower_bound_in_le_bytes(&self, bytes: &[u8], key: K) -> Result<usize, PgmIndexError> {
                Ok(self.bind_le_bytes(bytes)?.lower_bound(key))
            }

            /// Like [`find`](Self::find) for an unaligned little-endian encoding of
            /// the original keys. Reads only the keys needed for the lookup.
            ///
            /// # Errors
            /// Returns [`PgmIndexError::InvalidKeyBytes`] if the byte length is incorrect.
            pub fn find_in_le_bytes(&self, bytes: &[u8], key: K) -> Result<Option<usize>, PgmIndexError> {
                Ok(self.bind_le_bytes(bytes)?.find(key))
            }

            /// Borrow the original sorted keys for repeated exact lookups.
            /// Binding takes constant time and cannot verify the contents of the keys.
            ///
            /// # Errors
            /// Returns [`PgmIndexError::KeyCountMismatch`] if the length differs.
            pub fn bind<'a>(&'a self, keys: &'a [K]) -> Result<BoundIndex<'a, K>, PgmIndexError> {
                if keys.len() != self.len() {
                    return Err(PgmIndexError::KeyCountMismatch);
                }
                Ok(BoundIndex {
                    header: &self.header,
                    bytes: self.as_bytes(),
                    keys: BoundKeys::Native(keys),
                })
            }

            /// Borrow the original keys as unaligned little-endian bytes.
            /// As with [`bind`](Self::bind), the contents are not checked.
            ///
            /// # Errors
            /// Returns [`PgmIndexError::InvalidKeyBytes`] for partial keys or a wrong
            /// key count.
            pub fn bind_le_bytes<'a>(
                &'a self,
                bytes: &'a [u8],
            ) -> Result<BoundIndex<'a, K>, PgmIndexError> {
                let keys = K::keys(bytes)?;
                if keys.len() != self.len() {
                    return Err(PgmIndexError::InvalidKeyBytes);
                }
                Ok(BoundIndex {
                    header: &self.header,
                    bytes: self.as_bytes(),
                    keys: BoundKeys::LittleEndian(keys),
                })
            }
        }
    };
}

impl_index!(PgmIndex<K>);
impl_index!(ArchivedPgmIndex<'_, K>);

impl<K: Key> PartialEq<ArchivedPgmIndex<'_, K>> for PgmIndex<K> {
    fn eq(&self, other: &ArchivedPgmIndex<'_, K>) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl<K: Key> PartialEq<PgmIndex<K>> for ArchivedPgmIndex<'_, K> {
    fn eq(&self, other: &PgmIndex<K>) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl<K: Key> BoundIndex<'_, K> {
    /// Return the first position whose key is at least `key`, or the key count.
    #[inline]
    pub fn lower_bound(&self, key: K) -> usize {
        match self.keys {
            BoundKeys::Native(keys) => self.refine(keys, key, |k| k.ordered()),
            BoundKeys::LittleEndian(keys) => self.refine(keys, key, |b| K::read_le(b).ordered()),
        }
    }

    /// Return the first position equal to `key`, if present.
    #[inline]
    pub fn find(&self, key: K) -> Option<usize> {
        let rank = self.lower_bound(key);
        let found = match self.keys {
            BoundKeys::Native(keys) => keys.get(rank).is_some_and(|k| k.ordered() == key.ordered()),
            BoundKeys::LittleEndian(keys) => keys
                .get(rank)
                .is_some_and(|b| K::read_le(b).ordered() == key.ordered()),
        };
        found.then_some(rank)
    }
}
