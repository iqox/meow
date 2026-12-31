use std::sync::Arc;

use meow_player::{Control, MAX_FILLED_BLOCKS, Mirror, StructureError, Zone};

use crate::check::{Ledger, MAX_BLOCK_Y, MIN_BLOCK_Y, is_valid_block_pos};
use crate::shelf::Shelf;

const MAX_PLUGIN_BUILDINGS: usize = 8;

pub(crate) fn copy(
    level: &Control<'_, Shelf>,
    ledger: &mut Ledger,
    from: [i32; 3],
    to: [i32; 3],
) -> Option<u64> {
    if !is_valid_block_pos(from) || !is_valid_block_pos(to) {
        return None;
    }
    let zone = Zone::between(from, to);
    if zone.min()[1] < MIN_BLOCK_Y
        || zone.max()[1] > MAX_BLOCK_Y
        || zone.volume() > MAX_FILLED_BLOCKS
        || ledger.traces.buildings.len() >= MAX_PLUGIN_BUILDINGS
    {
        return None;
    }
    ledger.blocks_left = ledger.blocks_left.checked_sub(zone.volume())?;
    let structure = level.capture(zone).ok()?;
    let handle = ledger.next_handle();
    ledger.traces.buildings.insert(handle, Arc::new(structure));
    Some(handle)
}

pub(crate) fn paste(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    id: u64,
    position: [i32; 3],
    quarters: u8,
    mirrored: bool,
) {
    if !is_valid_block_pos(position) || !(MIN_BLOCK_Y..=MAX_BLOCK_Y).contains(&position[1]) {
        return;
    }
    let Some(stored) = ledger.traces.buildings.get(&id).map(Arc::clone) else {
        return;
    };
    let volume = stored
        .size()
        .iter()
        .try_fold(1_u64, |total, &side| {
            u64::try_from(side).ok()?.checked_mul(total)
        })
        .unwrap_or(u64::MAX);
    let Some(left) = ledger.blocks_left.checked_sub(volume) else {
        tracing::warn!(
            plugin,
            "a plugin fills more than {MAX_FILLED_BLOCKS} blocks at once, a building was left out"
        );
        return;
    };
    ledger.blocks_left = left;
    let mut structure = (*stored).clone();
    if mirrored {
        structure = structure.mirrored(Mirror::EastWest);
    }
    let quarters = quarters % 4;
    if quarters != 0 {
        structure = structure.turned(quarters);
    }
    if let Err(StructureError::Edit(error)) = level.paste(structure, position, |_, _, _| {}) {
        ledger.unknowns.note_edit(plugin, error);
    }
}

pub(crate) fn forget(ledger: &mut Ledger, id: u64) {
    ledger.traces.buildings.remove(&id);
}
