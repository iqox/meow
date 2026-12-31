use meow_player::{Control, Note};

use crate::check::{Ledger, MAX_NAME_BYTES, MAX_TEXT_BYTES};
use crate::running::RunningPlugin;
use crate::shelf::Shelf;

pub(crate) const MAX_COPIES_PER_TICK: u32 = 8;
pub(crate) const MAX_NOTES_PER_TICK: u32 = 64;

struct PluginNote {
    plugin: String,
    message: String,
}

pub(crate) fn open_copy(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    template: String,
) -> Option<String> {
    if template.is_empty() || template.len() > MAX_NAME_BYTES {
        return None;
    }
    let Some(left) = ledger.copies_left.checked_sub(1) else {
        ledger
            .unknowns
            .note_limit(plugin, "copies", MAX_COPIES_PER_TICK);
        return None;
    };
    let copy = level.open_copy(&template).ok()?;
    ledger.copies_left = left;
    ledger.note_asked_copy(copy.clone());
    Some(copy)
}

pub(crate) fn close_copy(level: &mut Control<'_, Shelf>, name: String) {
    if !name.is_empty() && name.len() <= MAX_NAME_BYTES {
        level.close_world(&name);
    }
}

pub(crate) fn tell_world(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    world: String,
    message: String,
) {
    if world.is_empty() || world.len() > MAX_NAME_BYTES || message.len() > MAX_TEXT_BYTES {
        return;
    }
    let Some(left) = ledger.notes_left.checked_sub(1) else {
        ledger
            .unknowns
            .note_limit(plugin, "notes", MAX_NOTES_PER_TICK);
        return;
    };
    ledger.notes_left = left;
    level.notify(
        &world,
        PluginNote {
            plugin: plugin.to_owned(),
            message,
        },
    );
}

pub(crate) fn hear(plugins: &mut [RunningPlugin], level: &mut Control<'_, Shelf>, note: &Note) {
    let Some(said) = note.read::<PluginNote>() else {
        return;
    };
    let from = note.from.to_string();
    for plugin in plugins {
        if plugin.code().compiled.name == said.plugin {
            plugin.told(level, &from, &said.message);
        }
    }
}
