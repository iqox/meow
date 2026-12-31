use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::Arc;

use crate::block::BlockCursor;
use crate::error::LevelDbError;
use crate::table::{BlockHandle, OpenedTable};
use crate::version::TableEntry;

const MAX_OPEN_FILES: usize = 128;

struct Lru<K, V> {
    tick: u64,
    entries: HashMap<K, (u64, usize, V)>,
    order: BTreeMap<u64, K>,
    used: usize,
    limit: usize,
}

impl<K: Copy + Eq + Hash, V> Lru<K, V> {
    fn new(limit: usize) -> Self {
        Self {
            tick: 0,
            entries: HashMap::new(),
            order: BTreeMap::new(),
            used: 0,
            limit,
        }
    }

    fn get(&mut self, key: &K) -> Option<&V> {
        let (old_tick, _, value) = self.entries.get_mut(key)?;
        self.order.remove(old_tick);
        self.tick += 1;
        *old_tick = self.tick;
        self.order.insert(self.tick, *key);
        Some(&*value)
    }

    fn insert(&mut self, key: K, weight: usize, value: V) {
        self.remove(&key);
        if weight > self.limit {
            return;
        }
        while self.used.saturating_add(weight) > self.limit {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some((_, old_weight, _)) = self.entries.remove(&oldest) {
                self.used = self.used.saturating_sub(old_weight);
            }
        }
        self.tick += 1;
        self.entries.insert(key, (self.tick, weight, value));
        self.order.insert(self.tick, key);
        self.used += weight;
    }

    fn remove(&mut self, key: &K) {
        if let Some((old_tick, old_weight, _)) = self.entries.remove(key) {
            self.order.remove(&old_tick);
            self.used = self.used.saturating_sub(old_weight);
        }
    }

    fn remove_where(&mut self, predicate: impl Fn(&K) -> bool) {
        let keys: Vec<K> = self
            .entries
            .keys()
            .copied()
            .filter(|k| predicate(k))
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }

    fn clone_entries(&self) -> Self
    where
        V: Clone,
    {
        Self {
            tick: self.tick,
            entries: self.entries.clone(),
            order: self.order.clone(),
            used: self.used,
            limit: self.limit,
        }
    }
}

pub(crate) struct ReadCache {
    tables: Lru<u64, Arc<OpenedTable>>,
    blocks: Lru<(u64, u64), Arc<[u8]>>,
}

impl ReadCache {
    pub(crate) fn new(cache_bytes: usize) -> Self {
        Self {
            tables: Lru::new(MAX_OPEN_FILES),
            blocks: Lru::new(cache_bytes),
        }
    }

    pub(crate) fn share_for_view(&self, cache_bytes: usize) -> Self {
        Self {
            tables: self.tables.clone_entries(),
            blocks: Lru::new(cache_bytes),
        }
    }

    pub(crate) fn open_table(
        &mut self,
        entry: &TableEntry,
    ) -> Result<Arc<OpenedTable>, LevelDbError> {
        if let Some(opened) = self.tables.get(&entry.number) {
            return Ok(Arc::clone(opened));
        }
        let opened = Arc::new(OpenedTable::open(entry.file_name(), &entry.path)?);
        self.tables.insert(entry.number, 1, Arc::clone(&opened));
        Ok(opened)
    }

    pub(crate) fn read_block(
        &mut self,
        number: u64,
        table: &OpenedTable,
        handle: BlockHandle,
    ) -> Result<Arc<[u8]>, LevelDbError> {
        let key = (number, handle.offset);
        if let Some(cached) = self.blocks.get(&key) {
            return Ok(Arc::clone(cached));
        }
        let decoded = table.read_block(handle)?;
        self.blocks.insert(key, decoded.len(), Arc::clone(&decoded));
        Ok(decoded)
    }

    pub(crate) fn get_in_table(
        &mut self,
        entry: &TableEntry,
        user_key: &[u8],
    ) -> Result<Option<(u64, Vec<u8>)>, LevelDbError> {
        let table = self.open_table(entry)?;
        let pos = table.index().partition_point(|(sep, _)| {
            sep.user_key
                .as_slice()
                .cmp(user_key)
                .then_with(|| u64::MAX.cmp(&sep.tag))
                .is_lt()
        });
        let Some(handle) = table.index().get(pos).map(|(_, h)| *h) else {
            return Ok(None);
        };
        let block = self.read_block(entry.number, &table, handle)?;
        let mut cursor = BlockCursor::new(table.name().to_owned(), block)?;
        cursor.seek(user_key, u64::MAX)?;
        if let Some((found, tag, value)) = cursor.current()
            && found == user_key
        {
            return Ok(Some((tag, value.to_vec())));
        }
        Ok(None)
    }

    pub(crate) fn evict_table(&mut self, number: u64) {
        self.tables.remove(&number);
        self.blocks.remove_where(|&(tbl, _)| tbl == number);
    }
}
