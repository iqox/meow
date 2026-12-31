use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use meow_leveldb::{LevelDbError, Snapshot, View};
use meow_protocol::BlockPalette;
use meow_world::{BlockUpgrades, Column, DiskError};

use crate::database_file::{BatchWriter, prepare_unfinished_folder, put_in_place};
use crate::level_data::{LevelData, LevelDataError, read_level_data, write_fresh_level_files};
use crate::snapshot::{POSITION_BYTES, is_column_key};
use crate::{CACHE_BYTES, OWN_RECORDS, StoredRecord};

const MAX_REPORTED_BLOCKS: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{0} already exists and is not replaced")]
    AlreadyExists(PathBuf),
    #[error(transparent)]
    LevelData(#[from] LevelDataError),
    #[error(transparent)]
    Source(#[from] LevelDbError),
    #[error(transparent)]
    File(#[from] io::Error),
    #[error(transparent)]
    Database(LevelDbError),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportReport {
    pub level: LevelData,
    pub columns: usize,
    pub outdated: usize,
    pub unreadable: BTreeMap<String, usize>,
    pub unknown_blocks: BTreeMap<String, usize>,
    pub other_records: usize,
}

pub fn import(
    world: &Path,
    destination: &Path,
    blocks: &BlockPalette,
    upgrades: &BlockUpgrades,
) -> Result<ImportReport, ImportError> {
    if destination.try_exists()? {
        return Err(ImportError::AlreadyExists(destination.to_owned()));
    }
    let level_data = read_level_data(world)?;
    let level = LevelData::decode(&level_data)?;
    let source = Snapshot::open(&world.join("db"))?;
    let unfinished = prepare_unfinished_folder(destination)?;
    let report = match import_into(&source, &level_data, level, &unfinished, blocks, upgrades) {
        Ok(report) => report,
        Err(err) => {
            let _ = fs::remove_dir_all(&unfinished);
            return Err(err);
        }
    };
    if let Err(err) = put_in_place(&unfinished, destination) {
        let _ = fs::remove_dir_all(&unfinished);
        return Err(err.into());
    }
    Ok(report)
}

fn import_into(
    source: &Snapshot,
    level_data: &[u8],
    level: LevelData,
    unfinished: &Path,
    blocks: &BlockPalette,
    upgrades: &BlockUpgrades,
) -> Result<ImportReport, ImportError> {
    let mut writer = BatchWriter::open(unfinished, CACHE_BYTES).map_err(ImportError::Database)?;
    let mut other_records = 0;
    source.visit(|key, value| {
        if key.starts_with(OWN_RECORDS) {
            return Ok(());
        }
        if !is_column_key(key) {
            other_records += 1;
        }
        writer.put(key, value).map_err(ImportError::Database)?;
        Ok::<(), ImportError>(())
    })?;
    let database = writer.finish().map_err(ImportError::Database)?;
    let mut report = ImportReport {
        level,
        columns: 0,
        outdated: 0,
        unreadable: BTreeMap::new(),
        unknown_blocks: BTreeMap::new(),
        other_records,
    };
    check_columns(&database.view(), blocks, upgrades, &mut report)
        .map_err(ImportError::Database)?;
    drop(database);
    write_fresh_level_files(unfinished, level_data, &report.level.name)?;
    Ok(report)
}

fn check_columns(
    view: &View,
    blocks: &BlockPalette,
    upgrades: &BlockUpgrades,
    report: &mut ImportReport,
) -> Result<(), LevelDbError> {
    let mut current: Option<[u8; POSITION_BYTES]> = None;
    let mut records: Vec<StoredRecord> = Vec::new();
    view.visit(|key, value| {
        if !is_column_key(key) {
            return Ok::<(), LevelDbError>(());
        }
        let position = key.first_chunk().copied();
        if position != current {
            check_column(current, &records, blocks, upgrades, report);
            records.clear();
            current = position;
        }
        records.push((key.to_vec(), value.to_vec()));
        Ok(())
    })?;
    check_column(current, &records, blocks, upgrades, report);
    Ok(())
}

fn check_column(
    position: Option<[u8; POSITION_BYTES]>,
    records: &[StoredRecord],
    blocks: &BlockPalette,
    upgrades: &BlockUpgrades,
    report: &mut ImportReport,
) {
    let Some([a, b, c, d, e, f, g, h]) = position else {
        return;
    };
    let position = [[a, b, c, d], [e, f, g, h]].map(i32::from_le_bytes);
    let records = records
        .iter()
        .map(|(key, value)| (key.as_slice(), value.as_slice()));
    match Column::from_disk(position, 0, blocks, upgrades, records) {
        Ok(Some(column)) => {
            report.columns += 1;
            for name in column.unknown_blocks() {
                if let Some(columns) = report.unknown_blocks.get_mut(name) {
                    *columns += 1;
                } else if report.unknown_blocks.len() < MAX_REPORTED_BLOCKS {
                    report.unknown_blocks.insert(name.to_owned(), 1);
                }
            }
        }
        Ok(None) => {}
        Err(DiskError::UnsupportedChunkVersion(_) | DiskError::MissingVersion) => {
            report.outdated += 1;
        }
        Err(err) => *report.unreadable.entry(err.to_string()).or_default() += 1,
    }
}
