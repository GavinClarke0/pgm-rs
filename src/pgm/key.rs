use super::PgmIndexError;

/// Supported key types are `u32`, `u64`, `u128`, `f32`, and `f64`.
///
/// Floats are ordered by [`f32::total_cmp`] or [`f64::total_cmp`]. This
/// distinguishes the signs of zero and preserves NaN signs and payloads.
/// This trait is sealed to keep the archive's type identifiers unambiguous.
///
/// ```rust
/// use pgm_rs::PgmIndex;
///
/// let mut keys = [f32::INFINITY, -0.0, 0.0, -3.5, f32::NAN];
/// keys.sort_unstable_by(f32::total_cmp);
/// let index = PgmIndex::build(&keys, 0).unwrap();
/// assert_eq!(index.find(&keys, -0.0), Some(1));
/// assert_eq!(index.find(&keys, 0.0), Some(2));
/// assert_eq!(index.find(&keys, f32::NAN), Some(4));
/// ```
pub trait Key: Repr {}

impl<T: Repr> Key for T {}

// Kept in this private module. The associated array types let us use safe
// slice::as_chunks for unaligned key storage at each width.
pub trait Repr: Copy {
    const TAG: u8;
    type Bytes;
    fn ordered(self) -> u128;
    fn from_ordered(value: u128) -> Self;
    fn read_le(bytes: &Self::Bytes) -> Self;
    fn keys(bytes: &[u8]) -> Result<&[Self::Bytes], PgmIndexError>;
}

macro_rules! key {
    ($ty:ty, $tag:literal, $ordered:expr, $restore:expr) => {
        impl Repr for $ty {
            const TAG: u8 = $tag;
            type Bytes = [u8; size_of::<Self>()];

            #[inline]
            fn ordered(self) -> u128 {
                ($ordered)(self)
            }
            #[inline]
            fn from_ordered(value: u128) -> Self {
                ($restore)(value)
            }
            #[inline]
            fn read_le(bytes: &Self::Bytes) -> Self {
                Self::from_le_bytes(*bytes)
            }
            #[inline]
            fn keys(bytes: &[u8]) -> Result<&[Self::Bytes], PgmIndexError> {
                let (keys, tail) = bytes.as_chunks();
                if !tail.is_empty() {
                    return Err(PgmIndexError::InvalidKeyBytes);
                }
                Ok(keys)
            }
        }
    };
}

key!(u32, 1, u128::from, |v| v as u32);
key!(u64, 2, u128::from, |v| v as u64);
key!(u128, 3, |v| v, |v| v);

// Map IEEE bits to unsigned ranks in total_cmp order. Negative bit patterns
// run backwards, while nonnegative patterns occupy the upper half.
macro_rules! float_key {
    ($ty:ty, $bits:ty, $tag:literal) => {
        key!(
            $ty,
            $tag,
            |v: $ty| {
                let bits = v.to_bits();
                let sign = 1 << (<$bits>::BITS - 1);
                u128::from(if bits & sign != 0 { !bits } else { bits ^ sign })
            },
            |v| {
                let bits = v as $bits;
                let sign = 1 << (<$bits>::BITS - 1);
                <$ty>::from_bits(if bits & sign == 0 { !bits } else { bits ^ sign })
            }
        );
    };
}

float_key!(f32, u32, 4);
float_key!(f64, u64, 5);
