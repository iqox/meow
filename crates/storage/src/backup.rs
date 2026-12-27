use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;

use redb::backends::FileBackend;
use redb::{Database, ReadTransaction, ReadableTable, TableDefinition, WriteTransaction};
use xo_leveldb::{Database as LevelDb, View};

use crate::database_file::{BatchWriter, Tables, prepare_unfinished_folder, put_in_place};
use crate::level_data::{LevelDataError, open_kept_level, write_fresh_level_files};
use crate::{StorageError, view_has_world_records};

pub(crate) const COPY_CACHE_BYTES: usize = 16 * 1024 * 1024;

pub struct Backup {
    pub(crate) world: ReadTransaction,
    pub(crate) tables: Tables,
}

impl Backup {
    pub fn write(&self, path: &Path, should_stop: impl Fn() -> bool) -> Result<(), StorageError> {
        let mut options = OpenOptions::new();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.read(true).write(true).create_new(true).open(path)?;
        let mut database = Database::builder()
            .set_cache_size(COPY_CACHE_BYTES)
            .create_with_backend(FileBackend::new(file).map_err(redb::Error::from)?)
            .map_err(redb::Error::from)?;
        let mut transaction = database.begin_write().map_err(redb::Error::from)?;
        transaction.set_quick_repair(true);
        for table in self.tables {
            if !self.copy(*table, &transaction, &should_stop)? {
                return Err(StorageError::Interrupted);
            }
        }
        transaction.commit().map_err(redb::Error::from)?;
        database.compact().map_err(redb::Error::from)?;
        Ok(database.close().map_err(redb::Error::from)?)
    }

    fn copy(
        &self,
        table: TableDefinition<&[u8], &[u8]>,
        transaction: &WriteTransaction,
        should_stop: impl Fn() -> bool,
    ) -> Result<bool, redb::Error> {
        let source = self.world.open_table(table)?;
        let mut copy = transaction.open_table(table)?;
        for entry in source.iter()? {
            if should_stop() {
                return Ok(false);
            }
            let (key, value) = entry?;
            copy.insert(key.value(), value.value())?;
        }
        Ok(true)
    }
}

pub struct WorldBackup {
    _database: Option<LevelDb>,
    view: View,
    level: Option<(Vec<u8>, String)>,
}

impl WorldBackup {
    pub(crate) fn new(view: View, level: Option<(Vec<u8>, String)>) -> Self {
        Self {
            _database: None,
            view,
            level,
        }
    }

    pub fn of_closed(folder: &Path) -> Result<Self, StorageError> {
        if !folder.join("db").join("CURRENT").is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} has no world database", folder.display()),
            )
            .into());
        }
        let (kept, _) = open_kept_level(folder)?;
        let database = LevelDb::open(&folder.join("db"), COPY_CACHE_BYTES)?;
        let view = database.view();
        if kept.is_none() && view_has_world_records(&view)? {
            return Err(LevelDataError::File(io::Error::from(io::ErrorKind::NotFound)).into());
        }
        let level = kept.map(|kept| (kept.bytes, kept.data.name));
        Ok(Self {
            _database: Some(database),
            view,
            level,
        })
    }

    pub fn write(&self, folder: &Path, should_stop: impl Fn() -> bool) -> Result<(), StorageError> {
        if folder.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists and is not replaced", folder.display()),
            )
            .into());
        }
        if should_stop() {
            return Err(StorageError::Interrupted);
        }
        let unfinished = prepare_unfinished_folder(folder)?;
        if let Err(err) = self.write_into(&unfinished, &should_stop) {
            let _ = fs::remove_dir_all(&unfinished);
            return Err(err);
        }
        if let Err(err) = put_in_place(&unfinished, folder) {
            let _ = fs::remove_dir_all(&unfinished);
            return Err(err.into());
        }
        Ok(())
    }

    fn write_into(
        &self,
        unfinished: &Path,
        should_stop: &impl Fn() -> bool,
    ) -> Result<(), StorageError> {
        let mut writer = BatchWriter::open(unfinished, COPY_CACHE_BYTES)?;
        self.view.visit(|key, value| -> Result<(), StorageError> {
            if should_stop() {
                return Err(StorageError::Interrupted);
            }
            writer.put(key, value)?;
            Ok(())
        })?;
        if should_stop() {
            return Err(StorageError::Interrupted);
        }
        let database = writer.finish()?;
        drop(database);
        if let Some((bytes, name)) = &self.level {
            write_fresh_level_files(unfinished, bytes, name)?;
        }
        if should_stop() {
            return Err(StorageError::Interrupted);
        }
        Ok(())
    }
}
