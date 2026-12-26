//! Exact slope arithmetic for 128-bit key distances and 64-bit ranks.

/// The high and low parts of a 192-bit product, in comparison order.
#[inline]
pub(super) fn product(x: u128, y: u64) -> (u64, u128) {
    let y = u128::from(y);
    let low = u128::from(x as u64) * y;
    // A 64-by-64 product plus a 64-bit carry always fits in u128.
    let high = (x >> 64) * y + (low >> 64);
    ((high >> 64) as u64, (high << 64) | u128::from(low as u64))
}

/// Compute floor(x * y / divisor), saturating at `u64::MAX`. The divisor is nonzero.
#[inline]
pub(super) fn mul_div(x: u128, y: u64, divisor: u128) -> u64 {
    debug_assert_ne!(divisor, 0);
    let (high, low) = product(x, y);
    if high == 0 {
        return (low / divisor).min(u128::from(u64::MAX)) as u64;
    }
    // The quotient overflows exactly when the product is at least divisor * 2^64.
    let upper = (u128::from(high) << 64) | (low >> 64);
    if upper >= divisor {
        return u64::MAX;
    }

    // Retain the top 64 bits of the divisor. Shifting both operands by
    // this amount (1..=64) leaves the numerator strictly below 2^128.
    let shift = 64 - divisor.leading_zeros();
    let numerator = (u128::from(high) << (128 - shift)) | (low >> shift);
    let denominator = divisor >> shift;
    let mut q = (numerator / denominator).min(u128::from(u64::MAX)) as u64;

    // The truncated divisor gives an upper bound. Its discarded fraction
    // is less than one, so the error is at most ceil(2^64 / 2^63) = 2.
    while product(divisor, q) > (high, low) {
        q -= 1;
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_carries_across_both_word_boundaries() {
        assert_eq!(product(u128::MAX, 0), (0, 0));
        assert_eq!(product(u128::MAX, 1), (0, u128::MAX));
        assert_eq!(
            product(u128::MAX, u64::MAX),
            (u64::MAX - 1, u128::MAX - (1 << 64) + 2)
        );
        assert_eq!(product((1 << 127) + 1, 2), (1, 2));
    }

    #[test]
    fn division_can_need_both_corrections() {
        let x = 1 << 127;
        let d = x + u128::from(u64::MAX);
        assert_eq!(mul_div(x, u64::MAX, d), u64::MAX - 2);
        assert_eq!(mul_div(x, u64::MAX, x), u64::MAX);
        assert_eq!(mul_div(x, u64::MAX, x - 1), u64::MAX);
    }

    #[test]
    fn quotient_brackets_product_at_every_normalization_shift() {
        for bit in 0..128 {
            let power = 1u128 << bit;
            for d in [power, power + 1, power | (power - 1)] {
                for x in [0, 1, d - 1, d, d / 3, d / 2 + 1, u128::MAX] {
                    for y in [0, 1, 2, 3, 1 << 32, 1 << 63, u64::MAX] {
                        let q = mul_div(x, y, d);
                        let n = product(x, y);
                        assert!(product(d, q) <= n);
                        assert!(q == u64::MAX || product(d, q + 1) > n);
                        if let Some(small) = x.checked_mul(u128::from(y)) {
                            assert_eq!(n, (0, small));
                            assert_eq!(u128::from(q), (small / d).min(u128::from(u64::MAX)));
                        }
                    }
                }
            }
        }
    }
}
