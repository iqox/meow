use xo_contract::{ChestMenuData, MenuData};
use xo_player::{ChestMenu, Control, Menu, PlayerId, Rows};

use crate::check::{Ledger, MAX_SCREEN_TEXT_BYTES, MAX_STACK_COUNT, MAX_TEXT_BYTES, build_item};
use crate::shelf::Shelf;

const MAX_MENU_BUTTONS: usize = 64;
const MAX_CHEST_SLOTS: usize = 54;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum MenuKind {
    Form,
    Chest,
}

pub(crate) fn show(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    start: u64,
    player: PlayerId,
    data: MenuData,
) {
    if !is_valid(&data) {
        return;
    }
    prepare_open(level, ledger, player, true);
    let menu = data.menu;
    let mut built = Menu::<Shelf>::new(data.title).text(data.text);
    for (index, button) in data.buttons.into_iter().enumerate() {
        let Ok(index) = u32::try_from(index) else {
            return;
        };
        let name = plugin.to_owned();
        let press = move |shelf: &mut Shelf, level: &mut Control<'_, Shelf>, id: PlayerId| {
            shelf.answer_menu(level, &name, start, id, menu, Some(index));
        };
        built = match button.image {
            Some(image) => built.button_with_image(button.text, &image, press),
            None => built.button(button.text, press),
        };
    }
    let name = plugin.to_owned();
    built = built.on_close(move |shelf, level, id| {
        shelf.answer_menu(level, &name, start, id, menu, None);
    });
    let is_shown = level.show_menu(player, built);
    finish_show(ledger, player, menu, MenuKind::Form, is_shown);
}

pub(crate) fn show_chest(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    start: u64,
    player: PlayerId,
    data: ChestMenuData,
) {
    let Some(rows) = chest_rows(&data) else {
        return;
    };
    let mut built_slots = Vec::with_capacity(data.slots.len());
    for entry in data.slots {
        let Some(stack) = build_item(
            level,
            plugin,
            &ledger.traces.maps,
            &mut ledger.unknowns,
            &entry.item,
            i32::from(MAX_STACK_COUNT),
        ) else {
            return;
        };
        built_slots.push((entry.slot, stack));
    }
    prepare_open(level, ledger, player, false);
    let menu = data.menu;
    let mut built = ChestMenu::<Shelf>::new(data.title, rows);
    for (slot, stack) in built_slots {
        let name = plugin.to_owned();
        let click = move |shelf: &mut Shelf, level: &mut Control<'_, Shelf>, id: PlayerId| {
            shelf.answer_menu(level, &name, start, id, menu, Some(u32::from(slot)));
        };
        built = built.item(usize::from(slot), stack, click);
    }
    let name = plugin.to_owned();
    built = built.on_close(move |shelf, level, id| {
        shelf.answer_menu(level, &name, start, id, menu, None);
    });
    let is_shown = level.show_chest(player, built);
    if let Some(chest) = level.chest_shown(player).filter(|_| is_shown) {
        ledger.traces.chests.insert(player, chest);
    }
    finish_show(ledger, player, menu, MenuKind::Chest, is_shown);
}

pub(crate) fn close_chest(level: &mut Control<'_, Shelf>, ledger: &Ledger, player: PlayerId) {
    let own = ledger.traces.chests.get(&player).copied();
    if own.is_some() && level.chest_shown(player) == own {
        level.close_chest(player);
    }
}

fn prepare_open(
    level: &mut Control<'_, Shelf>,
    ledger: &Ledger,
    player: PlayerId,
    closes_chest: bool,
) {
    match ledger.open_menus.get(&player) {
        Some((_, MenuKind::Form)) => level.close_forms(player),
        Some((_, MenuKind::Chest)) if closes_chest => close_chest(level, ledger, player),
        _ => {}
    }
}

fn finish_show(ledger: &mut Ledger, player: PlayerId, menu: u32, kind: MenuKind, is_shown: bool) {
    if is_shown {
        ledger.open_menus.insert(player, (menu, kind));
    } else {
        ledger.open_menus.remove(&player);
        ledger.note_closed(player, menu);
    }
}

fn is_valid(data: &MenuData) -> bool {
    data.title.len() <= MAX_SCREEN_TEXT_BYTES
        && data.text.len() <= MAX_TEXT_BYTES
        && data.buttons.len() <= MAX_MENU_BUTTONS
        && data.buttons.iter().all(|button| {
            button.text.len() <= MAX_SCREEN_TEXT_BYTES
                && button
                    .image
                    .as_ref()
                    .is_none_or(|image| image.len() <= MAX_SCREEN_TEXT_BYTES)
        })
}

fn chest_rows(data: &ChestMenuData) -> Option<Rows> {
    if data.title.len() > MAX_SCREEN_TEXT_BYTES {
        return None;
    }
    let rows = match data.rows {
        3 => Rows::Three,
        6 => Rows::Six,
        _ => return None,
    };
    let count = rows.slots();
    if data.slots.len() > count {
        return None;
    }
    let mut seen = [false; MAX_CHEST_SLOTS];
    for slot in &data.slots {
        let index = usize::from(slot.slot);
        if index >= count || seen[index] {
            return None;
        }
        seen[index] = true;
    }
    Some(rows)
}
