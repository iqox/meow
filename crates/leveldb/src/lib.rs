#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod block;
mod cache;
mod checksum;
mod cursor;
mod database;
mod error;
mod log;
mod manifest;
mod merge;
mod recovery;
mod snapshot;
mod table;
mod table_writer;
mod version;

pub use database::{Database, MAX_BATCH_BYTES, MAX_KEY_BYTES, MAX_VALUE_BYTES, Record, View};
pub use error::{Damage, LevelDbError};
pub use snapshot::{MAX_FILE_BYTES, Snapshot};
pub use table::MAX_BLOCK_BYTES;
