use pgm_rs::{ModelMode, PgmIndex, Slope};

#[test]
fn ownership_transfers_without_reencoding() {
    let index = PgmIndex::build(&[0, 0, 7, 42, u64::MAX], 0).unwrap();
    let start = index.as_bytes().as_ptr();
    let copy = index.to_bytes().unwrap();
    let bytes = index.into_bytes();
    assert_eq!(bytes.as_ptr(), start);
    assert_eq!(bytes, copy);

    let restored = PgmIndex::<u64>::from_bytes(&bytes).unwrap();
    let moved = PgmIndex::<u64>::from_vec(bytes).unwrap();
    assert_eq!(moved.as_bytes().as_ptr(), start);
    drop(moved);
    assert_eq!(restored.as_bytes(), copy);
}

#[test]
fn views_borrow_the_original_bytes_at_every_alignment() {
    let keys: Vec<_> = (0..100u64).map(|x| x.pow(3)).collect();
    for top in [None, Some(0), Some(usize::MAX)] {
        let index = PgmIndex::builder()
            .epsilon(1)
            .routing_epsilon(top)
            .build(&keys)
            .unwrap();
        let size = index.as_bytes().len();
        // Keep one allocation so the offsets cover all alignment residues.
        let mut storage = vec![0xcc; size + 16];
        for offset in 0..16 {
            let bytes = &mut storage[offset..offset + size];
            bytes.copy_from_slice(index.as_bytes());
            let view = PgmIndex::<u64>::open(bytes).unwrap();
            assert!(std::ptr::eq(view.as_bytes(), bytes));
            assert_eq!(view.routing_epsilon(), top);
            assert_eq!(view.segment_count(), index.segment_count());
            assert_eq!(
                view.top_level_segment_count(),
                index.top_level_segment_count()
            );
            for key in [0, 99, 125, 1 << 63, u64::MAX] {
                assert_eq!(view.search(key), index.search(key));
                assert_eq!(
                    view.bind(&keys).unwrap().lower_bound(key),
                    keys.partition_point(|&k| k < key)
                );
            }
        }
    }
}

fn assert_invalid(bytes: &[u8]) {
    assert!(PgmIndex::<u64>::open(bytes).is_err());
    assert!(PgmIndex::<u64>::from_bytes(bytes).is_err());
}

#[test]
fn rejects_partial_and_overlong_archives() {
    for keys in [&[][..], &[0, 1, 1, 42, 4096, u64::MAX]] {
        let mut bytes = PgmIndex::build(keys, 0).unwrap().into_bytes();
        for len in 0..bytes.len() {
            assert_invalid(&bytes[..len]);
        }
        bytes.push(0);
        assert_invalid(&bytes);
    }
}

#[test]
fn rejects_single_bit_corruption_anywhere_in_the_archive() {
    let keys = [0, 1, 4, 9, 16, 25, 36, 49, u64::MAX];
    let mut bytes = PgmIndex::builder()
        .epsilon(0)
        .routing_epsilon(Some(0))
        .build(&keys)
        .unwrap()
        .into_bytes();
    for offset in 0..bytes.len() {
        for bit in 0..8 {
            bytes[offset] ^= 1 << bit;
            assert_invalid(&bytes);
            bytes[offset] ^= 1 << bit;
        }
    }
}

#[test]
fn rejects_garbage_buffers() {
    for fill in [0, 0xff, 0xa5] {
        assert_invalid(&[fill; 4096]);
    }
    let noise: Vec<_> = (0..512).map(|i| (i * 97 + 11) as u8).collect();
    for offset in 0..noise.len() {
        assert_invalid(&noise[offset..]);
    }
}

#[test]
fn trusted_open_rejects_missing_routing_records() {
    let keys: Vec<u64> = (0..64).map(|i| i * i).collect();
    let index = PgmIndex::builder()
        .epsilon(0)
        .checksum(false)
        .build(&keys)
        .unwrap();
    assert!(index.segment_count() > 2 && index.top_level_segment_count() > 0);
    let mut bytes = index.into_bytes();
    // PGMR v0 with one-byte counts and errors. Relabel the routing
    // records as base records, keeping the total payload length correct.
    let base = 8 + size_of::<u64>() + 1;
    let top = base + 2;
    bytes[base] += bytes[top];
    bytes[top] = 0;
    assert_invalid(&bytes);
    assert!(PgmIndex::<u64>::open_trusted(&bytes).is_err());
}

#[test]
fn rejects_unknown_version() {
    let index = PgmIndex::build(&[1u64, 2, 3], 0).unwrap();
    let mut bytes = index.into_bytes();
    bytes[4..6].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(matches!(
        PgmIndex::<u64>::open(&bytes),
        Err(pgm_rs::PgmIndexError::UnsupportedVersion(u16::MAX))
    ));
    assert!(matches!(
        PgmIndex::<u64>::open_trusted(&bytes),
        Err(pgm_rs::PgmIndexError::UnsupportedVersion(u16::MAX))
    ));
}

#[test]
fn fixed_compact_archive() {
    // Independent bitwise CRC32C fixture with one slope of 1/4.
    #[rustfmt::skip]
    let bytes: [u8; 31] = [
        b'P', b'G', b'M', b'R', 0, 0, 1, 128,
        0x56, 0x8e, 0x4d, 0xe9,
        9, 0, 0, 0, 3, 1, 0,
        1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 62,
    ];
    let index = PgmIndex::<u32>::builder()
        .mode(ModelMode::Compact)
        .epsilon(0)
        .routing_epsilon(None)
        .build(&[1, 5, 9])
        .unwrap();
    assert_eq!(index.as_bytes(), bytes);
    let view = PgmIndex::<u32>::open(&bytes).unwrap();
    assert_eq!(view.header_size(), 19);
    assert_eq!(view.search(5), 1..2);
    assert_eq!(
        view.segments().next().unwrap(),
        pgm_rs::Segment {
            start_key: 1,
            start_rank: 0,
            slope: Slope::Compact(0.25)
        }
    );
    for i in 0..bytes.len() {
        assert!(PgmIndex::<u32>::open(&bytes[..i]).is_err());
    }
}

#[test]
fn trusted_views_check_headers_and_bound_damaged_records() {
    let keys: Vec<u128> = (0..100).map(|i| i * i).chain([u128::MAX]).collect();
    let index = PgmIndex::build(&keys, 0).unwrap();
    assert!(index.top_level_segment_count() > 0);
    let header_size = index.header_size();
    let mut bytes = index.into_bytes();
    assert!(PgmIndex::<u64>::open_trusted(&bytes).is_err());
    assert!(PgmIndex::<u128>::open_trusted(&bytes[1..]).is_err());
    assert!(PgmIndex::<u128>::open_trusted(&bytes[..bytes.len() - 1]).is_err());
    let view = PgmIndex::<u128>::open_trusted(&bytes).unwrap();
    assert!(std::ptr::eq(view.as_bytes(), &*bytes));
    for (rank, &key) in keys.iter().enumerate() {
        assert_eq!(view.bind(&keys).unwrap().find(key), Some(rank));
    }
    for fill in [0, 0xff] {
        bytes[header_size..].fill(fill);
        assert!(PgmIndex::<u128>::open(&bytes).is_err());
        let view = PgmIndex::<u128>::open_trusted(&bytes).unwrap();
        for key in [0, 200, u128::MAX] {
            let r = view.search(key);
            assert!(r.start < r.end && r.end <= keys.len());
        }
    }
}

#[test]
fn segments_restore_float_bits_and_routing_keys() {
    let keys: Vec<_> = (0..200u64)
        .map(|n| f64::from_bits(u64::MAX - n * n))
        .collect();
    let index = PgmIndex::build(&keys, 0).unwrap();
    let view = PgmIndex::<f64>::open(index.as_bytes()).unwrap();
    assert!(view.top_level_segment_count() > 0);
    let base: Vec<_> = view.segments().collect();
    for seg in &base {
        assert_eq!(
            seg.start_key.to_bits(),
            keys[seg.start_rank as usize].to_bits()
        );
    }
    for seg in view.top_level_segments() {
        assert_eq!(
            seg.start_key.to_bits(),
            base[seg.start_rank as usize].start_key.to_bits()
        );
    }
}

#[test]
fn compact_header_uses_only_the_required_widths() {
    for (len, c) in [(0, 1), (255, 1), (256, 2), (65535, 2), (65536, 4)] {
        let keys = vec![u64::MAX; len];
        for (epsilon, e) in [
            (0, 1),
            (255, 1),
            (256, 2),
            (65535, 2),
            (65536, 4),
            (usize::MAX, size_of::<usize>()),
        ] {
            for routing in [None, Some(4)] {
                let index = PgmIndex::builder()
                    .epsilon(epsilon)
                    .routing_epsilon(routing)
                    .build(&keys)
                    .unwrap();
                let view = PgmIndex::<u64>::open(index.as_bytes()).unwrap();
                let expected = if routing.is_some() {
                    20 + 3 * c + 2 * e
                } else {
                    20 + 2 * c + e
                };
                assert_eq!(view.header_size(), expected);
                assert_eq!(view.len(), len);
                assert_eq!(view.epsilon(), epsilon);
                assert_eq!(view.routing_epsilon(), routing);
                assert_eq!(
                    view.bind(&keys).unwrap().find(u64::MAX),
                    (len > 0).then_some(0)
                );
            }
        }
    }
    let keys: Vec<u64> = (0..1_000_000).collect();
    for checksum in [false, true] {
        for routing in [None, Some(4)] {
            let index = PgmIndex::builder()
                .checksum(checksum)
                .routing_epsilon(routing)
                .build(&keys)
                .unwrap();
            let expected = match (checksum, routing) {
                (false, None) => 25,
                (false, Some(_)) => 30,
                (true, None) => 29,
                (true, Some(_)) => 34,
            };
            assert_eq!(index.header_size(), expected);
            assert_eq!(index.as_bytes().len(), expected + index.record_size());
        }
    }
}
