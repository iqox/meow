#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod actors;
mod backup;
mod convert;
mod database_file;
mod import;
mod level_data;
mod old_data;
pub mod private_file;
mod saved;
mod snapshot;
mod world_folder;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::{fs, io};

use meow_leveldb::{Database as LevelDb, LevelDbError, View};
use meow_protocol::BlockPalette;
use meow_world::{BlockUpgrades, Column, DiskError, MAX_Y, MIN_Y, SavedColumn, UnsavedColumn};

pub use backup::WorldBackup;
pub use convert::convert;
pub use database_file::put_in_place;
pub use import::{ImportError, ImportReport, import};
pub use level_data::{LevelData, LevelDataError, MAX_LEVEL_DATA_BYTES};
pub use saved::{SavedData, plugin_folder};
pub use snapshot::{MAX_SNAPSHOT_BYTES, Snapshot};
pub use world_folder::{is_world, remove_world};

use level_data::{
    DEFAULT_FLAT_LAYERS, KeptLevel, cleanup_unfinished_level_files, open_kept_level,
    write_level_files,
};
use world_folder::{DATABASE_FOLDER, create_world_folder};

pub(crate) const LAND: &[u8] = b"xo:land";
pub(crate) const PLAYER_PREFIX: &[u8] = b"xo:player:";
pub(crate) const OWN_RECORDS: &[u8] = b"xo:";
pub const CACHE_BYTES: usize = 64 * 1024 * 1024;

type StoredRecord = (Vec<u8>, Vec<u8>);

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error(transparent)]
    File(#[from] std::io::Error),
    #[error(transparent)]
    Database(#[from] redb::Error),
    #[error(transparent)]
    LevelDb(#[from] LevelDbError),
    #[error(transparent)]
    Column(#[from] DiskError),
    #[error(transparent)]
    LevelData(#[from] LevelDataError),
    #[error("the world has more than {0} bytes of saved blocks and is too large to copy")]
    TooLarge(usize),
    #[error("the latest blocks of the world could not be saved")]
    NotSaved,
    #[error("the stored spawn is damaged")]
    Spawn,
    #[error("the stored time is damaged")]
    Time,
    #[error("the stored name of the generator is damaged")]
    Land,
    #[error("a stored actor index is damaged")]
    ActorIndex,
    #[error("the backup was interrupted")]
    Interrupted,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredLand {
    pub generator: String,
    pub seed: u64,
    pub version: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredPlayer {
    pub key: Vec<u8>,
    pub value: Vec<u8>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SaveReport {
    pub saved: Vec<SavedColumn>,
    pub refused: Vec<([i32; 2], DiskError)>,
}

pub struct Storage {
    folder: PathBuf,
    cache_bytes: usize,
    database: Option<LevelDb>,
    level: Option<KeptLevel>,
    needs_level_write: bool,
    air: u32,
    blocks: Arc<BlockPalette>,
    upgrades: Arc<BlockUpgrades>,
    shared: Weak<Snapshot>,
    actors: actors::ActorIds,
}

impl Storage {
    pub fn open(
        folder: &Path,
        air: u32,
        blocks: Arc<BlockPalette>,
        upgrades: BlockUpgrades,
    ) -> Result<Self, StorageError> {
        Self::open_with_cache(folder, CACHE_BYTES, air, blocks, upgrades)
    }

    pub fn open_with_cache(
        folder: &Path,
        cache_bytes: usize,
        air: u32,
        blocks: Arc<BlockPalette>,
        upgrades: BlockUpgrades,
    ) -> Result<Self, StorageError> {
        if let Ok(meta) = fs::metadata(folder)
            && !meta.is_dir()
        {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                format!("{} is a file, not a world folder", folder.display()),
            )
            .into());
        }
        let (level, needs_level_write) = open_kept_level(folder)?;
        let db_folder = folder.join(DATABASE_FOLDER);
        if level.is_none()
            && db_folder.join("CURRENT").try_exists()?
            && snapshot_has_world_records(&db_folder)
        {
            return Err(LevelDataError::File(io::Error::from(io::ErrorKind::NotFound)).into());
        }
        create_world_folder(folder)?;
        let database = LevelDb::open(&db_folder, cache_bytes)?;
        if level.is_none() && view_has_world_records(&database.view())? {
            return Err(LevelDataError::File(io::Error::from(io::ErrorKind::NotFound)).into());
        }
        cleanup_unfinished_level_files(folder);
        Ok(Self {
            folder: folder.to_owned(),
            cache_bytes,
            database: Some(database),
            level,
            needs_level_write,
            air,
            blocks,
            upgrades: Arc::new(upgrades),
            shared: Weak::new(),
            actors: actors::ActorIds::default(),
        })
    }

    pub fn create_level(
        &mut self,
        level: &LevelData,
        seed: u64,
        flat_layers: Option<&[String]>,
    ) -> Result<(), StorageError> {
        let kept = KeptLevel::create(level, seed, flat_layers)?;
        let keeps_present = !self.needs_level_write;
        write_level_files(
            &self.folder,
            &kept.bytes,
            Some(&kept.data.name),
            keeps_present,
        )?;
        self.level = Some(kept);
        self.needs_level_write = false;
        self.shared = Weak::new();
        Ok(())
    }

    pub fn snapshot(&mut self, max_bytes: usize) -> Result<Arc<Snapshot>, StorageError> {
        if let Some(shared) = self.shared.upgrade() {
            return Ok(shared);
        }
        let level = self.level()?;
        let records = snapshot::all_records(self.database_mut()?, max_bytes)?;
        let snapshot = Arc::new(Snapshot {
            records: records.ok_or(StorageError::TooLarge(max_bytes))?,
            level,
            air: self.air,
            blocks: Arc::clone(&self.blocks),
            upgrades: Arc::clone(&self.upgrades),
        });
        self.shared = Arc::downgrade(&snapshot);
        Ok(snapshot)
    }

    pub fn backup(&mut self) -> Result<WorldBackup, StorageError> {
        let view = self.database_mut()?.view();
        let level = self
            .level
            .as_ref()
            .map(|kept| (kept.bytes.clone(), kept.data.name.clone()));
        Ok(WorldBackup::new(view, level))
    }

    pub fn load(&mut self, position: [i32; 2]) -> Result<Option<Column>, StorageError> {
        let records = snapshot::records(self.database_mut()?, position)?;
        let records = records
            .iter()
            .map(|(key, value)| (key.as_slice(), value.as_slice()));
        let loaded = snapshot::column(position, self.air, &self.blocks, &self.upgrades, records)?;
        let database = self.database_mut()?;
        snapshot::with_actors(loaded, position, |key| database.get(key))
    }

    pub fn level(&mut self) -> Result<Option<LevelData>, StorageError> {
        Ok(self.level.as_ref().map(|kept| kept.data.clone()))
    }

    pub fn time(&mut self) -> Result<Option<i64>, StorageError> {
        Ok(self.level.as_ref().map(|kept| kept.data.time))
    }

    pub fn spawn(&mut self) -> Result<Option<[i32; 3]>, StorageError> {
        Ok(self.level.as_ref().map(|kept| kept.data.spawn))
    }

    pub fn land(&mut self) -> Result<Option<StoredLand>, StorageError> {
        let bytes = self.database_mut()?.get(LAND)?;
        bytes.map(|bytes| decode_land(&bytes)).transpose()
    }

    pub fn keep_land(&mut self, land: &StoredLand) -> Result<(), StorageError> {
        let mut bytes = Vec::with_capacity(12_usize.saturating_add(land.generator.len()));
        bytes.extend_from_slice(&land.seed.to_le_bytes());
        bytes.extend_from_slice(&land.version.to_le_bytes());
        bytes.extend_from_slice(land.generator.as_bytes());
        self.write_batch(&[(LAND.to_vec(), Some(bytes))])?;
        Ok(())
    }

    pub fn load_player(&mut self, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        let full_key = [PLAYER_PREFIX, key].concat();
        Ok(self.database_mut()?.get(&full_key)?)
    }

    pub fn save(
        &mut self,
        columns: &[UnsavedColumn],
        players: &[StoredPlayer],
        time: i64,
        spawn: Option<[i32; 3]>,
    ) -> Result<SaveReport, StorageError> {
        let mut report = SaveReport::default();
        let mut records = Vec::new();
        let mut actor_columns = Vec::new();
        for unsaved in columns {
            let legacy = unsaved
                .column
                .entities()
                .iter()
                .any(|tag| actors::is_actor(tag))
                .then(|| {
                    let mut column = unsaved.column.clone();
                    let entities = column
                        .entities()
                        .iter()
                        .filter(|tag| !actors::is_actor(tag))
                        .cloned()
                        .collect();
                    column.set_entities(entities);
                    column
                });
            let column = legacy.as_ref().unwrap_or(&unsaved.column);
            match column.to_disk(unsaved.position, &self.blocks) {
                Ok(column) => {
                    records.extend(column);
                    actor_columns.push(unsaved);
                    report.saved.push(unsaved.saved());
                }
                Err(err) => report.refused.push((unsaved.position, err)),
            }
        }
        let _ = self.database_mut()?;
        if self.level.is_none() {
            self.start_level(time, spawn)?;
        }
        let next_level = self.next_level(time, spawn)?;
        if !records.is_empty() {
            self.shared = Weak::new();
        }
        let mut batch = Vec::with_capacity(records.len().saturating_add(players.len()));
        for record in records {
            batch.push((record.key, record.value.map(|bytes| bytes.to_vec())));
        }
        let view = self.database_mut()?.view();
        let mut actor_save = self.actors.save(view);
        for column in actor_columns {
            actor_save.column(column.position, column.column.entities(), &mut batch)?;
        }
        let (assigned, deleted) = actor_save.finish(&mut batch);
        for player in players {
            let key = [PLAYER_PREFIX, player.key.as_slice()].concat();
            batch.push((key, Some(player.value.clone())));
        }
        if !batch.is_empty() {
            self.write_batch(&batch)?;
            self.actors.apply(assigned, &deleted);
        }
        if let Some(kept) = next_level {
            write_level_files(&self.folder, &kept.bytes, None, !self.needs_level_write)?;
            self.level = Some(kept);
            self.needs_level_write = false;
        }
        Ok(report)
    }

    fn next_level(
        &self,
        time: i64,
        spawn: Option<[i32; 3]>,
    ) -> Result<Option<KeptLevel>, LevelDataError> {
        let Some(kept) = &self.level else {
            return Ok(None);
        };
        let is_moved = spawn.is_some_and(|spawn| spawn != kept.data.spawn);
        if !self.needs_level_write && !is_moved && time == kept.data.time {
            return Ok(None);
        }
        kept.updated(time, spawn).map(Some)
    }

    fn start_level(&mut self, time: i64, spawn: Option<[i32; 3]>) -> Result<(), StorageError> {
        let land = self.land()?;
        let (level, seed, flat_layers) = level_without_file(land.as_ref(), time, spawn);
        self.create_level(&level, seed, flat_layers.as_deref())
    }

    fn database_mut(&mut self) -> Result<&mut LevelDb, LevelDbError> {
        if self.database.is_none() {
            let db = LevelDb::open(&self.folder.join(DATABASE_FOLDER), self.cache_bytes)?;
            self.database = Some(db);
        }
        self.database.as_mut().ok_or(LevelDbError::WriteFailed)
    }

    fn write_batch(&mut self, batch: &[(Vec<u8>, Option<Vec<u8>>)]) -> Result<(), LevelDbError> {
        let result = self.database_mut()?.write(batch);
        if let Err(err) = &result
            && !matches!(
                err,
                LevelDbError::KeyTooLarge(_)
                    | LevelDbError::ValueTooLarge(_)
                    | LevelDbError::BatchTooLarge(_)
            )
        {
            self.database = None;
        }
        result
    }
}

pub(crate) fn level_without_file(
    land: Option<&StoredLand>,
    time: i64,
    spawn: Option<[i32; 3]>,
) -> (LevelData, u64, Option<Vec<String>>) {
    let is_flat = land.is_none_or(|land| land.generator == meow_player::FLAT_GENERATOR);
    let ground = if is_flat { MIN_Y + 4 } else { MAX_Y + 1 };
    let level = LevelData {
        name: "meow".to_owned(),
        spawn: spawn.unwrap_or([0, ground, 0]),
        layers: Vec::new(),
        time,
        daylight_cycle: true,
    };
    let layers = is_flat.then(|| DEFAULT_FLAT_LAYERS.map(str::to_owned).to_vec());
    (level, land.map_or(0, |land| land.seed), layers)
}

pub(crate) fn decode_land(bytes: &[u8]) -> Result<StoredLand, StorageError> {
    let (seed, rest) = bytes.split_first_chunk().ok_or(StorageError::Land)?;
    let (version, name) = rest.split_first_chunk().ok_or(StorageError::Land)?;
    Ok(StoredLand {
        generator: std::str::from_utf8(name)
            .map_err(|_| StorageError::Land)?
            .to_owned(),
        seed: u64::from_le_bytes(*seed),
        version: u32::from_le_bytes(*version),
    })
}

enum RecordSearch {
    Found,
    Db(LevelDbError),
}

impl From<LevelDbError> for RecordSearch {
    fn from(err: LevelDbError) -> Self {
        Self::Db(err)
    }
}

pub(crate) fn view_has_world_records(view: &View) -> Result<bool, LevelDbError> {
    match view.visit(|key, _| {
        if key != LAND {
            return Err(RecordSearch::Found);
        }
        Ok(())
    }) {
        Ok(()) => Ok(false),
        Err(RecordSearch::Found) => Ok(true),
        Err(RecordSearch::Db(err)) => Err(err),
    }
}

fn snapshot_has_world_records(db_folder: &Path) -> bool {
    let Ok(snapshot) = meow_leveldb::Snapshot::open(db_folder) else {
        return false;
    };
    matches!(
        snapshot.visit(|key, _| {
            if key != LAND {
                return Err(RecordSearch::Found);
            }
            Ok(())
        }),
        Err(RecordSearch::Found)
    )
}
