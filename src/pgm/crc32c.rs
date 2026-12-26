//! CRC-32C (Castagnoli). Feed both sides of the checksum field without copying.

pub(super) fn crc32c(parts: [&[u8]; 2]) -> u32 {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    if std::is_x86_feature_detected!("sse4.2") {
        // SAFETY: the CPU supports the target feature required by x86_crc.
        #[allow(unsafe_code)]
        unsafe {
            return x86_crc(parts);
        }
    }

    #[cfg(target_arch = "aarch64")]
    if std::arch::is_aarch64_feature_detected!("crc") {
        // SAFETY: the CPU supports the target feature required by arm_crc.
        #[allow(unsafe_code)]
        unsafe {
            return arm_crc(parts);
        }
    }

    portable(parts)
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "sse4.2")]
fn x86_crc(parts: [&[u8]; 2]) -> u32 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::{_mm_crc32_u8, _mm_crc32_u32};
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::{_mm_crc32_u8, _mm_crc32_u64};

    let mut crc = !0u32;
    for bytes in parts {
        #[cfg(target_arch = "x86_64")]
        let (words, tail) = bytes.as_chunks::<8>();
        #[cfg(target_arch = "x86")]
        let (words, tail) = bytes.as_chunks::<4>();
        for &word in words {
            #[cfg(target_arch = "x86_64")]
            {
                crc = _mm_crc32_u64(u64::from(crc), u64::from_le_bytes(word)) as u32;
            }
            #[cfg(target_arch = "x86")]
            {
                crc = _mm_crc32_u32(crc, u32::from_le_bytes(word));
            }
        }
        for &byte in tail {
            crc = _mm_crc32_u8(crc, byte);
        }
    }
    !crc
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "crc")]
fn arm_crc(parts: [&[u8]; 2]) -> u32 {
    use core::arch::aarch64::{__crc32cb, __crc32cd};

    let mut crc = !0u32;
    for bytes in parts {
        let (words, tail) = bytes.as_chunks::<8>();
        for &word in words {
            crc = __crc32cd(crc, u64::from_le_bytes(word));
        }
        for &byte in tail {
            crc = __crc32cb(crc, byte);
        }
    }
    !crc
}

fn portable(parts: [&[u8]; 2]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < table.len() {
            let mut v = i as u32;
            let mut j = 0;
            while j < 8 {
                v = (v >> 1) ^ if v & 1 == 1 { 0x82f6_3b78 } else { 0 };
                j += 1;
            }
            table[i] = v;
            i += 1;
        }
        table
    };

    let mut crc = !0u32;
    for bytes in parts {
        for &byte in bytes {
            crc = TABLE[((crc as u8) ^ byte) as usize] ^ (crc >> 8);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn castagnoli_check_values() {
        for run in [portable, crc32c] {
            assert_eq!(run([b"", b""]), 0);
            assert_eq!(run([b"12345678", b"9"]), 0xe306_9283);
            assert_eq!(run([&[0; 8], &[0; 24]]), 0x8a91_36aa);
        }
    }

    #[test]
    fn unaligned_inputs_and_every_tail_length_match_portable() {
        let bytes: Vec<_> = (0..512).map(|n| (n * 73 + 5) as u8).collect();
        for start in 0..16 {
            let data = &bytes[start..];
            for len in 0..=255 {
                let expected = portable([&data[..len], &[]]);
                let split = len.min(8);
                assert_eq!(crc32c([&data[..split], &data[split..len]]), expected);
            }
        }
    }
}
