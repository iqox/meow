use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::Path;

use crate::block::{BlockCursor, InternalKey};
use crate::cache::ReadCache;
use crate::database::{MAX_BATCH_BYTES, MAX_KEY_BYTES, MAX_VALUE_BYTES};
use crate::error::{Damage, LevelDbError};
use crate::log::{LogWriter, finished_records, operations, recovered_records};
use crate::manifest::{LoadedManifest, VersionEdit};
use crate::merge::{MemTable, write_memtable};
use crate::snapshot::{parse_current, read as read_bounded};
use crate::table::OpenedTable;
use crate::version::{TableEntry, Version};

const MAX_LOG_FILE_BYTES: u64 = (MAX_BATCH_BYTES + 32 * 1024 * 1024) as u64;
const CURRENT_NAME: &str = "CURRENT";
const LOCK_NAME: &str = "LOCK";
const MANIFEST_PREFIX: &str = "MANIFEST-";
const HIGHEST_FILE_NUMBER: u64 = u64::MAX / 2;

pub(crate) struct OpenedState {
    pub(crate) lock: File,
    pub(crate) cache: ReadCache,
    pub(crate) version: Version,
    pub(crate) manifest_number: u64,
    pub(crate) manifest_writer: LogWriter,
    pub(crate) log_writer: LogWriter,
    pub(crate) needs_cleanup: bool,
}

pub(crate) fn open_state(folder: &Path, cache_bytes: usize) -> Result<OpenedState, LevelDbError> {
    fs::create_dir_all(folder).map_err(|s| LevelDbError::file(folder.display().to_string(), s))?;
    let lock = acquire_lock(folder)?;
    let names = list_dir(folder)?;
    if !names.iter().any(|n| n == CURRENT_NAME) {
        if names.iter().any(|name| holds_records(folder, name)) {
            return Err(Damage::Current.of(CURRENT_NAME));
        }
        return initialize_new(folder, cache_bytes, lock);
    }
    recover_existing(folder, cache_bytes, lock, &names)
}

pub(crate) fn check_on_disk(folder: &Path) -> Result<(), LevelDbError> {
    let current = read_bounded(folder, CURRENT_NAME)?;
    let (manifest_name, _) = parse_current(&current)?;
    let manifest_bytes = read_bounded(folder, &manifest_name)?;
    let loaded = LoadedManifest::read(&manifest_bytes).map_err(|d| d.of(&manifest_name))?;
    let version = Version::from_loaded(folder, loaded, &manifest_name)?;
    for tables in &version.levels {
        for entry in tables {
            verify_table_contents(entry)?;
        }
    }
    Ok(())
}

fn initialize_new(
    folder: &Path,
    cache_bytes: usize,
    lock: File,
) -> Result<OpenedState, LevelDbError> {
    let manifest_number = 1_u64;
    let log_number = 2_u64;
    let version = Version::empty(log_number, 3);
    let log_writer = LogWriter::create(folder, format!("{log_number:06}.log"))?;
    log_writer.sync_all()?;
    let manifest_name = format!("{MANIFEST_PREFIX}{manifest_number:06}");
    let mut manifest_writer = LogWriter::create(folder, manifest_name.clone())?;
    manifest_writer.append(&version.snapshot_edit().encode())?;
    manifest_writer.sync_all()?;
    sync_folder(folder)?;
    write_current(folder, manifest_number, &manifest_name)?;
    Ok(OpenedState {
        lock,
        cache: ReadCache::new(cache_bytes),
        version,
        manifest_number,
        manifest_writer,
        log_writer,
        needs_cleanup: false,
    })
}

fn recover_existing(
    folder: &Path,
    cache_bytes: usize,
    lock: File,
    names: &[String],
) -> Result<OpenedState, LevelDbError> {
    let current = read_bounded(folder, CURRENT_NAME)?;
    let (manifest_name, old_manifest_num) = parse_current(&current)?;
    let manifest_bytes = read_bounded(folder, &manifest_name)?;
    let loaded = LoadedManifest::read(&manifest_bytes).map_err(|d| d.of(&manifest_name))?;
    let mut max_seen_num = old_manifest_num;
    let mut logs_to_replay: Vec<(u64, String)> = Vec::new();
    for name in names {
        if let Some(num) = parse_numbered_file(name) {
            max_seen_num = max_seen_num.max(num);
        }
        if let Some(digits) = name.strip_suffix(".log")
            && let Ok(num) = digits.parse::<u64>()
            && loaded.uses_log(num)
        {
            logs_to_replay.push((num, name.clone()));
        }
    }
    logs_to_replay.sort_by_key(|(num, _)| *num);
    let has_first_log = logs_to_replay
        .iter()
        .any(|(number, _)| *number == loaded.log_number);
    if loaded.is_cut && !has_first_log {
        return Err(Damage::Incomplete.of(&manifest_name));
    }
    let mut version = Version::from_loaded(folder, loaded, &manifest_name)?;
    version.next_file = version.next_file.max(max_seen_num.saturating_add(1));
    if version.next_file > HIGHEST_FILE_NUMBER {
        return Err(LevelDbError::NoFileNumbers);
    }
    let replayed = replay_logs(folder, &logs_to_replay, &mut version.last_sequence)?;
    let mut cache = ReadCache::new(cache_bytes);
    if !replayed.is_empty() {
        let table_num = version.next_file;
        version.next_file += 1;
        if let Some(spec) = write_memtable(folder, table_num, &replayed)? {
            let edit = VersionEdit {
                next_file: Some(version.next_file),
                last_sequence: Some(version.last_sequence),
                added: vec![spec],
                ..VersionEdit::default()
            };
            version.apply(folder, &edit, &mut cache);
        }
    }
    let manifest_number = version.next_file;
    let new_log_number = manifest_number + 1;
    version.next_file = new_log_number + 1;
    version.log_number = new_log_number;
    let log_writer = LogWriter::create(folder, format!("{new_log_number:06}.log"))?;
    log_writer.sync_all()?;
    let new_manifest_name = format!("{MANIFEST_PREFIX}{manifest_number:06}");
    let mut manifest_writer = LogWriter::create(folder, new_manifest_name.clone())?;
    manifest_writer.append(&version.snapshot_edit().encode())?;
    manifest_writer.sync_all()?;
    sync_folder(folder)?;
    write_current(folder, manifest_number, &new_manifest_name)?;
    Ok(OpenedState {
        lock,
        cache,
        version,
        manifest_number,
        manifest_writer,
        log_writer,
        needs_cleanup: true,
    })
}

fn replay_logs(
    folder: &Path,
    logs: &[(u64, String)],
    last_sequence: &mut u64,
) -> Result<MemTable, LevelDbError> {
    let mut replayed: MemTable = BTreeMap::new();
    let mut contents = Vec::with_capacity(logs.len());
    for (_, log_name) in logs {
        contents.push((log_name, read_log_file(folder, log_name)?));
    }
    while contents.last().is_some_and(|(_, bytes)| bytes.is_empty()) {
        contents.pop();
    }
    let count = contents.len();
    for (idx, (log_name, bytes)) in contents.into_iter().enumerate() {
        let batches = if idx + 1 == count {
            recovered_records(&bytes).map(|(batches, _)| batches)
        } else {
            finished_records(&bytes)
        }
        .map_err(|d| d.of(log_name))?;
        for batch in batches {
            for (key, sequence, value) in operations(&batch).map_err(|d| d.of(log_name))? {
                if key.len() > MAX_KEY_BYTES {
                    return Err(Damage::KeySize.of(log_name));
                }
                if let Some(val) = value
                    && val.len() > MAX_VALUE_BYTES
                {
                    return Err(Damage::BlockSize.of(log_name));
                }
                *last_sequence = (*last_sequence).max(sequence);
                if replayed
                    .get(key)
                    .is_none_or(|(known, _)| sequence >= *known)
                {
                    replayed.insert(key.to_vec(), (sequence, value.map(<[u8]>::to_vec)));
                }
            }
        }
    }
    Ok(replayed)
}

fn verify_table_contents(entry: &TableEntry) -> Result<(), LevelDbError> {
    let name = entry.file_name();
    let opened = OpenedTable::open(name.clone(), &entry.path)?;
    let mut first: Option<InternalKey> = None;
    let mut prev: Option<InternalKey> = None;
    for (_, handle) in opened.index() {
        let raw = opened.read_block(*handle)?;
        let mut cursor = BlockCursor::new(name.clone(), raw)?;
        while let Some((user_key, tag, _)) = cursor.next_entry()? {
            let key = InternalKey::from_parts(user_key.to_vec(), tag);
            if let Some(previous) = &prev
                && key <= *previous
            {
                return Err(Damage::LevelOrder.of(&name));
            }
            if first.is_none() {
                first = Some(key.clone());
            }
            prev = Some(key);
        }
    }
    let (Some(smallest), Some(largest)) = (first, prev) else {
        return Err(Damage::Incomplete.of(&name));
    };
    if smallest != entry.smallest || largest != entry.largest {
        return Err(Damage::LevelOrder.of(&name));
    }
    Ok(())
}

fn acquire_lock(folder: &Path) -> Result<File, LevelDbError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(LOCK_NAME))
        .map_err(|s| LevelDbError::file(LOCK_NAME, s))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(LevelDbError::Locked),
        Err(TryLockError::Error(source)) => Err(LevelDbError::file(LOCK_NAME, source)),
    }
}

fn write_current(folder: &Path, number: u64, manifest_name: &str) -> Result<(), LevelDbError> {
    let temp_name = format!("{number:06}.dbtmp");
    let temp_path = folder.join(&temp_name);
    let content = format!("{manifest_name}\n");
    {
        let mut file = File::create(&temp_path).map_err(|s| LevelDbError::file(&temp_name, s))?;
        file.write_all(content.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|s| LevelDbError::file(&temp_name, s))?;
    }
    if let Err(err) = fs::rename(&temp_path, folder.join(CURRENT_NAME)) {
        let _ = fs::remove_file(&temp_path);
        return Err(LevelDbError::file(CURRENT_NAME, err));
    }
    sync_folder(folder)
}

fn list_dir(folder: &Path) -> Result<Vec<String>, LevelDbError> {
    let read = || -> io::Result<Vec<String>> {
        fs::read_dir(folder)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    };
    read().map_err(|s| LevelDbError::file(folder.display().to_string(), s))
}

fn read_log_file(folder: &Path, name: &str) -> Result<Vec<u8>, LevelDbError> {
    let file = File::open(folder.join(name)).map_err(|s| LevelDbError::file(name, s))?;
    let len = file
        .metadata()
        .map_err(|s| LevelDbError::file(name, s))?
        .len();
    if len > MAX_LOG_FILE_BYTES {
        return Err(Damage::FileSize.of(name));
    }
    let cap = usize::try_from(len).map_err(|_| Damage::FileSize.of(name))?;
    let mut bytes = Vec::with_capacity(cap);
    file.take(MAX_LOG_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|s| LevelDbError::file(name, s))?;
    if bytes.len() as u64 > MAX_LOG_FILE_BYTES {
        return Err(Damage::FileSize.of(name));
    }
    Ok(bytes)
}

fn holds_records(folder: &Path, name: &str) -> bool {
    let is_empty = || fs::metadata(folder.join(name)).is_ok_and(|file| file.len() == 0);
    name.ends_with(".ldb") || name.ends_with(".sst") || (name.ends_with(".log") && !is_empty())
}

fn parse_numbered_file(name: &str) -> Option<u64> {
    if let Some(rest) = name.strip_prefix(MANIFEST_PREFIX) {
        return rest.parse().ok();
    }
    for suffix in [".ldb", ".sst", ".log", ".dbtmp"] {
        if let Some(rest) = name.strip_suffix(suffix) {
            return rest.parse().ok();
        }
    }
    None
}

pub(crate) fn cleanup_unused_files(
    folder: &Path,
    active_manifest: u64,
    active_log: u64,
    live_tables: &BTreeSet<u64>,
) {
    let Ok(names) = list_dir(folder) else {
        return;
    };
    for name in names {
        let remove = if let Some(rest) = name.strip_prefix(MANIFEST_PREFIX) {
            rest.parse::<u64>().is_ok_and(|n| n != active_manifest)
        } else if let Some(rest) = name.strip_suffix(".log") {
            rest.parse::<u64>().is_ok_and(|n| n != active_log)
        } else if let Some(rest) = name
            .strip_suffix(".ldb")
            .or_else(|| name.strip_suffix(".sst"))
        {
            rest.parse::<u64>().is_ok_and(|n| !live_tables.contains(&n))
        } else {
            name.ends_with(".dbtmp") || name.starts_with("CURRENT.")
        };
        if remove {
            let _ = fs::remove_file(folder.join(name));
        }
    }
}

#[cfg(unix)]
pub(crate) fn sync_folder(folder: &Path) -> Result<(), LevelDbError> {
    File::open(folder)
        .and_then(|file| file.sync_all())
        .map_err(|s| LevelDbError::file(folder.display().to_string(), s))
}

#[cfg(not(unix))]
pub(crate) fn sync_folder(_: &Path) -> Result<(), LevelDbError> {
    Ok(())
}
