use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io, thread};

use redb::{Database, TableDefinition};
use xo_leveldb::{Database as LevelDb, LevelDbError};

use crate::StorageError;
use crate::world_folder::create_world_folder;

const PLACE_ATTEMPTS: u32 = 10;
const PLACE_DELAY: Duration = Duration::from_millis(300);
pub(crate) const STREAM_BATCH_BYTES: usize = 4 * 1024 * 1024;
pub(crate) type Tables = &'static [TableDefinition<'static, &'static [u8], &'static [u8]>];

pub(crate) struct DatabaseFile {
    open: Box<dyn Fn() -> Result<Database, redb::Error> + Send>,
    database: Option<Database>,
}

impl DatabaseFile {
    pub(crate) fn open(
        path: &Path,
        cache_bytes: usize,
        tables: Tables,
    ) -> Result<Self, StorageError> {
        if !path.try_exists()? {
            let (database, unfinished) = create_unfinished(path, cache_bytes, tables)?;
            drop(database);
            put_in_place(&unfinished, path)?;
        }
        let path = path.to_owned();
        let open = move || {
            Ok(Database::builder()
                .set_cache_size(cache_bytes)
                .open(&path)?)
        };
        Self::opened_by(open, tables)
    }

    pub(crate) fn opened_by(
        open: impl Fn() -> Result<Database, redb::Error> + Send + 'static,
        tables: Tables,
    ) -> Result<Self, StorageError> {
        let database = survive(|| {
            let database = open()?;
            create_tables(&database, tables)?;
            Ok(database)
        })?;
        Ok(Self {
            open: Box::new(open),
            database: Some(database),
        })
    }

    pub(crate) fn attempt<T>(
        &mut self,
        mut operation: impl FnMut(&Database) -> Result<T, redb::Error>,
    ) -> Result<T, redb::Error> {
        self.attempt_once(&mut operation).or_else(|err| {
            if self.database.is_some() {
                return Err(err);
            }
            self.attempt_once(&mut operation)
        })
    }

    fn attempt_once<T>(
        &mut self,
        operation: &mut impl FnMut(&Database) -> Result<T, redb::Error>,
    ) -> Result<T, redb::Error> {
        let database = self.database.take();
        let (database, result) = survive(|| {
            let database = match database {
                Some(database) => database,
                None => (self.open)()?,
            };
            let result = operation(&database);
            let is_unusable = matches!(result, Err(redb::Error::Io(_) | redb::Error::PreviousIo));
            Ok(((!is_unusable).then_some(database), result))
        })?;
        self.database = database;
        result
    }
}

impl Drop for DatabaseFile {
    fn drop(&mut self) {
        let database = self.database.take();
        let _ = survive(|| {
            drop(database);
            Ok(())
        });
    }
}

pub(crate) fn survive<T>(
    operation: impl FnOnce() -> Result<T, redb::Error>,
) -> Result<T, redb::Error> {
    catch_unwind(AssertUnwindSafe(operation))
        .unwrap_or_else(|_| Err(redb::Error::Corrupted("the file is damaged".to_owned())))
}

pub fn put_in_place(unfinished: &Path, path: &Path) -> Result<(), io::Error> {
    let mut attempts = 1;
    while let Err(err) = fs::rename(unfinished, path) {
        if attempts == PLACE_ATTEMPTS || err.kind() != io::ErrorKind::PermissionDenied {
            return Err(err);
        }
        attempts += 1;
        thread::sleep(PLACE_DELAY);
    }
    sync_folder_of(path)
}

fn sync_folder_of(path: &Path) -> Result<(), io::Error> {
    let folder = path.parent().filter(|folder| *folder != Path::new(""));
    sync_folder(folder.unwrap_or(Path::new(".")))
}

#[cfg(unix)]
pub(crate) fn sync_folder(folder: &Path) -> Result<(), io::Error> {
    let target = if folder == Path::new("") {
        Path::new(".")
    } else {
        folder
    };
    fs::File::open(target)?.sync_all()
}

#[cfg(not(unix))]
pub(crate) fn sync_folder(_: &Path) -> Result<(), io::Error> {
    Ok(())
}

pub(crate) fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), io::Error> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub(crate) fn prepare_unfinished_folder(destination: &Path) -> Result<PathBuf, io::Error> {
    let mut unfinished = destination.as_os_str().to_owned();
    unfinished.push(".new");
    let unfinished = PathBuf::from(unfinished);
    if let Ok(meta) = fs::symlink_metadata(&unfinished) {
        if meta.is_dir() {
            fs::remove_dir_all(&unfinished)?;
        } else {
            fs::remove_file(&unfinished)?;
        }
    }
    if let Some(parent) = unfinished.parent()
        && parent != Path::new("")
    {
        fs::create_dir_all(parent)?;
    }
    create_world_folder(&unfinished)?;
    Ok(unfinished)
}

pub(crate) struct BatchWriter {
    database: LevelDb,
    batch: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    bytes: usize,
}

impl BatchWriter {
    pub(crate) fn open(folder: &Path, cache_bytes: usize) -> Result<Self, LevelDbError> {
        let database = LevelDb::open(&folder.join("db"), cache_bytes)?;
        Ok(Self {
            database,
            batch: Vec::new(),
            bytes: 0,
        })
    }

    pub(crate) fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), LevelDbError> {
        let entry_bytes = 16_usize
            .saturating_add(key.len())
            .saturating_add(value.len());
        if !self.batch.is_empty() && self.bytes.saturating_add(entry_bytes) > STREAM_BATCH_BYTES {
            self.flush()?;
        }
        self.batch.push((key.to_vec(), Some(value.to_vec())));
        self.bytes = self.bytes.saturating_add(entry_bytes);
        Ok(())
    }

    pub(crate) fn finish(mut self) -> Result<LevelDb, LevelDbError> {
        self.flush()?;
        self.database.compact()?;
        Ok(self.database)
    }

    fn flush(&mut self) -> Result<(), LevelDbError> {
        if !self.batch.is_empty() {
            self.database.write(&self.batch)?;
            self.batch.clear();
            self.bytes = 0;
        }
        Ok(())
    }
}

fn create_unfinished(
    path: &Path,
    cache_bytes: usize,
    tables: Tables,
) -> Result<(Database, PathBuf), redb::Error> {
    let mut unfinished = path.as_os_str().to_owned();
    unfinished.push(".new");
    let unfinished = PathBuf::from(unfinished);
    fs::File::create(&unfinished).map_err(redb::Error::Io)?;
    let database = Database::builder()
        .set_cache_size(cache_bytes)
        .create(&unfinished)?;
    create_tables(&database, tables)?;
    Ok((database, unfinished))
}

fn create_tables(database: &Database, tables: Tables) -> Result<(), redb::Error> {
    let mut transaction = database.begin_write()?;
    transaction.set_quick_repair(true);
    for table in tables {
        transaction.open_table(*table)?;
    }
    Ok(transaction.commit()?)
}
