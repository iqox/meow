use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use xo_binary::{Reader, Writer};
use xo_leveldb::{LevelDbError, View};
use xo_nbt::{NbtEncoding, NbtTag};
use xo_player::UNSAVED_MOB_ID;
use xo_world::{DiskError, column_prefix};

use crate::StorageError;

const INDEX: &[u8] = b"digp";
const RECORD: &[u8] = b"actorprefix";
const NEXT: &[u8] = b"xo:next_actor";
const FIRST: i64 = i64::MIN / 2;
const UNIQUE: &str = "UniqueID";
const FROM_DISK: &str = "xo:actor_from_disk";

type Batch = Vec<(Vec<u8>, Option<Vec<u8>>)>;

pub(crate) fn is_actor_key(key: &[u8]) -> bool {
    key.len() == INDEX.len() + 8 && key.starts_with(INDEX)
        || key.len() == RECORD.len() + 8 && key.starts_with(RECORD)
}

pub(crate) fn is_actor(tag: &NbtTag) -> bool {
    tag.get(UNSAVED_MOB_ID).is_some() || tag.get(FROM_DISK).is_some()
}

fn index(position: [i32; 2]) -> Vec<u8> {
    [INDEX, &column_prefix(position)].concat()
}

fn record(id: i64) -> Vec<u8> {
    [RECORD, &id.to_le_bytes()].concat()
}

fn read_index(bytes: &[u8]) -> Result<impl Iterator<Item = i64> + '_, StorageError> {
    if !bytes.len().is_multiple_of(8) {
        return Err(StorageError::ActorIndex);
    }
    Ok(bytes
        .as_chunks::<8>()
        .0
        .iter()
        .copied()
        .map(i64::from_le_bytes))
}

fn read_tag(bytes: &[u8]) -> Option<BTreeMap<String, NbtTag>> {
    let mut reader = Reader::new(bytes);
    let (_, NbtTag::Compound(fields)) =
        xo_nbt::decode_stored(&mut reader, NbtEncoding::LittleEndian).ok()?
    else {
        return None;
    };
    (reader.remaining() == 0 && fields.get(UNIQUE).and_then(NbtTag::as_i64).is_some())
        .then_some(fields)
}

pub(crate) fn load(
    position: [i32; 2],
    mut lookup: impl FnMut(&[u8]) -> Result<Option<Vec<u8>>, LevelDbError>,
) -> Result<Vec<Arc<NbtTag>>, StorageError> {
    let Some(ids) = lookup(&index(position))? else {
        return Ok(Vec::new());
    };
    let mut actors = Vec::new();
    let mut seen = BTreeSet::new();
    for id in read_index(&ids)? {
        if seen.insert(id)
            && let Some(bytes) = lookup(&record(id))?
            && let Some(mut fields) = read_tag(&bytes)
        {
            fields.insert(FROM_DISK.to_owned(), NbtTag::Long(id));
            actors.push(Arc::new(NbtTag::Compound(fields)));
        }
    }
    Ok(actors)
}

#[derive(Default)]
pub(crate) struct ActorIds {
    temporary: BTreeMap<i64, i64>,
}

pub(crate) struct ActorSave<'a> {
    view: View,
    next: Option<i64>,
    previous: BTreeSet<i64>,
    current: BTreeSet<i64>,
    known: &'a ActorIds,
    assigned: BTreeMap<i64, i64>,
}

impl ActorIds {
    pub(crate) fn save(&self, view: View) -> ActorSave<'_> {
        ActorSave {
            view,
            next: None,
            previous: BTreeSet::new(),
            current: BTreeSet::new(),
            known: self,
            assigned: BTreeMap::new(),
        }
    }

    pub(crate) fn apply(&mut self, assigned: BTreeMap<i64, i64>, deleted: &BTreeSet<i64>) {
        self.temporary.retain(|_, id| !deleted.contains(id));
        self.temporary.extend(assigned);
    }
}

impl ActorSave<'_> {
    fn allocate(&mut self, temporary: i64) -> Result<i64, StorageError> {
        if let Some(id) = self
            .known
            .temporary
            .get(&temporary)
            .or_else(|| self.assigned.get(&temporary))
        {
            return Ok(*id);
        }
        let mut id = match self.next {
            Some(next) => next,
            None => self
                .view
                .get(NEXT)?
                .and_then(|bytes| bytes.try_into().ok())
                .map_or(FIRST, i64::from_le_bytes),
        };
        while self.view.get(&record(id))?.is_some() {
            id = id.checked_add(1).ok_or(StorageError::ActorIndex)?;
        }
        self.next = Some(id.checked_add(1).ok_or(StorageError::ActorIndex)?);
        self.assigned.insert(temporary, id);
        Ok(id)
    }

    pub(crate) fn column(
        &mut self,
        position: [i32; 2],
        entities: &[Arc<NbtTag>],
        batch: &mut Batch,
    ) -> Result<(), StorageError> {
        let key = index(position);
        let old = self.view.get(&key)?;
        let mut ids = Vec::new();
        if let Some(old) = old.as_deref() {
            for id in read_index(old)? {
                if self
                    .view
                    .get(&record(id))?
                    .is_some_and(|bytes| read_tag(&bytes).is_some())
                {
                    self.previous.insert(id);
                } else {
                    ids.extend_from_slice(&id.to_le_bytes());
                }
            }
        }
        for tag in entities.iter().filter(|tag| is_actor(tag)) {
            let NbtTag::Compound(mut fields) = tag.as_ref().clone() else {
                continue;
            };
            let temp = fields.remove(UNSAVED_MOB_ID).and_then(|tag| tag.as_i64());
            let from_disk = fields.remove(FROM_DISK).and_then(|tag| tag.as_i64());
            let id = match (temp, from_disk) {
                (Some(temp), _) => self.allocate(temp)?,
                (_, Some(key)) => key,
                _ => continue,
            };
            if !self.current.insert(id) {
                return Err(StorageError::ActorIndex);
            }
            ids.extend_from_slice(&id.to_le_bytes());
            let key = record(id);
            fields.entry(UNIQUE.to_owned()).or_insert(NbtTag::Long(id));
            if self
                .view
                .get(&key)?
                .and_then(|bytes| read_tag(&bytes))
                .as_ref()
                != Some(&fields)
            {
                let mut bytes = bytes::BytesMut::new();
                let mut writer = Writer::new(&mut bytes);
                xo_nbt::encode(
                    &mut writer,
                    NbtEncoding::LittleEndian,
                    "",
                    &NbtTag::Compound(fields),
                )
                .map_err(DiskError::from)?;
                batch.push((key, Some(bytes.to_vec())));
            }
        }
        let new = (!ids.is_empty()).then_some(ids);
        if old != new {
            batch.push((key, new));
        }
        Ok(())
    }

    pub(crate) fn finish(self, batch: &mut Batch) -> (BTreeMap<i64, i64>, BTreeSet<i64>) {
        let deleted: BTreeSet<_> = self.previous.difference(&self.current).copied().collect();
        batch.extend(deleted.iter().map(|&id| (record(id), None)));
        if let Some(next) = self.next {
            batch.push((NEXT.to_vec(), Some(next.to_le_bytes().to_vec())));
        }
        (self.assigned, deleted)
    }
}
