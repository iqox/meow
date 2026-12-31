use std::collections::BTreeMap;
use std::sync::Arc;

use meow_leveldb::{Database as LevelDb, LevelDbError};
use meow_protocol::BlockPalette;
use meow_world::{BlockUpgrades, Column, column_prefix};

use crate::{LevelData, OWN_RECORDS, StorageError, StoredRecord};

pub const MAX_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const POSITION_BYTES: usize = 8;

const KEY_SUB_CHUNK: u8 = 0x2f;
const KEY_OLD_VERSION: u8 = 0x76;
const LONGEST_SUFFIX: [u8; 2] = [u8::MAX; 2];

type Records = BTreeMap<Vec<u8>, Vec<u8>>;

pub struct Snapshot {
    pub(crate) records: Records,
    pub(crate) level: Option<LevelData>,
    pub(crate) air: u32,
    pub(crate) blocks: Arc<BlockPalette>,
    pub(crate) upgrades: Arc<BlockUpgrades>,
}

impl Snapshot {
    pub fn load(&self, position: [i32; 2]) -> Result<Option<Column>, StorageError> {
        let (first, last) = keys_of(position);
        let records = self.records.range(first..=last);
        let records = records.map(|(key, value)| (key.as_slice(), value.as_slice()));
        let loaded = column(position, self.air, &self.blocks, &self.upgrades, records)?;
        with_actors(loaded, position, |key| Ok(self.records.get(key).cloned()))
    }

    #[must_use]
    pub fn level(&self) -> Option<&LevelData> {
        self.level.as_ref()
    }
}

pub(crate) fn is_column_key(key: &[u8]) -> bool {
    !key.starts_with(OWN_RECORDS)
        && matches!(
            key.get(POSITION_BYTES..),
            Some([0x2b..=0x41 | KEY_OLD_VERSION] | [KEY_SUB_CHUNK, _])
        )
}

enum SnapshotStop {
    TooLarge,
    Db(LevelDbError),
}

impl From<LevelDbError> for SnapshotStop {
    fn from(err: LevelDbError) -> Self {
        Self::Db(err)
    }
}

pub(crate) fn all_records(
    database: &LevelDb,
    max_bytes: usize,
) -> Result<Option<Records>, LevelDbError> {
    let mut records = Records::new();
    let mut room = max_bytes;
    match database.view().visit(|key, value| {
        if !is_column_key(key) && !crate::actors::is_actor_key(key) {
            return Ok(());
        }
        let Some(left) = room.checked_sub(key.len().saturating_add(value.len())) else {
            return Err(SnapshotStop::TooLarge);
        };
        room = left;
        records.insert(key.to_vec(), value.to_vec());
        Ok(())
    }) {
        Ok(()) => Ok(Some(records)),
        Err(SnapshotStop::TooLarge) => Ok(None),
        Err(SnapshotStop::Db(err)) => Err(err),
    }
}

pub(crate) fn records(
    database: &LevelDb,
    position: [i32; 2],
) -> Result<Vec<StoredRecord>, LevelDbError> {
    let (first, last) = keys_of(position);
    let mut found = database.range(&first, &last)?;
    found.retain(|(key, _)| is_column_key(key));
    Ok(found)
}

pub(crate) fn column<'a>(
    position: [i32; 2],
    air: u32,
    blocks: &BlockPalette,
    upgrades: &BlockUpgrades,
    records: impl Iterator<Item = (&'a [u8], &'a [u8])>,
) -> Result<Option<Column>, StorageError> {
    Ok(Column::from_disk(position, air, blocks, upgrades, records)?)
}

pub(crate) fn with_actors(
    loaded: Option<Column>,
    position: [i32; 2],
    lookup: impl FnMut(&[u8]) -> Result<Option<Vec<u8>>, LevelDbError>,
) -> Result<Option<Column>, StorageError> {
    let Some(mut column) = loaded else {
        return Ok(None);
    };
    let mut actors = crate::actors::load(position, lookup)?;
    if !actors.is_empty() {
        actors.extend_from_slice(column.entities());
        column.set_entities(actors);
    }
    Ok(Some(column))
}

fn keys_of(position: [i32; 2]) -> (Vec<u8>, Vec<u8>) {
    let first = column_prefix(position).to_vec();
    let last = [first.as_slice(), &LONGEST_SUFFIX].concat();
    (first, last)
}
