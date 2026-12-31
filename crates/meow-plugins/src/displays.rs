use std::sync::Arc;

use meow_contract::{DisplayData, DisplayKind, RichDisplayData, RichDisplayKind};
use meow_player::{Control, Display, MAX_DISPLAY_SCALE, MAX_DISPLAY_TEXT_BYTES};

use crate::blocks;
use crate::check::{Ledger, MAX_STACK_COUNT, build_item, is_valid_world_pos};
use crate::shelf::Shelf;

pub(crate) const MAX_PLUGIN_DISPLAYS: usize = 256;

pub(crate) fn show(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    data: DisplayData,
) -> Option<u64> {
    let kind = match data.kind {
        DisplayKind::Text(text) => RichDisplayKind::Text(text),
        DisplayKind::Item(item) => RichDisplayKind::Item(item),
        DisplayKind::Block { name, properties } => RichDisplayKind::Block { name, properties },
    };
    show_rich(
        level,
        ledger,
        plugin,
        RichDisplayData {
            kind,
            position: data.position,
            scale: data.scale,
            only_for: data.only_for,
            label: None,
            watching: 0.0,
        },
    )
}

pub(crate) fn show_rich(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    data: RichDisplayData,
) -> Option<u64> {
    if !is_valid_world_pos(data.position)
        || !data.scale.is_finite()
        || data.scale <= 0.0
        || data.scale > MAX_DISPLAY_SCALE
        || !data.watching.is_finite()
        || data.watching < 0.0
        || data
            .label
            .as_ref()
            .is_some_and(|label| label.len() > MAX_DISPLAY_TEXT_BYTES)
        || data
            .only_for
            .is_some_and(|viewer| level.player(viewer).is_none())
    {
        return None;
    }
    if ledger.traces.displays.len() >= MAX_PLUGIN_DISPLAYS {
        ledger.traces.displays.retain(|id| level.has_display(*id));
        if ledger.traces.displays.len() >= MAX_PLUGIN_DISPLAYS {
            return None;
        }
    }
    let mut display = build_display(level, ledger, plugin, data.kind)?;
    display = display.at(data.position).scaled(data.scale);
    if let Some(label) = data.label {
        display = display.labelled(label);
    }
    if data.watching > 0.0 {
        display = display.watching(data.watching);
    }
    if let Some(viewer) = data.only_for {
        display = display.only_for(viewer);
    }
    let id = level.show_display(display)?;
    ledger.traces.displays.insert(id);
    Some(id)
}

fn build_display(
    level: &Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    kind: RichDisplayKind,
) -> Option<Display> {
    match kind {
        RichDisplayKind::Text(text) => {
            (text.len() <= MAX_DISPLAY_TEXT_BYTES).then(|| Display::text(text))
        }
        RichDisplayKind::Item(item) => {
            let stack = build_item(
                level,
                plugin,
                &ledger.traces.maps,
                &mut ledger.unknowns,
                &item,
                i32::from(MAX_STACK_COUNT),
            )?;
            Some(Display::item(stack))
        }
        RichDisplayKind::Block { name, properties } => {
            let block = blocks::resolve_block_with(
                level,
                plugin,
                &mut ledger.unknowns,
                &name,
                &properties,
            )?;
            Some(Display::block(block))
        }
        RichDisplayKind::Character(player) => {
            let profile = level.profile(player)?;
            Some(Display::character(Arc::clone(&profile.skin)))
        }
    }
}

pub(crate) fn set_text(level: &mut Control<'_, Shelf>, ledger: &Ledger, id: u64, text: String) {
    if ledger.traces.displays.contains(&id) && text.len() <= MAX_DISPLAY_TEXT_BYTES {
        level.change_text(id, text);
    }
}

pub(crate) fn move_to(
    level: &mut Control<'_, Shelf>,
    ledger: &Ledger,
    id: u64,
    position: [f32; 3],
) {
    if ledger.traces.displays.contains(&id) && is_valid_world_pos(position) {
        level.move_display(id, position);
    }
}

pub(crate) fn remove(level: &mut Control<'_, Shelf>, ledger: &mut Ledger, id: u64) {
    if ledger.traces.displays.remove(&id) {
        level.remove_display(id);
    }
}
