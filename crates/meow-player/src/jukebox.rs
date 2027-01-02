use meow_nbt::NbtTag;
use meow_protocol::{ItemStack, SpawnCatalog};
use meow_world::World;

use crate::session::BlockEffect;
use crate::stored_item::{StoredStack, read_stored};

pub(crate) const JUKEBOX: &str = "minecraft:jukebox";
pub(crate) const RECORD_ITEM: &str = "RecordItem";

pub(crate) fn record_in(data: &NbtTag, catalog: &SpawnCatalog) -> Option<Option<ItemStack>> {
    let Some(item) = data.get(RECORD_ITEM) else {
        return Some(None);
    };
    match read_stored(item, catalog) {
        StoredStack::Empty => Some(None),
        StoredStack::Known(stack)
            if stack.count == 1
                && item
                    .get("Name")
                    .and_then(NbtTag::as_str)
                    .and_then(record_sound)
                    .is_some() =>
        {
            Some(Some(stack))
        }
        _ => None,
    }
}

pub(crate) fn record_sound(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("minecraft:music_disc_")? {
        "11" => "record.11",
        "13" => "record.13",
        "5" => "record.5",
        "blocks" => "record.blocks",
        "bounce" => "record.bounce",
        "cat" => "record.cat",
        "chirp" => "record.chirp",
        "creator" => "record.creator",
        "creator_music_box" => "record.creator_music_box",
        "far" => "record.far",
        "flurry" => "record.flurry",
        "lava_chicken" => "record.lava_chicken",
        "mall" => "record.mall",
        "mellohi" => "record.mellohi",
        "otherside" => "record.otherside",
        "pigstep" => "record.pigstep",
        "precipice" => "record.precipice",
        "relic" => "record.relic",
        "stal" => "record.stal",
        "strad" => "record.strad",
        "tears" => "record.tears",
        "wait" => "record.wait",
        "ward" => "record.ward",
        _ => return None,
    })
}

pub(crate) const fn music(position: [i32; 3], sound: &'static str) -> BlockEffect {
    BlockEffect::Used {
        position,
        sound,
        data: -1,
    }
}

pub(crate) const fn stop_music(position: [i32; 3]) -> BlockEffect {
    music(position, "record.null")
}

pub(crate) fn has_record(world: &World, position: [i32; 3]) -> bool {
    world.block_data(position).is_some_and(|data| {
        data.get("id").and_then(NbtTag::as_str) == Some("Jukebox")
            && data.get(RECORD_ITEM).is_some()
    })
}
