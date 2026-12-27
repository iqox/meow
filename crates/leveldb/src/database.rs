use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::block::{MAX_SEQUENCE, MAX_USER_KEY_BYTES};
use crate::cache::ReadCache;
use crate::error::LevelDbError;
use crate::log::{LogWriter, encode_batch};
use crate::manifest::VersionEdit;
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
        };
        if needs_cleanup {
            db.maybe_compact()?;
            cleanup_unused_files(
                &db.folder,
                manifest_number,
                db.version.log_number,
                &db.version.live_table_numbers(),
            );
        }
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
        if self.mem_bytes >= MEMTABLE_BYTES
            && let Err(err) = self.flush_and_compact()
        {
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
        if !self.memtable.is_empty()
            && let Err(err) = self.flush_memtable()
        {
            self.failed = true;
            return Err(err);
        }
        if !self.version.has_any_tables() {
            return Ok(());
        }
        let mut next_file = self.version.next_file;
        let (target_level, added) = compact_all_levels(
            &self.folder,
            &self.version.levels,
            &self.cache,
            &mut next_file,
        )?;
        let mut removed = Vec::new();
        for (level, tables) in self.version.levels.iter().enumerate() {
            for table in tables {
                removed.push((level, table.number));
            }
        }
        let edit = VersionEdit {
            log_number: Some(self.version.log_number),
            previous_log: Some(0),
            next_file: Some(next_file),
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

    fn flush_and_compact(&mut self) -> Result<(), LevelDbError> {
        self.flush_memtable()?;
        self.maybe_compact()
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

    fn maybe_compact(&mut self) -> Result<(), LevelDbError> {
        while let Some(level) = self.version.level_to_compact() {
            let Some(plan) = self.version.pick_compaction(level) else {
                break;
            };
            let mut next_file = self.version.next_file;
            let added = compact_plan(
                &self.folder,
                &plan,
                &self.version,
                &self.cache,
                &mut next_file,
            )?;
            let mut removed = Vec::with_capacity(plan.low.len() + plan.high.len());
            for entry in &plan.low {
                removed.push((plan.level, entry.number));
            }
            for entry in &plan.high {
                removed.push((plan.level + 1, entry.number));
            }
            let edit = VersionEdit {
                log_number: Some(self.version.log_number),
                previous_log: Some(0),
                next_file: Some(next_file),
                last_sequence: Some(self.version.last_sequence),
                compactions: plan.pointer.into_iter().collect(),
                removed,
                added,
                ..VersionEdit::default()
            };
            self.commit_edit(&edit)?;
        }
        Ok(())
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
