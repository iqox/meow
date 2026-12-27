use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::fs;
use std::ops::Range;
use std::path::Path;

use crate::block::{DELETE, InternalKey, PUT};
use crate::cache::ReadCache;
pub(crate) use crate::cursor::MemTable;
use crate::cursor::{LevelCursor, MemCursor, Source, TableCursor};
use crate::database::Record;
use crate::error::LevelDbError;
use crate::manifest::TableSpec;
use crate::table_writer::TableWriter;
use crate::version::{
    CompactionPlan, LEVEL_COUNT, Levels, TARGET_TABLE_BYTES, is_in_deeper_level, level_limit_bytes,
};

type MergedEntry = (Vec<u8>, u64, Vec<u8>);

#[derive(Eq, PartialEq)]
struct HeapEntry {
    user_key: Vec<u8>,
    tag: u64,
    source: usize,
}

impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .user_key
            .cmp(&self.user_key)
            .then_with(|| self.tag.cmp(&other.tag))
            .then_with(|| other.source.cmp(&self.source))
    }
}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct MergeIter<'a> {
    sources: Vec<Source<'a>>,
    heap: BinaryHeap<HeapEntry>,
}

impl<'a> MergeIter<'a> {
    fn new(sources: Vec<Source<'a>>) -> Self {
        let mut heap = BinaryHeap::with_capacity(sources.len());
        for (index, source) in sources.iter().enumerate() {
            if let Some((user_key, tag, _)) = source.current() {
                heap.push(HeapEntry {
                    user_key: user_key.to_vec(),
                    tag,
                    source: index,
                });
            }
        }
        Self { sources, heap }
    }

    fn next_newest(&mut self) -> Result<Option<MergedEntry>, LevelDbError> {
        let Some(top) = self.heap.pop() else {
            return Ok(None);
        };
        let value = self
            .sources
            .get(top.source)
            .and_then(Source::current)
            .map(|(_, _, val)| val.to_vec())
            .unwrap_or_default();
        self.advance_and_push(top.source)?;
        while self
            .heap
            .peek()
            .is_some_and(|next| next.user_key == top.user_key)
        {
            let Some(older) = self.heap.pop() else {
                break;
            };
            self.advance_and_push(older.source)?;
        }
        Ok(Some((top.user_key, top.tag, value)))
    }

    fn advance_and_push(&mut self, index: usize) -> Result<(), LevelDbError> {
        if let Some(source) = self.sources.get_mut(index) {
            source.advance()?;
            if let Some((user_key, tag, _)) = source.current() {
                self.heap.push(HeapEntry {
                    user_key: user_key.to_vec(),
                    tag,
                    source: index,
                });
            }
        }
        Ok(())
    }
}

pub(crate) fn visit_live<E: From<LevelDbError>>(
    mem: &MemTable,
    levels: &Levels,
    cache: &RefCell<ReadCache>,
    first: Option<&[u8]>,
    last: Option<&[u8]>,
    use_block_cache: bool,
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<(), E>,
) -> Result<(), E> {
    if let (Some(lo), Some(hi)) = (first, last)
        && lo > hi
    {
        return Ok(());
    }
    let mut sources = Vec::new();
    if !mem.is_empty() {
        sources.push(Source::Mem(MemCursor::new(mem, first)));
    }
    for entry in &levels[0] {
        if first.is_some_and(|lo| entry.largest.user_key.as_slice() < lo) {
            continue;
        }
        if last.is_some_and(|hi| entry.smallest.user_key.as_slice() > hi) {
            continue;
        }
        let mut cursor = TableCursor::new(entry, cache, use_block_cache);
        cursor.seek(first)?;
        sources.push(Source::Table(cursor));
    }
    for tables in &levels[1..] {
        if !tables.is_empty() {
            let mut cursor = LevelCursor::new(tables, cache, use_block_cache);
            cursor.seek(first)?;
            sources.push(Source::Level(cursor));
        }
    }
    let mut merger = MergeIter::new(sources);
    while let Some((user_key, tag, value)) = merger.next_newest()? {
        if last.is_some_and(|hi| user_key.as_slice() > hi) {
            break;
        }
        if tag & 0xff == PUT {
            visit(&user_key, &value)?;
        }
    }
    Ok(())
}

pub(crate) fn range_live(
    mem: &MemTable,
    levels: &Levels,
    cache: &RefCell<ReadCache>,
    first: &[u8],
    last: &[u8],
) -> Result<Vec<Record>, LevelDbError> {
    let mut records = Vec::new();
    visit_live::<LevelDbError>(
        mem,
        levels,
        cache,
        Some(first),
        Some(last),
        true,
        |key, value| {
            records.push((key.to_vec(), value.to_vec()));
            Ok(())
        },
    )?;
    Ok(records)
}

pub(crate) fn write_memtable(
    folder: &Path,
    number: u64,
    mem: &MemTable,
) -> Result<Option<TableSpec>, LevelDbError> {
    if mem.is_empty() {
        return Ok(None);
    }
    let mut writer = TableWriter::create(folder, number)?;
    for (user_key, (seq, value)) in mem {
        let (kind, bytes): (u64, &[u8]) = match value {
            Some(val) => (PUT, val.as_slice()),
            None => (DELETE, &[]),
        };
        let key = InternalKey::new(user_key.clone(), *seq, kind);
        if let Err(err) = writer.add(&key, bytes) {
            writer.abort();
            return Err(err);
        }
    }
    writer.finish(0)
}

pub(crate) fn compact_plan(
    folder: &Path,
    plan: &CompactionPlan,
    levels: &Levels,
    files: Range<u64>,
) -> Result<Vec<TableSpec>, LevelDbError> {
    let cache = &RefCell::new(ReadCache::new(0));
    let target_level = plan.level + 1;
    let mut sources = Vec::new();
    if plan.level == 0 {
        for entry in &plan.low {
            let mut cursor = TableCursor::new(entry, cache, false);
            cursor.seek(None)?;
            sources.push(Source::Table(cursor));
        }
    } else {
        let mut cursor = LevelCursor::new(&plan.low, cache, false);
        cursor.seek(None)?;
        sources.push(Source::Level(cursor));
    }
    if !plan.high.is_empty() {
        let mut cursor = LevelCursor::new(&plan.high, cache, false);
        cursor.seek(None)?;
        sources.push(Source::Level(cursor));
    }
    write_merged_stream(
        folder,
        target_level,
        MergeIter::new(sources),
        files,
        |key| !is_in_deeper_level(levels, key, target_level),
    )
}

pub(crate) fn compact_all_levels(
    folder: &Path,
    levels: &Levels,
    cache: &RefCell<ReadCache>,
    files: Range<u64>,
) -> Result<(usize, Vec<TableSpec>), LevelDbError> {
    let mut sources = Vec::new();
    for entry in &levels[0] {
        let mut cursor = TableCursor::new(entry, cache, false);
        cursor.seek(None)?;
        sources.push(Source::Table(cursor));
    }
    for tables in &levels[1..] {
        if !tables.is_empty() {
            let mut cursor = LevelCursor::new(tables, cache, false);
            cursor.seek(None)?;
            sources.push(Source::Level(cursor));
        }
    }
    let mut specs = write_merged_stream(folder, 1, MergeIter::new(sources), files, |_| true)?;
    let total_bytes: u64 = specs.iter().map(|s| s.size).sum();
    let target_level = (1..LEVEL_COUNT)
        .find(|&lvl| lvl + 1 == LEVEL_COUNT || total_bytes <= level_limit_bytes(lvl))
        .unwrap_or(1);
    for spec in &mut specs {
        spec.level = target_level;
    }
    Ok((target_level, specs))
}

fn write_merged_stream(
    folder: &Path,
    target_level: usize,
    mut merger: MergeIter<'_>,
    mut files: Range<u64>,
    can_drop_deletion: impl Fn(&[u8]) -> bool,
) -> Result<Vec<TableSpec>, LevelDbError> {
    let mut written: Vec<TableSpec> = Vec::new();
    let mut current_writer: Option<TableWriter> = None;
    match pump_merged_stream(
        folder,
        target_level,
        &mut merger,
        &mut files,
        &can_drop_deletion,
        &mut written,
        &mut current_writer,
    ) {
        Ok(()) => Ok(written),
        Err(err) => {
            if let Some(writer) = current_writer.take() {
                writer.abort();
            }
            for spec in &written {
                let _ = fs::remove_file(folder.join(format!("{:06}.ldb", spec.number)));
            }
            Err(err)
        }
    }
}

fn pump_merged_stream(
    folder: &Path,
    target_level: usize,
    merger: &mut MergeIter<'_>,
    files: &mut Range<u64>,
    can_drop_deletion: &impl Fn(&[u8]) -> bool,
    written: &mut Vec<TableSpec>,
    current_writer: &mut Option<TableWriter>,
) -> Result<(), LevelDbError> {
    while let Some((user_key, tag, value)) = merger.next_newest()? {
        if tag & 0xff == DELETE && can_drop_deletion(&user_key) {
            continue;
        }
        if current_writer.is_none() {
            let Some(number) = files.next() else {
                return Err(LevelDbError::NoFileNumbers);
            };
            *current_writer = Some(TableWriter::create(folder, number)?);
        }
        if let Some(writer) = current_writer {
            let key = InternalKey::from_parts(user_key, tag);
            writer.add(&key, &value)?;
            if writer.approx_size() >= TARGET_TABLE_BYTES
                && !files.is_empty()
                && let Some(done) = current_writer.take()
                && let Some(spec) = done.finish(target_level)?
            {
                written.push(spec);
            }
        }
    }
    if let Some(done) = current_writer.take()
        && let Some(spec) = done.finish(target_level)?
    {
        written.push(spec);
    }
    Ok(())
}
