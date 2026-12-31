use std::path::Path;
use std::{fs, io};

use redb::{
    Database, DatabaseError, ReadOnlyTable, ReadTransaction, ReadableDatabase, ReadableTable,
    TableDefinition, TableError,
};

use crate::backup::COPY_CACHE_BYTES;
use crate::database_file::{BatchWriter, prepare_unfinished_folder, put_in_place, survive};
use crate::level_data::{KeptLevel, write_fresh_level_files};
use crate::{LAND, PLAYER_PREFIX, StorageError, decode_land, level_without_file};

type OldTable = ReadOnlyTable<&'static [u8], &'static [u8]>;

const OLD_COLUMNS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("columns");
const OLD_PLAYERS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("players");
const OLD_OTHER_RECORDS: TableDefinition<&[u8], &[u8]> = TableDefinition::new("other_records");
const OLD_LEVEL_DATA: &[u8] = b"level.dat";
const OLD_TIME: &[u8] = b"xo:time";
const OLD_SPAWN: &[u8] = b"xo:spawn";
const MOVED_TO_LEVEL_DATA: [&[u8]; 3] = [OLD_LEVEL_DATA, OLD_TIME, OLD_SPAWN];
const REPAIRED_COPY: &str = "repaired.redb";
const NOON: i64 = 6_000;

pub fn convert(old_file: &Path, destination: &Path) -> Result<(), StorageError> {
    if destination.try_exists()? {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists).into());
    }
    let unfinished = prepare_unfinished_folder(destination)?;
    let converted = survive(|| Ok(convert_into(old_file, &unfinished)))
        .map_err(StorageError::from)
        .flatten()
        .and_then(|()| Ok(put_in_place(&unfinished, destination)?));
    if converted.is_err() {
        let _ = fs::remove_dir_all(&unfinished);
    }
    converted
}

fn convert_into(old_file: &Path, unfinished: &Path) -> Result<(), StorageError> {
    let mut opener = Database::builder();
    opener.set_cache_size(COPY_CACHE_BYTES);
    match opener.open_read_only(old_file) {
        Ok(database) => convert_from(&database, unfinished),
        Err(DatabaseError::RepairAborted) => {
            let copy = unfinished.join(REPAIRED_COPY);
            fs::copy(old_file, &copy)?;
            let database = opener.open(&copy).map_err(redb::Error::from)?;
            convert_from(&database, unfinished)?;
            drop(database);
            Ok(fs::remove_file(&copy)?)
        }
        Err(err) => Err(redb::Error::from(err).into()),
    }
}

fn convert_from(old: &impl ReadableDatabase, unfinished: &Path) -> Result<(), StorageError> {
    let world = old.begin_read().map_err(redb::Error::from)?;
    let others = old_table(&world, OLD_OTHER_RECORDS)?;
    let level = converted_level(others.as_ref())?;
    let mut writer = BatchWriter::open(unfinished, COPY_CACHE_BYTES)?;
    copy(old_table(&world, OLD_COLUMNS)?, |key, value| {
        Ok(writer.put(key, value)?)
    })?;
    copy(old_table(&world, OLD_PLAYERS)?, |key, value| {
        Ok(writer.put(&[PLAYER_PREFIX, key].concat(), value)?)
    })?;
    copy(others, |key, value| {
        if MOVED_TO_LEVEL_DATA.contains(&key) {
            return Ok(());
        }
        Ok(writer.put(key, value)?)
    })?;
    drop(writer.finish()?);
    Ok(write_fresh_level_files(
        unfinished,
        &level.bytes,
        &level.data.name,
    )?)
}

fn copy(
    table: Option<OldTable>,
    mut put: impl FnMut(&[u8], &[u8]) -> Result<(), StorageError>,
) -> Result<(), StorageError> {
    let Some(table) = table else {
        return Ok(());
    };
    for entry in table.iter().map_err(redb::Error::from)? {
        let (key, value) = entry.map_err(redb::Error::from)?;
        put(key.value(), value.value())?;
    }
    Ok(())
}

fn converted_level(others: Option<&OldTable>) -> Result<KeptLevel, StorageError> {
    let record = |key: &[u8]| -> Result<Option<Vec<u8>>, redb::Error> {
        let Some(table) = others else {
            return Ok(None);
        };
        Ok(table.get(key)?.map(|value| value.value().to_vec()))
    };
    let time = match record(OLD_TIME)? {
        Some(bytes) => Some(i64::from_le_bytes(
            bytes.try_into().map_err(|_| StorageError::Time)?,
        )),
        None => None,
    };
    let spawn = match record(OLD_SPAWN)?.as_deref().map(<[u8]>::as_chunks) {
        Some(([x, y, z], [])) => Some([*x, *y, *z].map(i32::from_le_bytes)),
        Some(_) => return Err(StorageError::Spawn),
        None => None,
    };
    if let Some(bytes) = record(OLD_LEVEL_DATA)? {
        let kept = KeptLevel::from_bytes(bytes)?;
        return Ok(kept.updated(time.unwrap_or(kept.data.time), spawn)?);
    }
    let land = record(LAND)?.map(|bytes| decode_land(&bytes)).transpose()?;
    let (level, seed, layers) = level_without_file(land.as_ref(), time.unwrap_or(NOON), spawn);
    Ok(KeptLevel::create(&level, seed, layers.as_deref())?)
}

fn old_table(
    world: &ReadTransaction,
    table: TableDefinition<&'static [u8], &'static [u8]>,
) -> Result<Option<OldTable>, redb::Error> {
    match world.open_table(table) {
        Ok(table) => Ok(Some(table)),
        Err(TableError::TableDoesNotExist(_)) => Ok(None),
        Err(err) => Err(err.into()),
    }
}
