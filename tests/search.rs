use pgm_rs::{ModelMode, PgmIndex, PgmIndexBuilder, PgmIndexError};

/// Use the full slice as an oracle. In particular, a hit somewhere inside a
/// duplicate run is insufficient if the first matching index was excluded.
fn check_queries(index: &PgmIndex, keys: &[u64], probes: &[u64], epsilon: usize) {
    let mut bytes = vec![0x55];
    bytes.extend_from_slice(&index.to_bytes().unwrap());
    let view = PgmIndex::open(&bytes[1..]).unwrap();
    let restored = PgmIndex::from_bytes(&bytes[1..]).unwrap();
    assert_eq!(index.len(), keys.len());
    assert_eq!(index.is_empty(), keys.is_empty());
    assert_eq!(index.epsilon(), epsilon);
    assert_eq!(view.len(), keys.len());
    assert_eq!(view.is_empty(), keys.is_empty());
    assert_eq!(view.epsilon(), epsilon);
    assert_eq!(view.segment_count(), index.segment_count());
    assert_eq!(
        view.top_level_segment_count(),
        index.top_level_segment_count()
    );

    let max_width = epsilon.saturating_mul(2).saturating_add(1);
    for &key in probes {
        let rank = keys.partition_point(|&k| k < key);
        let first = (keys.get(rank) == Some(&key)).then_some(rank);
        let range = index.search(key);
        if keys.is_empty() {
            assert_eq!(range, 0..0);
        } else {
            assert!(
                !range.is_empty() && range.end <= keys.len(),
                "{key}: {range:?}"
            );
            assert!(
                range.len() <= max_width,
                "{key}: {range:?}, epsilon {epsilon}"
            );
            if first.is_some() {
                assert!(
                    range.contains(&rank),
                    "{key} first occurs at {rank}, outside {range:?} with epsilon {epsilon}"
                );
            }
        }
        assert_eq!(view.search(key), range);
        assert_eq!(restored.search(key), range);
        assert_eq!(index.lower_bound(keys, key), rank, "key {key}");
        assert_eq!(view.lower_bound(keys, key), rank, "key {key}");
        assert_eq!(restored.lower_bound(keys, key), rank, "key {key}");
        assert_eq!(index.find(keys, key), first, "key {key}");
        assert_eq!(view.find(keys, key), first, "key {key}");
        assert_eq!(restored.find(keys, key), first, "key {key}");
    }
}

#[test]
fn rejects_decreases_even_inside_duplicate_runs() {
    for keys in [[2, 1, 2, 3], [3, 3, 2, 2], [0, 0, u64::MAX, 0]] {
        assert!(matches!(
            PgmIndex::build(&keys, 0),
            Err(PgmIndexError::KeysNotSorted)
        ));
        assert!(matches!(
            PgmIndex::builder().epsilon(usize::MAX).build(&keys),
            Err(PgmIndexError::KeysNotSorted)
        ));
    }
}

#[test]
fn exhaustive_short_sorted_inputs() {
    const DOMAIN: &[u64] = &[0, 1, 3, 8, u64::MAX - 1, u64::MAX];
    const PROBES: &[u64] = &[
        0,
        1,
        2,
        3,
        4,
        7,
        8,
        9,
        1 << 63,
        u64::MAX - 2,
        u64::MAX - 1,
        u64::MAX,
    ];

    // Enumerate each nondecreasing sequence of length 0..=6 exactly once.
    fn visit(keys: &mut Vec<u64>, start: usize) {
        for epsilon in [0, 1, 3] {
            let index = PgmIndex::build(keys, epsilon).unwrap();
            check_queries(&index, keys, PROBES, epsilon);
        }
        if keys.len() < 6 {
            for (i, &key) in DOMAIN.iter().enumerate().skip(start) {
                keys.push(key);
                visit(keys, i);
                keys.pop();
            }
        }
    }
    visit(&mut Vec::new(), 0);
}

fn boundary_probes(keys: &[u64]) -> Vec<u64> {
    let mut probes = vec![0, u64::MAX];
    for &key in keys {
        probes.extend([key.saturating_sub(1), key, key.saturating_add(1)]);
    }
    for pair in keys.windows(2) {
        probes.push(pair[0] + (pair[1] - pair[0]) / 2);
    }
    probes.sort_unstable();
    probes.dedup();
    probes
}

#[test]
fn long_duplicate_runs_and_extreme_tuning_values() {
    let mut keys = vec![7; 4096];
    keys.extend([8, 9, (1 << 53) - 1, 1 << 53, (1 << 53) + 1]);
    keys.extend([1 << 63; 2048]);
    keys.extend([u64::MAX - 1, u64::MAX]);
    keys.extend([u64::MAX; 4096]);
    let probes = boundary_probes(&keys);
    for epsilon in [0, 1, 64, usize::MAX / 2 + 1, usize::MAX] {
        let index = PgmIndex::builder()
            .epsilon(epsilon)
            .routing_epsilon(Some(usize::MAX))
            .build(&keys)
            .unwrap();
        check_queries(&index, &keys, &probes, epsilon);
    }
}

#[test]
fn routing_across_irregular_segments_near_u64_max() {
    // All these distinct keys are above the exact integer range of f64.
    let mut keys = Vec::new();
    for i in 1..=256u64 {
        let start = u64::MAX - (257 - i).pow(3) * 1000;
        keys.extend(start..start + 1 + i * 13 % 31);
    }
    let probes = boundary_probes(&keys);
    for (epsilon, top) in [(0, None), (0, Some(0)), (1, Some(4)), (4, Some(16))] {
        let builder: PgmIndexBuilder = PgmIndex::builder().epsilon(epsilon).routing_epsilon(top);
        let index = builder.build(&keys).unwrap();
        assert!(index.segment_count() > 2);
        assert_eq!(index.top_level_segment_count() > 0, top.is_some());
        check_queries(&index, &keys, &probes, epsilon);
    }
}

#[test]
fn direct_and_routed_search_agree_at_the_cutoff() {
    // An exact line through two consecutive squares cannot fit the third.
    for segments in [64, 65] {
        let keys: Vec<u64> = (0..2 * segments).map(|i| i * i).collect();
        let builder = PgmIndex::builder().mode(ModelMode::Integer).epsilon(0);
        let direct = builder.routing_epsilon(None).build(&keys).unwrap();
        let routed = builder.routing_epsilon(Some(4)).build(&keys).unwrap();
        assert_eq!(routed.segment_count(), segments as usize);
        assert!(routed.top_level_segment_count() > 0);
        for key in boundary_probes(&keys) {
            assert_eq!(direct.search(key), routed.search(key));
            assert_eq!(
                routed.lower_bound(&keys, key),
                keys.partition_point(|&k| k < key)
            );
        }
    }
}

#[test]
fn mixed_density_queries_match_full_slice() {
    // Fixed seed, alternating clusters, gaps and duplicate runs.
    let mut state = 13_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut keys = Vec::new();
    let mut value = 0;
    for i in 0..12_000 {
        value += match (i / 80) % 4 {
            0 => 0,
            1 => next() % 5,
            2 => next() % 1_000_000,
            _ => 1,
        };
        keys.push(value);
    }
    let probes = boundary_probes(&keys);
    let mut bytes = vec![0xaa];
    bytes.extend(keys.iter().copied().flat_map(u64::to_le_bytes));
    for (epsilon, top) in [
        (0, Some(0)),
        (2, None),
        (8, Some(4)),
        (15, Some(7)),
        (16, Some(8)),
        (64, Some(32)),
        (128, None),
    ] {
        let index = PgmIndex::builder()
            .epsilon(epsilon)
            .routing_epsilon(top)
            .build(&keys)
            .unwrap();
        let unaligned = index.bind_le_bytes(&bytes[1..]).unwrap();
        for &key in &probes {
            let rank = keys.partition_point(|&k| k < key);
            let range = index.search(key);
            assert!(range.start <= rank && rank <= range.end);
            if keys.get(rank) == Some(&key) {
                assert!(range.contains(&rank));
            }
            assert_eq!(index.lower_bound(&keys, key), rank);
            assert_eq!(unaligned.lower_bound(key), rank);
        }
    }
}

#[test]
fn tuning_changes_space_and_candidate_width() {
    let keys: Vec<u64> = (1..=1000).map(|i| i * i).collect();
    let exact = PgmIndex::build(&keys, 0).unwrap();
    let default = PgmIndexBuilder::default().build(&keys).unwrap();
    assert_eq!(default.epsilon(), 8);
    assert_eq!(default.routing_epsilon(), Some(4));
    assert!(default.as_bytes().len() < exact.as_bytes().len());
    let key = keys[500];
    assert_eq!(exact.search(key), 500..501);
    assert_eq!(default.search(key).len(), 17);
    assert_eq!(default.bind(&keys).unwrap().find(key), Some(500));
}
