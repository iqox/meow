use meow_contract::ItemData;
use meow_player::{
    CONTAINER_SLOTS, Control, MAX_FILLED_BLOCKS, MAX_SIGN_CHARACTERS, Sound, Terrain, Zone,
};

use crate::check::{
    Ledger, MAX_BLOCK_Y, MAX_NAME_BYTES, MAX_STACK_COUNT, MAX_TEXT_BYTES, MIN_BLOCK_Y, build_item,
    is_valid_block_pos, is_valid_sound, is_valid_world_pos,
};
use crate::shelf::Shelf;

const MAX_KEPT_ZONES: usize = 16;
const MAX_CHEST_SLOTS: usize = 2 * CONTAINER_SLOTS;

pub(crate) fn write_sign(level: &mut Control<'_, Shelf>, position: [i32; 3], text: String) {
    if is_valid_block_pos(position)
        && text.len() <= MAX_TEXT_BYTES
        && text.chars().count() <= MAX_SIGN_CHARACTERS
    {
        level.write_sign(position, &text);
    }
}

pub(crate) fn set_chest_item(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    position: [i32; 3],
    slot: u8,
    item: Option<ItemData>,
) {
    let slot = usize::from(slot);
    if !is_valid_block_pos(position) || slot >= MAX_CHEST_SLOTS {
        return;
    }
    let stack = match item {
        Some(item) => {
            let Some(stack) = build_item(
                level,
                plugin,
                &ledger.traces.maps,
                &mut ledger.unknowns,
                &item,
                i32::from(MAX_STACK_COUNT),
            ) else {
                return;
            };
            Some(stack)
        }
        None => None,
    };
    level.set_chest_item(position, slot, stack);
}

pub(crate) fn play_sound(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    name: String,
    position: [f32; 3],
) {
    if !is_valid_world_pos(position) {
        return;
    }
    if name.len() > MAX_NAME_BYTES || !is_valid_sound(&name) {
        ledger.unknowns.note(plugin, "sound", &name);
        return;
    }
    level.play_sound(&Sound::new(name), position);
}

pub(crate) fn keep_loaded(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    from: [i32; 3],
    to: [i32; 3],
) {
    if !is_valid_block_pos(from) || !is_valid_block_pos(to) {
        return;
    }
    let zone = Zone::between(from, to);
    if zone.min()[1] < MIN_BLOCK_Y
        || zone.max()[1] > MAX_BLOCK_Y
        || zone.volume() > MAX_FILLED_BLOCKS
        || ledger.traces.kept_zones.contains(&zone)
        || ledger.traces.kept_zones.len() >= MAX_KEPT_ZONES
    {
        return;
    }
    match level.keep_loaded(zone, |_, _| {}) {
        Ok(()) => ledger.traces.kept_zones.push(zone),
        Err(error) => ledger.unknowns.note_edit(plugin, error),
    }
}

pub(crate) fn is_loaded(terrain: &Terrain<'_>, position: [i32; 3]) -> bool {
    is_valid_block_pos(position) && terrain.block(position).is_some()
}

pub(crate) fn clear_dropped_items(level: &mut Control<'_, Shelf>, from: [i32; 3], to: [i32; 3]) {
    if !is_valid_block_pos(from) || !is_valid_block_pos(to) {
        return;
    }
    let zone = Zone::between(from, to);
    if zone.min()[1] >= MIN_BLOCK_Y
        && zone.max()[1] <= MAX_BLOCK_Y
        && zone.volume() <= MAX_FILLED_BLOCKS
    {
        level.clear_dropped_items(zone);
    }
}

pub(crate) fn drop_item(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    position: [f32; 3],
    item: ItemData,
    velocity: [f32; 3],
    pickup_delay: u32,
) {
    if !is_valid_world_pos(position)
        || !velocity.iter().all(|axis| axis.is_finite())
        || pickup_delay >= i16::MAX as u32
    {
        return;
    }
    if let Some(stack) = build_item(
        level,
        plugin,
        &ledger.traces.maps,
        &mut ledger.unknowns,
        &item,
        i32::from(MAX_STACK_COUNT),
    ) {
        level.drop_item_with_motion(position, velocity, stack, pickup_delay);
    }
}
