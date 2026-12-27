use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use crate::block::{InternalKey, MAX_SEQUENCE, MAX_USER_KEY_BYTES};
use crate::cache::ReadCache;
use crate::error::LevelDbError;
use crate::log::{LogWriter, encode_batch};
use crate::manifest::{TableSpec, VersionEdit};
use crate::merge::{
    MemTable, compact_all_levels, compact_plan, range_live, visit_live, write_memtable,
};
use crate::recovery::{check_on_disk, cleanup_unused_files, open_state, sync_folder};
use crate::version::{LEVEL_COUNT, TableEntry, Version, get_in_levels};

pub const MAX_KEY_BYTES: usize = MAX_USER_KEY_BYTES;
pub const MAX_VALUE_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_BATCH_BYTES: usize = 256 * 1024 * 1024;

pub type Record = (Vec<u8>, Vec<u8>);

const MEMTABLE_BYTES: usize = 4 * 1024 * 1024;
const MOST_NEW_TABLES: usize = 12;

pub struct View {
    memtable: Arc<MemTable>,
    cache: RefCell<ReadCache>,
    levels: [Vec<Arc<TableEntry>>; LEVEL_COUNT],
}

impl View {
    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, LevelDbError> {
        if let Some((_, value)) = self.memtable.get(key) {
            return Ok(value.clone());
        }
        get_in_levels(&self.levels, key, &mut self.cache.borrow_mut())
    }

    pub fn range(&self, first: &[u8], last: &[u8]) -> Result<Vec<Record>, LevelDbError> {
        range_live(&self.memtable, &self.levels, &self.cache, first, last)
    }

    pub fn visit<E: From<LevelDbError>>(
        &self,
        visit: impl FnMut(&[u8], &[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        visit_live(
            &self.memtable,
            &self.levels,
            &self.cache,
            None,
            None,
            false,
            visit,
        )
    }
}

pub struct Database {
    folder: PathBuf,
    _lock: File,
    memtable: Arc<MemTable>,
    mem_bytes: usize,
    cache: RefCell<ReadCache>,
    cache_bytes: usize,
    version: Version,
    manifest_writer: LogWriter,
    log_writer: LogWriter,
    failed: bool,
    merge: Option<Merge>,
}

struct Merge {
    level: usize,
    low: Vec<u64>,
    high: Vec<u64>,
    pointer: Option<(usize, InternalKey)>,
    work: JoinHandle<Result<Vec<TableSpec>, LevelDbError>>,
}

impl Database {
    pub fn open(folder: &Path, cache_bytes: usize) -> Result<Self, LevelDbError> {
        let state = open_state(folder, cache_bytes)?;
        let manifest_number = state.manifest_number;
        let needs_cleanup = state.needs_cleanup;
        let mut db = Self {
            folder: folder.to_owned(),
            _lock: state.lock,
            memtable: Arc::new(BTreeMap::new()),
            mem_bytes: 0,
            cache: RefCell::new(state.cache),
            cache_bytes,
            version: state.version,
            manifest_writer: state.manifest_writer,
            log_writer: state.log_writer,
            failed: false,
            merge: None,
        };
        if needs_cleanup {
            cleanup_unused_files(
                &db.folder,
                manifest_number,
                db.version.log_number,
                &db.version.live_table_numbers(),
            );
        }
        db.start_merge()?;
        Ok(db)
    }

    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, LevelDbError> {
        if let Some((_, value)) = self.memtable.get(key) {
            return Ok(value.clone());
        }
        self.version.get(key, &mut self.cache.borrow_mut())
    }

    pub fn range(&self, first: &[u8], last: &[u8]) -> Result<Vec<Record>, LevelDbError> {
        range_live(
            &self.memtable,
            &self.version.levels,
            &self.cache,
            first,
            last,
        )
    }

    pub fn write(&mut self, batch: &[(Vec<u8>, Option<Vec<u8>>)]) -> Result<(), LevelDbError> {
        if self.failed {
            return Err(LevelDbError::WriteFailed);
        }
        let first_sequence = self.version.last_sequence.saturating_add(1);
        let encoded = encode_batch(
            first_sequence,
            batch,
            MAX_KEY_BYTES,
            MAX_VALUE_BYTES,
            MAX_BATCH_BYTES,
        )?;
        if batch.is_empty() {
            return Ok(());
        }
        let Some(new_last_sequence) = self
            .version
            .last_sequence
            .checked_add(batch.len() as u64)
            .filter(|&seq| seq <= MAX_SEQUENCE)
        else {
            return Err(LevelDbError::BatchTooLarge(batch.len()));
        };
        if let Err(err) = self
            .log_writer
            .append(&encoded)
            .and_then(|()| self.log_writer.sync_data())
        {
            self.failed = true;
            return Err(err);
        }
        let map = Arc::make_mut(&mut self.memtable);
        for (offset, (key, value)) in batch.iter().enumerate() {
            let seq = first_sequence + offset as u64;
            let entry_bytes = key.len() + 8 + value.as_ref().map_or(0, Vec::len);
            self.mem_bytes = self.mem_bytes.saturating_add(entry_bytes);
            map.insert(key.clone(), (seq, value.clone()));
        }
        self.version.last_sequence = new_last_sequence;
        if let Err(err) = self.keep_order() {
            self.failed = true;
            return Err(err);
        }
        Ok(())
    }

    pub fn view(&self) -> View {
        let shared_cache = self.cache.borrow().share_for_view(self.cache_bytes);
        View {
            memtable: Arc::clone(&self.memtable),
            cache: RefCell::new(shared_cache),
            levels: self.version.levels.clone(),
        }
    }

    pub fn compact(&mut self) -> Result<(), LevelDbError> {
        if self.failed {
            return Err(LevelDbError::WriteFailed);
        }
        if let Err(err) = self.finish_merge().and_then(|()| self.flush_memtable()) {
            self.failed = true;
            return Err(err);
        }
        if !self.version.has_any_tables() {
            return Ok(());
        }
        let tables = self.version.levels.iter().flatten();
        let bytes = tables.map(|table| table.size).sum();
        let files = self.version.reserve_files(bytes);
        let (target_level, added) =
            compact_all_levels(&self.folder, &self.version.levels, &self.cache, files)?;
        let mut removed = Vec::new();
        for (level, tables) in self.version.levels.iter().enumerate() {
            for table in tables {
                removed.push((level, table.number));
            }
        }
        let edit = VersionEdit {
            log_number: Some(self.version.log_number),
            previous_log: Some(0),
            next_file: Some(self.version.next_file),
            last_sequence: Some(self.version.last_sequence),
            compactions: added
                .last()
                .map(|last| vec![(target_level, last.largest.clone())])
                .unwrap_or_default(),
            removed,
            added,
            ..VersionEdit::default()
        };
        if let Err(err) = self.commit_edit(&edit) {
            self.failed = true;
            return Err(err);
        }
        Ok(())
    }

    pub fn check(&self) -> Result<(), LevelDbError> {
        check_on_disk(&self.folder)
    }

    fn keep_order(&mut self) -> Result<(), LevelDbError> {
        if self.mem_bytes >= MEMTABLE_BYTES {
            self.flush_memtable()?;
        }
        let is_far_behind = self.version.levels[0].len() >= MOST_NEW_TABLES;
        let is_finished = |merge: &Merge| merge.work.is_finished();
        if is_far_behind || self.merge.as_ref().is_some_and(is_finished) {
            self.finish_merge()?;
        }
        self.start_merge()
    }

    fn flush_memtable(&mut self) -> Result<(), LevelDbError> {
        if self.memtable.is_empty() {
            self.mem_bytes = 0;
            return Ok(());
        }
        let table_num = self.version.next_file;
        let new_log_num = table_num + 1;
        let next_file = new_log_num + 1;
        let built = write_memtable(&self.folder, table_num, &self.memtable)?;
        let new_log_name = format!("{new_log_num:06}.log");
        let new_log = LogWriter::create(&self.folder, new_log_name)?;
        new_log.sync_all()?;
        let old_log_num = self.version.log_number;
        let edit = VersionEdit {
            log_number: Some(new_log_num),
            previous_log: Some(0),
            next_file: Some(next_file),
            last_sequence: Some(self.version.last_sequence),
            added: built.into_iter().collect(),
            ..VersionEdit::default()
        };
        self.commit_edit(&edit)?;
        self.log_writer = new_log;
        self.memtable = Arc::new(BTreeMap::new());
        self.mem_bytes = 0;
        let _ = fs::remove_file(self.folder.join(format!("{old_log_num:06}.log")));
        Ok(())
    }

    fn start_merge(&mut self) -> Result<(), LevelDbError> {
        if self.merge.is_some() {
            return Ok(());
        }
        let level = self.version.level_to_compact();
        let Some(plan) = level.and_then(|level| self.version.pick_compaction(level)) else {
            return Ok(());
        };
        let files = self.version.reserve_files(plan.bytes());
        let numbers =
            |tables: &[Arc<TableEntry>]| tables.iter().map(|table| table.number).collect();
        let (level, low, high) = (plan.level, numbers(&plan.low), numbers(&plan.high));
        let pointer = plan.pointer.clone();
        let folder = self.folder.clone();
        let levels = self.version.levels.clone();
        let work = thread::Builder::new()
            .name("leveldb-merge".to_owned())
            .spawn(move || compact_plan(&folder, &plan, &levels, files))
            .map_err(|err| LevelDbError::file("the thread that merges tables", err))?;
        self.merge = Some(Merge {
            level,
            low,
            high,
            pointer,
            work,
        });
        Ok(())
    }

    fn finish_merge(&mut self) -> Result<(), LevelDbError> {
        let Some(merge) = self.merge.take() else {
            return Ok(());
        };
        let added = merge
            .work
            .join()
            .map_err(|_| LevelDbError::MergeStopped)??;
        let low = merge.low.into_iter().map(|table| (merge.level, table));
        let high = merge.high.into_iter().map(|table| (merge.level + 1, table));
        let edit = VersionEdit {
            log_number: Some(self.version.log_number),
            previous_log: Some(0),
            next_file: Some(self.version.next_file),
            compactions: merge.pointer.into_iter().collect(),
            removed: low.chain(high).collect(),
            added,
            ..VersionEdit::default()
        };
        self.commit_edit(&edit)
    }

    fn commit_edit(&mut self, edit: &VersionEdit) -> Result<(), LevelDbError> {
        sync_folder(&self.folder)?;
        self.manifest_writer.append(&edit.encode())?;
        self.manifest_writer.sync_data()?;
        self.version
            .apply(&self.folder, edit, &mut self.cache.borrow_mut());
        Ok(())
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        let _ = self.finish_merge();
    }
}
