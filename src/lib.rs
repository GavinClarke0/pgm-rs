#![doc = include_str!("../README.md")]
#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]
#![deny(missing_docs)]

mod pgm;

pub use pgm::{
    ArchivedPgmIndex, BoundIndex, Key, ModelMode, PgmIndex, PgmIndexBuilder, PgmIndexError,
    Segment, Slope,
};
