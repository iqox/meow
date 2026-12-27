use std::collections::BTreeSet;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::block::{InternalKey, PUT};
use crate::cache::ReadCache;
use crate::error::{Damage, LevelDbError};
use crate::manifest::{LoadedManifest, TableSpec, VersionEdit};
use crate::snapshot::table_name;

pub(crate) const LEVEL_COUNT: usize = 7;
pub(crate) const TARGET_TABLE_BYTES: u64 = 2 * 1024 * 1024;
const L0_COMPACTION_TABLES: usize = 4;

pub(crate) fn level_limit_bytes(level: usize) -> u64 {
    10_u64.pow(level as u32) * 1024 * 1024
}

pub(crate) type Levels = [Vec<Arc<TableEntry>>; LEVEL_COUNT];

pub(crate) struct TableEntry {
    pub(crate) number: u64,
    pub(crate) size: u64,
    pub(crate) smallest: InternalKey,
    pub(crate) largest: InternalKey,
    pub(crate) path: PathBuf,
    obsolete: AtomicBool,
}

impl TableEntry {
    pub(crate) fn from_spec(folder: &Path, spec: &TableSpec) -> Self {
        let name = table_name(folder, spec.number);
        Self {
            number: spec.number,
            size: spec.size,
            smallest: spec.smallest.clone(),
            largest: spec.largest.clone(),
            path: folder.join(name),
            obsolete: AtomicBool::new(false),
        }
    }

    pub(crate) fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{:06}.ldb", self.number))
    }

    pub(crate) fn mark_obsolete(&self) {
        self.obsolete.store(true, Ordering::Release);
    }
}

impl Drop for TableEntry {
    fn drop(&mut self) {
        if self.obsolete.load(Ordering::Acquire) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(crate) struct CompactionPlan {
    pub(crate) level: usize,
    pub(crate) low: Vec<Arc<TableEntry>>,
    pub(crate) high: Vec<Arc<TableEntry>>,
    pub(crate) pointer: Option<(usize, InternalKey)>,
}

impl CompactionPlan {
    pub(crate) fn bytes(&self) -> u64 {
        let tables = self.low.iter().chain(&self.high);
        tables.map(|table| table.size).sum()
    }
}

pub(crate) struct Version {
    pub(crate) levels: Levels,
    pub(crate) compactions: [Option<InternalKey>; LEVEL_COUNT],
    pub(crate) log_number: u64,
    pub(crate) next_file: u64,
    pub(crate) last_sequence: u64,
}

impl Version {
    pub(crate) fn empty(log_number: u64, next_file: u64) -> Self {
        Self {
            levels: Default::default(),
            compactions: Default::default(),
            log_number,
            next_file,
            last_sequence: 0,
        }
    }

    pub(crate) fn from_loaded(
        folder: &Path,
        loaded: LoadedManifest,
        manifest_name: &str,
    ) -> Result<Self, LevelDbError> {
        let mut levels: Levels = Default::default();
        let mut next_file = loaded
            .next_file
            .max(loaded.log_number.saturating_add(1))
            .max(loaded.previous_log.saturating_add(1));
        for spec in &loaded.tables {
            let entry = TableEntry::from_spec(folder, spec);
            let _ =
                fs::metadata(&entry.path).map_err(|s| LevelDbError::file(entry.file_name(), s))?;
            next_file = next_file.max(spec.number.saturating_add(1));
            levels[spec.level].push(Arc::new(entry));
        }
        levels[0].sort_by_key(|t| t.number);
        for tables in &mut levels[1..] {
            tables.sort_by(|a, b| a.smallest.cmp(&b.smallest));
        }
        let version = Self {
            levels,
            compactions: loaded.compactions,
            log_number: loaded.log_number,
            next_file,
            last_sequence: loaded.last_sequence,
        };
        version
            .check_levels()
            .map_err(|damage| damage.of(manifest_name))?;
        Ok(version)
    }

    pub(crate) fn snapshot_edit(&self) -> VersionEdit {
        let mut edit = VersionEdit {
            comparator: true,
            log_number: Some(self.log_number),
            previous_log: Some(0),
            next_file: Some(self.next_file),
            last_sequence: Some(self.last_sequence),
            ..VersionEdit::default()
        };
        for (level, pointer) in self.compactions.iter().enumerate() {
            if let Some(key) = pointer {
                edit.compactions.push((level, key.clone()));
            }
        }
        for (level, tables) in self.levels.iter().enumerate() {
            for table in tables {
                edit.added.push(TableSpec {
                    level,
                    number: table.number,
                    size: table.size,
                    smallest: table.smallest.clone(),
                    largest: table.largest.clone(),
                });
            }
        }
        edit
    }

    pub(crate) fn apply(&mut self, folder: &Path, edit: &VersionEdit, cache: &mut ReadCache) {
        if let Some(log_number) = edit.log_number {
            self.log_number = log_number;
        }
        if let Some(next_file) = edit.next_file {
            self.next_file = self.next_file.max(next_file);
        }
        if let Some(last_sequence) = edit.last_sequence {
            self.last_sequence = self.last_sequence.max(last_sequence);
        }
        for (level, key) in &edit.compactions {
            if *level < LEVEL_COUNT {
                self.compactions[*level] = Some(key.clone());
            }
        }
        let moved: BTreeSet<u64> = edit.added.iter().map(|s| s.number).collect();
        for &(level, number) in &edit.removed {
            if level < LEVEL_COUNT {
                self.levels[level].retain(|entry| {
                    if entry.number == number {
                        if !moved.contains(&number) {
                            cache.evict_table(number);
                            entry.mark_obsolete();
                        }
                        false
                    } else {
                        true
                    }
                });
            }
        }
        for spec in &edit.added {
            if spec.level < LEVEL_COUNT {
                self.levels[spec.level].push(Arc::new(TableEntry::from_spec(folder, spec)));
            }
        }
        self.levels[0].sort_by_key(|t| t.number);
        for tables in &mut self.levels[1..] {
            tables.sort_by(|a, b| a.smallest.cmp(&b.smallest));
        }
    }

    pub(crate) fn get(
        &self,
        user_key: &[u8],
        cache: &mut ReadCache,
    ) -> Result<Option<Vec<u8>>, LevelDbError> {
        get_in_levels(&self.levels, user_key, cache)
    }

    pub(crate) fn level_to_compact(&self) -> Option<usize> {
        if self.levels[0].len() >= L0_COMPACTION_TABLES {
            return Some(0);
        }
        for (level, tables) in self.levels.iter().enumerate().take(LEVEL_COUNT - 1).skip(1) {
            let bytes: u64 = tables.iter().map(|t| t.size).sum();
            if bytes > level_limit_bytes(level) {
                return Some(level);
            }
        }
        None
    }

    pub(crate) fn reserve_files(&mut self, bytes: u64) -> Range<u64> {
        let first = self.next_file;
        self.next_file += 4 * (bytes / TARGET_TABLE_BYTES) + 16;
        first..self.next_file
    }

    pub(crate) fn pick_compaction(&self, level: usize) -> Option<CompactionPlan> {
        if level + 1 >= LEVEL_COUNT || self.levels[level].is_empty() {
            return None;
        }
        let (low, pointer) = if level == 0 {
            (self.levels[0].clone(), None)
        } else {
            let tables = &self.levels[level];
            let pointer = self.compactions[level].as_ref();
            let picked = tables
                .iter()
                .position(|table| pointer.is_none_or(|pointer| table.largest > *pointer))
                .unwrap_or(0);
            let low = with_shared_keys(tables, picked..picked + 1);
            let largest = low.last()?.largest.clone();
            (low, Some((level, largest)))
        };
        let min_user = low.iter().map(|t| t.smallest.user_key.as_slice()).min()?;
        let max_user = low.iter().map(|t| t.largest.user_key.as_slice()).max()?;
        let below = &self.levels[level + 1];
        let first = below.partition_point(|t| t.largest.user_key.as_slice() < min_user);
        let end = below.partition_point(|t| t.smallest.user_key.as_slice() <= max_user);
        let high = with_shared_keys(below, first..end);
        Some(CompactionPlan {
            level,
            low,
            high,
            pointer,
        })
    }

    pub(crate) fn check_levels(&self) -> Result<(), Damage> {
        for tables in &self.levels {
            for table in tables {
                if table.smallest > table.largest {
                    return Err(Damage::LevelOrder);
                }
            }
        }
        for tables in &self.levels[1..] {
            for pair in tables.windows(2) {
                if let [left, right] = pair
                    && left.largest >= right.smallest
                {
                    return Err(Damage::LevelOrder);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn live_table_numbers(&self) -> BTreeSet<u64> {
        self.levels
            .iter()
            .flat_map(|tables| tables.iter().map(|t| t.number))
            .collect()
    }

    pub(crate) fn has_any_tables(&self) -> bool {
        self.levels.iter().any(|tables| !tables.is_empty())
    }
}

fn with_shared_keys(tables: &[Arc<TableEntry>], picked: Range<usize>) -> Vec<Arc<TableEntry>> {
    if picked.is_empty() {
        return Vec::new();
    }
    let share = |pair: &[Arc<TableEntry>]| match pair {
        [left, right] => left.largest.user_key == right.smallest.user_key,
        _ => false,
    };
    let Range { mut start, mut end } = picked;
    while start > 0 && tables.get(start - 1..=start).is_some_and(share) {
        start -= 1;
    }
    while tables.get(end - 1..=end).is_some_and(share) {
        end += 1;
    }
    tables.get(start..end).unwrap_or_default().to_vec()
}

pub(crate) fn is_in_deeper_level(levels: &Levels, user_key: &[u8], level: usize) -> bool {
    levels.iter().skip(level + 1).any(|tables| {
        let at = tables.partition_point(|table| table.largest.user_key.as_slice() < user_key);
        tables
            .get(at)
            .is_some_and(|table| table.smallest.user_key.as_slice() <= user_key)
    })
}

pub(crate) fn get_in_levels(
    levels: &Levels,
    user_key: &[u8],
    cache: &mut ReadCache,
) -> Result<Option<Vec<u8>>, LevelDbError> {
    let mut newest_l0: Option<(u64, Vec<u8>)> = None;
    for table in &levels[0] {
        if user_key >= table.smallest.user_key.as_slice()
            && user_key <= table.largest.user_key.as_slice()
            && let Some((tag, value)) = cache.get_in_table(table, user_key)?
            && newest_l0.as_ref().is_none_or(|(best, _)| tag > *best)
        {
            newest_l0 = Some((tag, value));
        }
    }
    if let Some((tag, value)) = newest_l0 {
        return Ok((tag & 0xff == PUT).then_some(value));
    }
    for tables in &levels[1..] {
        let pos = tables.partition_point(|t| t.largest.user_key.as_slice() < user_key);
        if let Some(table) = tables.get(pos)
            && user_key >= table.smallest.user_key.as_slice()
            && let Some((tag, value)) = cache.get_in_table(table, user_key)?
        {
            return Ok((tag & 0xff == PUT).then_some(value));
        }
    }
    Ok(None)
}
