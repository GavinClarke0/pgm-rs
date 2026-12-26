use pgm_rs::{Key, ModelMode, PgmIndex, PgmIndexError};
use std::{cmp::Ordering, fmt::Debug};

const MODES: [ModelMode; 3] = [ModelMode::Compact, ModelMode::Balanced, ModelMode::Integer];

fn check_layout<K: Key, const N: usize>(keys: &[K], encode: fn(K) -> [u8; N]) {
    let default = PgmIndex::build(keys, 0).unwrap();
    assert_eq!(default.mode(), ModelMode::Compact);
    assert!(default.has_checksum());

    let mut raw = vec![0x55];
    raw.extend(keys.iter().copied().flat_map(encode));
    for (mode, width) in MODES.into_iter().zip([N + 8, N + 12, 2 * N + 8]) {
        for checksum in [false, true] {
            let builder = PgmIndex::<K>::builder()
                .mode(mode)
                .checksum(checksum)
                .epsilon(0)
                .routing_epsilon(Some(0));
            let index = builder.build(keys).unwrap();
            let from_raw = builder.build_from_le_bytes(&raw[1..]).unwrap();
            assert_eq!(index.as_bytes(), from_raw.as_bytes());
            let mut storage = vec![0xaa; 3];
            storage.extend_from_slice(index.as_bytes());
            let bytes = &storage[3..];
            let view = PgmIndex::<K>::open(bytes).unwrap();
            assert!(std::ptr::eq(view.as_bytes(), bytes));
            assert_eq!(view.mode(), mode);
            assert_eq!(view.has_checksum(), checksum);
            assert_eq!(view.record_size(), width);
            let records = view.segment_count() + view.top_level_segment_count();
            assert_eq!(bytes.len(), view.header_size() + records * width);
            for &key in keys {
                assert_eq!(
                    view.find_in_le_bytes(&raw[1..], key).unwrap(),
                    index.bind(keys).unwrap().find(key)
                );
            }
            assert!(PgmIndex::<K>::open(&bytes[..bytes.len() - 1]).is_err());
            if checksum {
                *storage.last_mut().unwrap() ^= 1;
                assert!(PgmIndex::<K>::open(&storage[3..]).is_err());
            }
        }
    }
}

#[test]
fn layouts_round_trip_with_and_without_checksums() {
    check_layout(&[], u64::to_le_bytes);
    check_layout(&[0, 1, 1, 4, 9, 16, 25, 36, u32::MAX], u32::to_le_bytes);
    check_layout(&[0, 1, 4, 9, 16, 16, 25, 36, u64::MAX], u64::to_le_bytes);
    check_layout(&[0, 1, 1, 4, 9, 16, 25, 36, u128::MAX], u128::to_le_bytes);
    check_layout(&[-2.0, -0.0, 0.0, 0.5, f32::INFINITY], f32::to_le_bytes);
    check_layout(&[-2.0, -0.0, 0.0, 0.5, f64::INFINITY], f64::to_le_bytes);
}

fn verify<K: Key + Debug>(keys: &[K], probes: &[K], cmp: fn(&K, &K) -> Ordering) {
    for mode in MODES {
        for (epsilon, top) in [(0, None), (0, Some(0)), (1, Some(1)), (8, Some(4))] {
            let index = PgmIndex::builder()
                .mode(mode)
                .checksum(top.is_some())
                .epsilon(epsilon)
                .routing_epsilon(top)
                .build(keys)
                .unwrap();
            let view = PgmIndex::<K>::open(index.as_bytes()).unwrap();
            for &key in probes {
                let rank = keys.partition_point(|k| cmp(k, &key).is_lt());
                let first = keys
                    .get(rank)
                    .is_some_and(|k| cmp(k, &key).is_eq())
                    .then_some(rank);
                let range = view.search(key);
                assert!(
                    range.start <= rank
                        && rank <= range.end
                        && (first.is_none() || rank < range.end),
                    "{mode:?}, epsilon {epsilon}, routing {top:?}, {key:?} has rank {rank}, got {range:?}"
                );
                assert!(range.len() <= 2 * epsilon + 1 && range.end <= keys.len());
                assert_eq!(view.bind(keys).unwrap().lower_bound(key), rank);
                assert_eq!(view.bind(keys).unwrap().find(key), first);
            }
        }
    }
}

fn clustered<K: Key + Debug>(decode: impl Fn(u128) -> K, cmp: fn(&K, &K) -> Ordering) {
    let mut keys = Vec::new();
    let mut probes = Vec::new();
    let mut bits = 0x812b_fdab_9981_02d3_0059_2249_6843_99dfu128;
    for i in 0..192 {
        bits ^= bits << 13;
        bits ^= bits >> 7;
        bits ^= bits << 17;
        // Adjacent bit patterns form small clusters, with unrelated gaps.
        let start = bits & !15;
        keys.extend(std::iter::repeat_n(decode(start), i % 9 + 1));
        keys.extend([decode(start + 1), decode(start + 9)]);
        probes.extend((0..=10).map(|j| decode(start + j)));
        probes.push(decode(bits.rotate_left(31)));
    }
    keys.sort_by(cmp);
    verify(&keys, &probes, cmp);
}

#[test]
fn crowded_clusters_with_wide_gaps() {
    clustered(|v| v, u128::cmp);
    clustered(|v| f32::from_bits(v as u32), f32::total_cmp);
    clustered(|v| f64::from_bits(v as u64), f64::total_cmp);
}

#[test]
fn quantization_at_rank_boundaries() {
    // The true line passes through integer ranks. Neighboring queries may
    // round to the same float even when their insertion positions differ.
    for step in [3, (1 << 53) + 1, u128::MAX / 255, u128::MAX] {
        let keys: Vec<_> = (0..=255u128).map_while(|i| i.checked_mul(step)).collect();
        let mut probes = Vec::new();
        for &k in &keys {
            probes.extend([k.saturating_sub(1), k, k.saturating_add(1)]);
        }
        verify(&keys, &probes, u128::cmp);
    }
}

#[test]
fn duplicate_runs_across_block_boundaries() {
    let mut keys = Vec::new();
    let mut probes = vec![0, u64::MAX];
    let mut key = u64::MAX - 10_000;
    for n in [1, 2, 3, 7, 8, 9, 15, 16, 17, 63, 64, 65, 256, 65_537] {
        keys.extend(std::iter::repeat_n(key, n));
        probes.extend([key - 1, key, key + 1]);
        key += if n.is_multiple_of(2) { 1 } else { 103 };
    }
    keys.extend([u64::MAX; 127]);
    verify(&keys, &probes, u64::cmp);

    // An optimization that jumps over a run by probing only its endpoints
    // would miss this single out-of-order key.
    keys[10_003] -= 1;
    for mode in MODES {
        assert!(matches!(
            PgmIndex::builder().mode(mode).build(&keys),
            Err(PgmIndexError::KeysNotSorted)
        ));
    }
}
