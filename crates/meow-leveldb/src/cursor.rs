use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::Arc;

use crate::block::{BlockCursor, DELETE, PUT};
use crate::cache::ReadCache;
use crate::error::LevelDbError;
use crate::table::OpenedTable;
use crate::version::TableEntry;

pub(crate) type MemTable = BTreeMap<Vec<u8>, (u64, Option<Vec<u8>>)>;

pub(crate) struct MemCursor<'a> {
    iter: std::collections::btree_map::Range<'a, Vec<u8>, (u64, Option<Vec<u8>>)>,
    current: Option<(&'a [u8], u64, &'a [u8])>,
}

impl<'a> MemCursor<'a> {
    pub(crate) fn new(map: &'a MemTable, first: Option<&[u8]>) -> Self {
        let iter = match first {
            Some(key) => map.range::<[u8], _>((Bound::Included(key), Bound::<&[u8]>::Unbounded)),
            None => map.range::<[u8], _>((Bound::<&[u8]>::Unbounded, Bound::<&[u8]>::Unbounded)),
        };
        let mut cursor = Self {
            iter,
            current: None,
        };
        cursor.step();
        cursor
    }

    pub(crate) fn step(&mut self) {
        self.current = self.iter.next().map(|(key, (seq, value))| {
            let (kind, bytes): (u64, &'a [u8]) = match value {
                Some(val) => (PUT, val.as_slice()),
                None => (DELETE, &[]),
            };
            (key.as_slice(), (*seq << 8) | kind, bytes)
        });
    }
}

pub(crate) struct TableCursor<'a> {
    entry: &'a TableEntry,
    cache: &'a RefCell<ReadCache>,
    use_block_cache: bool,
    table: Option<Arc<OpenedTable>>,
    block_index: usize,
    block: Option<BlockCursor>,
}

impl<'a> TableCursor<'a> {
    pub(crate) fn new(
        entry: &'a TableEntry,
        cache: &'a RefCell<ReadCache>,
        use_block_cache: bool,
    ) -> Self {
        Self {
            entry,
            cache,
            use_block_cache,
            table: None,
            block_index: 0,
            block: None,
        }
    }

    pub(crate) fn current(&self) -> Option<(&[u8], u64, &[u8])> {
        self.block.as_ref()?.current()
    }

    pub(crate) fn seek(&mut self, first: Option<&[u8]>) -> Result<(), LevelDbError> {
        let table = self.ensure_table()?;
        if let Some(target) = first {
            let idx = table.index().partition_point(|(sep, _)| {
                sep.user_key
                    .as_slice()
                    .cmp(target)
                    .then_with(|| u64::MAX.cmp(&sep.tag))
                    .is_lt()
            });
            if !self.load_block(idx)? {
                return Ok(());
            }
            if let Some(block) = &mut self.block {
                block.seek(target, u64::MAX)?;
                if block.current().is_none() {
                    self.advance_block()?;
                }
            }
        } else {
            if !self.load_block(0)? {
                return Ok(());
            }
            if let Some(block) = &mut self.block {
                block.seek_to_first()?;
                if block.current().is_none() {
                    self.advance_block()?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn advance(&mut self) -> Result<(), LevelDbError> {
        if let Some(block) = &mut self.block {
            block.advance()?;
            if block.current().is_none() {
                self.advance_block()?;
            }
        }
        Ok(())
    }

    fn ensure_table(&mut self) -> Result<Arc<OpenedTable>, LevelDbError> {
        if let Some(table) = &self.table {
            return Ok(Arc::clone(table));
        }
        let opened = self.cache.borrow_mut().open_table(self.entry)?;
        self.table = Some(Arc::clone(&opened));
        Ok(opened)
    }

    fn load_block(&mut self, index: usize) -> Result<bool, LevelDbError> {
        let table = self.ensure_table()?;
        let Some(handle) = table.index().get(index).map(|(_, h)| *h) else {
            self.block = None;
            return Ok(false);
        };
        let raw = if self.use_block_cache {
            self.cache
                .borrow_mut()
                .read_block(self.entry.number, &table, handle)?
        } else {
            table.read_block(handle)?
        };
        self.block_index = index;
        self.block = Some(BlockCursor::new(table.name().to_owned(), raw)?);
        Ok(true)
    }

    fn advance_block(&mut self) -> Result<(), LevelDbError> {
        loop {
            let next = self.block_index + 1;
            if !self.load_block(next)? {
                return Ok(());
            }
            if let Some(block) = &mut self.block {
                block.seek_to_first()?;
                if block.current().is_some() {
                    return Ok(());
                }
            }
        }
    }
}

pub(crate) struct LevelCursor<'a> {
    tables: &'a [Arc<TableEntry>],
    cache: &'a RefCell<ReadCache>,
    use_block_cache: bool,
    table_index: usize,
    active: Option<TableCursor<'a>>,
}

impl<'a> LevelCursor<'a> {
    pub(crate) fn new(
        tables: &'a [Arc<TableEntry>],
        cache: &'a RefCell<ReadCache>,
        use_block_cache: bool,
    ) -> Self {
        Self {
            tables,
            cache,
            use_block_cache,
            table_index: 0,
            active: None,
        }
    }

    pub(crate) fn current(&self) -> Option<(&[u8], u64, &[u8])> {
        self.active.as_ref()?.current()
    }

    pub(crate) fn seek(&mut self, first: Option<&[u8]>) -> Result<(), LevelDbError> {
        let start = match first {
            Some(target) => self
                .tables
                .partition_point(|t| t.largest.user_key.as_slice() < target),
            None => 0,
        };
        self.table_index = start;
        let mut seek_key = first;
        while let Some(entry) = self.tables.get(self.table_index) {
            let mut cursor = TableCursor::new(entry, self.cache, self.use_block_cache);
            cursor.seek(seek_key)?;
            if cursor.current().is_some() {
                self.active = Some(cursor);
                return Ok(());
            }
            seek_key = None;
            self.table_index += 1;
        }
        self.active = None;
        Ok(())
    }

    pub(crate) fn advance(&mut self) -> Result<(), LevelDbError> {
        if let Some(cursor) = &mut self.active {
            cursor.advance()?;
            if cursor.current().is_some() {
                return Ok(());
            }
        }
        self.active = None;
        loop {
            self.table_index += 1;
            let Some(entry) = self.tables.get(self.table_index) else {
                return Ok(());
            };
            let mut cursor = TableCursor::new(entry, self.cache, self.use_block_cache);
            cursor.seek(None)?;
            if cursor.current().is_some() {
                self.active = Some(cursor);
                return Ok(());
            }
        }
    }
}

pub(crate) enum Source<'a> {
    Mem(MemCursor<'a>),
    Table(TableCursor<'a>),
    Level(LevelCursor<'a>),
}

impl Source<'_> {
    pub(crate) fn current(&self) -> Option<(&[u8], u64, &[u8])> {
        match self {
            Self::Mem(c) => c.current,
            Self::Table(c) => c.current(),
            Self::Level(c) => c.current(),
        }
    }

    pub(crate) fn advance(&mut self) -> Result<(), LevelDbError> {
        match self {
            Self::Mem(c) => {
                c.step();
                Ok(())
            }
            Self::Table(c) => c.advance(),
            Self::Level(c) => c.advance(),
        }
    }
}
