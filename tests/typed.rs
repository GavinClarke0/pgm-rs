use pgm_rs::{Key, PgmIndex, PgmIndexError};
use std::{cmp::Ordering, fmt::Debug};

fn check<K: Key + Debug, const N: usize>(
    keys: &[K],
    probes: &[K],
    compare: fn(&K, &K) -> Ordering,
    encode: fn(K) -> [u8; N],
) {
    // The key buffer and index are independent, both at odd offsets.
    let mut data = vec![0xff];
    data.extend(keys.iter().copied().flat_map(encode));
    let raw = &data[1..];
    assert!(PgmIndex::<K>::builder().build_from_le_bytes(&data).is_err());

    for (epsilon, top) in [(0, None), (0, Some(0)), (3, Some(1)), (usize::MAX, Some(4))] {
        let builder = PgmIndex::<K>::builder()
            .epsilon(epsilon)
            .routing_epsilon(top);
        let index = builder.build(keys).unwrap();
        let from_raw = builder.build_from_le_bytes(raw).unwrap();
        assert_eq!(index.as_bytes(), from_raw.as_bytes());
        let mut storage = vec![0; 3];
        storage.extend_from_slice(index.as_bytes());
        let view = PgmIndex::<K>::open(&storage[3..]).unwrap();
        assert!(std::ptr::eq(view.as_bytes(), &storage[3..]));
        assert!(view.find_in_le_bytes(&data, keys[0]).is_err());
        assert!(view.lower_bound_in_le_bytes(&raw[N..], keys[0]).is_err());
        assert!(index.bind(&keys[..keys.len() - 1]).is_err());
        assert!(index.bind_le_bytes(&raw[..raw.len() - N]).is_err());
        assert!(view.bind(&keys[..keys.len() - 1]).is_err());
        assert!(view.bind_le_bytes(&raw[..raw.len() - N]).is_err());

        let bound = index.bind(keys).unwrap();
        let bound_view = view.bind(keys).unwrap();
        let bound_bytes = index.bind_le_bytes(raw).unwrap();
        let bound_view_bytes = view.bind_le_bytes(raw).unwrap();

        for &key in keys.iter().chain(probes) {
            let rank = keys.partition_point(|k| compare(k, &key).is_lt());
            let found = keys
                .get(rank)
                .is_some_and(|k| compare(k, &key).is_eq())
                .then_some(rank);
            let range = index.search(key);
            assert!(
                range.start <= rank && rank <= range.end,
                "{key:?}, {rank}, {range:?}"
            );
            assert!(!range.is_empty() && range.end <= keys.len());
            assert!(range.len() <= epsilon.saturating_mul(2).saturating_add(1));
            if found.is_some() {
                assert!(range.contains(&rank), "{key:?}, {rank}, {range:?}");
            }
            assert_eq!(view.search(key), range);
            assert_eq!(index.lower_bound(keys, key), rank);
            assert_eq!(view.find(keys, key), found);
            assert_eq!(view.lower_bound_in_le_bytes(raw, key).unwrap(), rank);
            assert_eq!(view.find_in_le_bytes(raw, key).unwrap(), found);
            assert_eq!(bound.lower_bound(key), rank);
            assert_eq!(bound.find(key), found);
            assert_eq!(bound_view.lower_bound(key), rank);
            assert_eq!(bound_view.find(key), found);
            assert_eq!(bound_bytes.lower_bound(key), rank);
            assert_eq!(bound_bytes.find(key), found);
            assert_eq!(bound_view_bytes.lower_bound(key), rank);
            assert_eq!(bound_view_bytes.find(key), found);
        }
    }
}

fn check_empty_binding<K: Key>() {
    let keys: [K; 0] = [];
    let index = PgmIndex::<K>::build(&keys, 0).unwrap();
    let view = PgmIndex::<K>::open(index.as_bytes()).unwrap();
    assert!(index.bind(&keys).is_ok());
    assert!(view.bind(&keys).is_ok());
    assert!(index.bind_le_bytes(&[]).is_ok());
    assert!(view.bind_le_bytes(&[]).is_ok());
}

#[test]
fn unsigned_keys_span_their_domains() {
    let keys = [0u32, 1, 1, 1, 1 << 31, (1 << 31) + 1, u32::MAX];
    check(
        &keys,
        &[2, (1 << 31) - 1, u32::MAX - 1],
        u32::cmp,
        u32::to_le_bytes,
    );
    let keys = [1u64, 1, 1 << 53, (1 << 53) + 1, 1 << 63, u64::MAX - 1];
    check(
        &keys,
        &[0, 2, (1 << 63) + 1, u64::MAX],
        u64::cmp,
        u64::to_le_bytes,
    );
}

#[test]
fn empty_bindings_work_for_every_key_type() {
    check_empty_binding::<u32>();
    check_empty_binding::<u64>();
    check_empty_binding::<u128>();
    check_empty_binding::<f32>();
    check_empty_binding::<f64>();
}

#[test]
fn wide_products_and_nearly_equal_slopes() {
    // At this spacing even small ranks make the slope comparisons and
    // predictions overflow u128 if computed by direct multiplication.
    let step = u128::MAX / 255;
    let mut keys: Vec<_> = (0..=255).map(|i| i * step).collect();
    let probes: Vec<_> = keys
        .iter()
        .flat_map(|&k| {
            [
                k.saturating_sub(1),
                k.saturating_add(1),
                k.saturating_add(step / 2),
            ]
        })
        .collect();
    check(&keys, &probes, u128::cmp, u128::to_le_bytes);
    for i in (1..255).step_by(3) {
        keys[i] -= 1;
    }
    keys.extend([1u128 << 64; 100]);
    keys.extend([1 << 127, (1 << 127) + 1, u128::MAX - 1, u128::MAX]);
    keys.sort_unstable();
    check(&keys, &probes, u128::cmp, u128::to_le_bytes);
}

#[test]
fn floats_use_total_order_including_nan_payloads_and_signed_zero() {
    let nan = f32::from_bits(0x7fc0_0001);
    let quiet = f32::from_bits(0x7fc0_0002);
    let signal = f32::from_bits(0x7f80_0001);
    let tiny = f32::from_bits(1);
    let keys = [
        -quiet,
        -nan,
        -nan,
        -signal,
        f32::NEG_INFINITY,
        -tiny,
        -0.0,
        -0.0,
        0.0,
        tiny,
        f32::MAX,
        f32::INFINITY,
        signal,
        nan,
        nan,
        quiet,
    ];
    check(
        &keys,
        &[
            f32::from_bits(u32::MAX),
            -1.0,
            1.0,
            f32::NAN,
            f32::from_bits(0x7fff_ffff),
        ],
        f32::total_cmp,
        f32::to_le_bytes,
    );

    let nan = f64::from_bits(0x7ff8_0000_0000_0001);
    let signal = f64::from_bits(0x7ff0_0000_0000_0001);
    let tiny = f64::from_bits(1);
    let keys = [
        f64::from_bits(u64::MAX),
        -nan,
        -signal,
        f64::NEG_INFINITY,
        -f64::MAX,
        -tiny,
        -0.0,
        0.0,
        0.0,
        tiny,
        f64::INFINITY,
        signal,
        nan,
        nan,
        f64::from_bits(0x7fff_ffff_ffff_ffff),
    ];
    check(
        &keys,
        &[-1.0, 1.0, f64::NAN, -f64::NAN],
        f64::total_cmp,
        f64::to_le_bytes,
    );
}

#[test]
fn float_sort_checks_distinguish_values_ordinary_comparisons_do_not() {
    let nan = f64::from_bits(0x7ff8_0000_0000_0001);
    for keys in [[0.0, -0.0], [nan, f64::INFINITY], [0.0, -nan]] {
        assert!(matches!(
            PgmIndex::<f64>::build(&keys, 0),
            Err(PgmIndexError::KeysNotSorted)
        ));
        let raw: Vec<_> = keys.into_iter().flat_map(f64::to_le_bytes).collect();
        assert!(matches!(
            PgmIndex::<f64>::builder().build_from_le_bytes(&raw),
            Err(PgmIndexError::KeysNotSorted)
        ));
    }
}

#[test]
fn even_empty_archives_require_the_exact_key_type() {
    let archives = [
        PgmIndex::<u32>::build(&[], 0).unwrap().into_bytes(),
        PgmIndex::<u64>::build(&[], 0).unwrap().into_bytes(),
        PgmIndex::<u128>::build(&[], 0).unwrap().into_bytes(),
        PgmIndex::<f32>::build(&[], 0).unwrap().into_bytes(),
        PgmIndex::<f64>::build(&[], 0).unwrap().into_bytes(),
    ];
    for (i, bytes) in archives.iter().enumerate() {
        let accepted = [
            PgmIndex::<u32>::open(bytes).is_ok(),
            PgmIndex::<u64>::open(bytes).is_ok(),
            PgmIndex::<u128>::open(bytes).is_ok(),
            PgmIndex::<f32>::open(bytes).is_ok(),
            PgmIndex::<f64>::open(bytes).is_ok(),
        ];
        assert_eq!(accepted, std::array::from_fn(|j| i == j));
    }
}
