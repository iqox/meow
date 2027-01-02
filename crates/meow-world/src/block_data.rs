use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bytes::{Bytes, BytesMut};
use meow_binary::{Reader, Writer};
use meow_nbt::{NbtEncoding, NbtTag};

use crate::column_position;
use crate::disk::DiskError;

const ID: &str = "id";
const AXES: [&str; 3] = ["x", "y", "z"];
const HIDDEN_FIELDS: [&str; 4] = ["Items", "LootTable", "LootTableSeed", ITEM_TAG_FIELD];
const ITEM_HOLDERS_ON_SHOW: [&str; 1] = ["Shelf"];
pub const ITEM_TAG_FIELD: &str = "xo:tag";
const FRAMED_ITEM: &str = "Item";
const ITEM_DETAILS: &str = "tag";
const DECORATED_POT: &str = "DecoratedPot";
const POT_ITEM: &str = "item";
const SHELF_ITEMS: &str = "Items";
const PAGES: &str = "pages";
const SIGN_SIDES: [&str; 2] = ["FrontText", "BackText"];
const SIGN_OWNER: &str = "TextOwner";

#[derive(Clone, Debug, Default)]
pub(crate) struct BlockData {
    placed: BTreeMap<[i32; 3], Arc<NbtTag>>,
    frames: BTreeSet<[i32; 3]>,
    misplaced: Vec<Arc<NbtTag>>,
}

impl BlockData {
    pub(crate) fn get(&self, position: [i32; 3]) -> Option<&Arc<NbtTag>> {
        self.placed.get(&local(position))
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&[i32; 3], &Arc<NbtTag>)> {
        self.placed.iter()
    }

    pub(crate) fn frames(&self) -> impl Iterator<Item = &NbtTag> {
        self.frames
            .iter()
            .filter_map(|position| self.placed.get(position).map(Arc::as_ref))
    }

    pub(crate) fn insert(&mut self, position: [i32; 3], data: NbtTag) -> Option<Arc<NbtTag>> {
        let slot = local(position);
        let id = data.get(ID).and_then(NbtTag::as_str);
        if matches!(id, Some("ItemFrame" | "GlowItemFrame")) {
            self.frames.insert(slot);
        } else {
            self.frames.remove(&slot);
        }
        self.placed.insert(slot, Arc::new(data))
    }

    pub(crate) fn remove(&mut self, position: [i32; 3]) -> Option<Arc<NbtTag>> {
        let slot = local(position);
        self.frames.remove(&slot);
        self.placed.remove(&slot)
    }

    pub(crate) fn retain(&mut self, keep: impl Fn([i32; 3]) -> bool) {
        self.placed.retain(|position, _| keep(*position));
        self.frames.retain(|slot| self.placed.contains_key(slot));
    }

    pub(crate) fn write_visible(&self, writer: &mut Writer<'_>) {
        for data in self.placed.values() {
            let mut bytes = BytesMut::new();
            let encoded = meow_nbt::encode(
                &mut Writer::new(&mut bytes),
                NbtEncoding::NetworkLittleEndian,
                "",
                &visible_block_data(data),
            );
            if encoded.is_ok() {
                writer.write_slice(&bytes);
            }
        }
    }

    pub(crate) fn to_disk(&self) -> Result<Option<Bytes>, DiskError> {
        let mut bytes = BytesMut::new();
        for data in self.placed.values().chain(&self.misplaced) {
            meow_nbt::encode(
                &mut Writer::new(&mut bytes),
                NbtEncoding::LittleEndian,
                "",
                data,
            )?;
        }
        Ok((!bytes.is_empty()).then(|| bytes.freeze()))
    }

    pub(crate) fn from_disk(bytes: &[u8], column: [i32; 2]) -> Result<Self, DiskError> {
        let mut reader = Reader::new(bytes);
        let mut found = Self::default();
        while reader.remaining() != 0 {
            let (_, data) = meow_nbt::decode_stored(&mut reader, NbtEncoding::LittleEndian)?;
            let slot = position_of(&data)
                .filter(|position| column_position(*position) == column)
                .map(local)
                .filter(|slot| !found.placed.contains_key(slot));
            match slot {
                Some(slot) => {
                    found.insert(slot, data);
                }
                None => found.misplaced.push(Arc::new(data)),
            }
        }
        Ok(found)
    }
}

#[must_use]
pub fn visible_block_data(data: &NbtTag) -> NbtTag {
    let Some(fields) = data.as_compound() else {
        return data.clone();
    };
    let id = data.get(ID).and_then(NbtTag::as_str).unwrap_or_default();
    let mut visible = fields.clone();
    if !ITEM_HOLDERS_ON_SHOW.contains(&id) {
        visible.retain(|name, _| !HIDDEN_FIELDS.contains(&name.as_str()));
    }
    if id == "Campfire" {
        for time in ["ItemTime1", "ItemTime2", "ItemTime3", "ItemTime4"] {
            visible.remove(time);
        }
    }
    if id == DECORATED_POT {
        visible.remove(POT_ITEM);
    }
    if let Some(NbtTag::Compound(item)) = visible.get_mut(FRAMED_ITEM)
        && let Some(NbtTag::Compound(details)) = item.get_mut(ITEM_DETAILS)
    {
        details.retain(|name, _| !HIDDEN_FIELDS.contains(&name.as_str()) && name != PAGES);
    }
    if let Some(NbtTag::List(items)) = visible.get_mut(SHELF_ITEMS) {
        for item in items {
            if let NbtTag::Compound(item) = item
                && let Some(NbtTag::Compound(details)) = item.get_mut(ITEM_DETAILS)
            {
                details.retain(|name, _| !HIDDEN_FIELDS.contains(&name.as_str()) && name != PAGES);
            }
        }
    }
    for side in SIGN_SIDES {
        if let Some(NbtTag::Compound(text)) = visible.get_mut(side) {
            text.remove(SIGN_OWNER);
        }
    }
    NbtTag::Compound(visible)
}

pub(crate) fn placed_at(data: NbtTag, position: [i32; 3]) -> Option<NbtTag> {
    let NbtTag::Compound(mut fields) = data else {
        return None;
    };
    for (axis, value) in AXES.into_iter().zip(position) {
        fields.insert(axis.to_owned(), NbtTag::Int(value));
    }
    Some(NbtTag::Compound(fields))
}

fn position_of(data: &NbtTag) -> Option<[i32; 3]> {
    let [x, y, z] = AXES.map(|axis| data.get(axis).and_then(NbtTag::as_i32));
    Some([x?, y?, z?])
}

fn local([x, y, z]: [i32; 3]) -> [i32; 3] {
    [x & 15, y, z & 15]
}
