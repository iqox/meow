use std::collections::BTreeMap;

use meow_contract::{ChestMenuData, ChestSlot, ItemData, Order};

use crate::item::Item;
use crate::menu::{self, ChestWork, OpenKind};
use crate::player::Player;
use crate::state::with_state;
use crate::wire::order;

pub trait SlotAction<Kind>: 'static {
    fn run(&mut self, player: Player);
}

impl<F: FnMut(Player) + 'static> SlotAction<()> for F {
    fn run(&mut self, player: Player) {
        self(player);
    }
}

impl<S: Default + 'static, F: FnMut(Player, &mut S) + 'static> SlotAction<(S,)> for F {
    fn run(&mut self, player: Player) {
        with_state(|state: &mut S| self(player, state));
    }
}

pub struct ChestMenu {
    title: String,
    rows: u8,
    slots: BTreeMap<u8, (ItemData, ChestWork)>,
}

impl ChestMenu {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: 3,
            slots: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn rows(mut self, rows: u8) -> Self {
        self.rows = rows;
        self
    }

    #[must_use]
    pub fn slot<Kind>(
        mut self,
        slot: u8,
        item: impl Into<Item>,
        mut action: impl SlotAction<Kind>,
    ) -> Self {
        self.slots.insert(
            slot,
            (item.into().0, Box::new(move |player| action.run(player))),
        );
        self
    }
}

pub(crate) fn show(player: Player, menu: ChestMenu) {
    let mut slots = Vec::with_capacity(menu.slots.len());
    let mut works = BTreeMap::new();
    for (slot, (item, work)) in menu.slots {
        slots.push(ChestSlot { slot, item });
        works.insert(slot, work);
    }
    let id = menu::open(player, OpenKind::Chest(works));
    order(Order::ShowChest(
        player.0,
        ChestMenuData {
            menu: id,
            title: menu.title,
            rows: menu.rows,
            slots,
        },
    ));
}
