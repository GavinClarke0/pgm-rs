//! Compile and exercise the public surface as a downstream crate.
use pgm_rs::{ArchivedPgmIndex, BoundIndex, Key, PgmIndex, PgmIndexBuilder, PgmIndexError};

fn assert_eq_type<T: Eq>() {}

#[test]
fn equality_does_not_require_eq_keys() {
    fn check<K: Key>() {
        assert_eq_type::<PgmIndexBuilder<K>>();
        assert_eq_type::<PgmIndex<K>>();
        assert_eq_type::<ArchivedPgmIndex<'_, K>>();
    }
    check::<f32>();
    check::<f64>();

    let builder = PgmIndexBuilder::<f64>::default();
    assert_eq!(builder, PgmIndex::builder());
    assert_ne!(builder, builder.epsilon(1));
    assert_ne!(builder, builder.routing_epsilon(None));
    assert_ne!(builder, builder.checksum(false));
    assert_ne!(builder, builder.mode(pgm_rs::ModelMode::Integer));

    // Different NaN payloads and signs of zero have distinct encodings.
    let nan = f64::from_bits(0x7ff8_0000_0000_0001);
    let index = builder.build(&[nan]).unwrap();
    assert_eq!(index, builder.build(&[nan]).unwrap());
    assert_ne!(
        index,
        builder.build(&[f64::from_bits(nan.to_bits() + 1)]).unwrap()
    );
    assert_ne!(
        builder.build(&[-0.0]).unwrap(),
        builder.build(&[0.0]).unwrap()
    );

    let view = ArchivedPgmIndex::<f64>::try_from(index.as_ref()).unwrap();
    assert_eq!(view, index);
    assert_eq!(index, view);
    assert_eq!(view, ArchivedPgmIndex::open(index.as_bytes()).unwrap());
    assert_eq!(view.find(&[nan], nan), Some(0));
}

#[test]
fn conversions_borrow_copy_or_transfer_the_original_buffer() {
    let keys = [2u32, 3, 3, 9, 50];
    let bytes = PgmIndex::build(&keys, 1).unwrap().into_bytes();
    let address = bytes.as_ptr();
    let owned = PgmIndex::<u32>::try_from(bytes).unwrap();
    assert_eq!(owned.as_ref().as_ptr(), address);
    let copied = PgmIndex::<u32>::try_from(owned.as_ref()).unwrap();
    assert_ne!(copied.as_ref().as_ptr(), address);
    assert_eq!(owned, copied);

    let mut buffer = vec![0x55];
    buffer.extend_from_slice(owned.as_ref());
    let archive = &buffer[1..];
    for view in [
        ArchivedPgmIndex::<u32>::open(archive).unwrap(),
        ArchivedPgmIndex::open_trusted(archive).unwrap(),
        archive.try_into().unwrap(),
        PgmIndex::open(archive).unwrap(),
    ] {
        assert!(std::ptr::eq(view.as_ref(), archive));
        assert_eq!(view, owned);
        let reader: BoundIndex<'_, u32> = view.bind(&keys).unwrap();
        assert_eq!(reader.find(3), Some(1));
        assert_eq!(reader.lower_bound(4), 3);
    }
    let transferred = owned.into_bytes();
    assert_eq!(transferred.as_ptr(), address);
}

#[test]
fn checked_conversions_validate_type_lengths_and_checksum() {
    let mut bytes = PgmIndex::build(&[1u64, 4, 9], 0).unwrap().into_bytes();
    assert_eq!(
        ArchivedPgmIndex::<f64>::try_from(bytes.as_slice()).unwrap_err(),
        PgmIndexError::KeyTypeMismatch
    );
    assert!(ArchivedPgmIndex::<u64>::open_trusted(&bytes[..7]).is_err());
    bytes[8] ^= 1;
    let err = PgmIndex::<u64>::open(&bytes).unwrap_err();
    assert_eq!(
        ArchivedPgmIndex::<u64>::try_from(bytes.as_slice()).unwrap_err(),
        err
    );
    assert_eq!(
        PgmIndex::<u64>::try_from(bytes.as_slice()).unwrap_err(),
        err
    );
    assert!(ArchivedPgmIndex::<u64>::open_trusted(&bytes).is_ok());
    assert_eq!(PgmIndex::<u64>::try_from(bytes).unwrap_err(), err);
}
