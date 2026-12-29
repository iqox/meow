use std::collections::{BTreeMap, BTreeSet};

use xo_protocol::{GamePacket, ItemStack};
use xo_world::World;

use super::{Control, Level, Member, MemberState, PlayerId};
use crate::frame::framed;
use crate::inventory::{INVENTORY_SLOTS, PlayerInventory};
use crate::map_picture::{MAP_ITEM, MapPicture, map_in_tag, map_of, with_map};
use crate::module::Module;
use crate::record::{NAME, TAG};

impl Level {
    #[must_use]
    pub fn map_item(&self, name: &str) -> Option<ItemStack> {
        let mut items = self.catalog.items.iter();
        let entry = items.find(|entry| entry.name == MAP_ITEM)?;
        let stack = ItemStack {
            network_id: i32::from(entry.runtime_id),
            count: 1,
            metadata: 0,
            block_runtime_id: 0,
            nbt: None,
        };
        Some(with_map(stack, name))
    }

    pub(super) fn ask_map(&mut self, id: PlayerId, map: i64) {
        if Self::is_puppet(id) || !self.pictures.has(map) {
            return;
        }
        let Some(Member {
            state: MemberState::Playing(session),
            maps,
            ..
        }) = self.members.get_mut(&id)
        else {
            return;
        };
        let inventory = session.inventory();
        let offhand = inventory.offhand();
        let carries = carries(inventory, &offhand.stack, map);
        let sees = || {
            session
                .chunks()
                .sent()
                .any(|chunk| framed_maps(&self.world, chunk).any(|id| id == map))
        };
        if maps.can_ask() && (carries || sees()) {
            maps.ask(map);
        }
    }

    pub(super) fn erase_map(&mut self, name: &str) -> bool {
        let Some(id) = self.pictures.erase(name) else {
            return false;
        };
        for member in self.members.values_mut() {
            member.maps.forget(id);
        }
        true
    }

    pub(super) fn show_maps(&mut self, views: &mut BTreeMap<PlayerId, Vec<GamePacket>>) {
        if self.pictures.is_empty() {
            return;
        }
        let mut by_chunk = BTreeMap::<_, BTreeSet<_>>::new();
        for (&id, member) in &mut self.members {
            if Self::is_puppet(id) {
                continue;
            }
            let Member { state, maps, .. } = member;
            let MemberState::Playing(session) = state else {
                continue;
            };
            let inventory = session.inventory();
            let offhand = inventory.offhand();
            let held = [inventory.held(), Some(&offhand.stack)];
            let held = held.into_iter().flatten().filter_map(map_of);
            let mut displayed = BTreeSet::new();
            for chunk in session.chunks().sent() {
                let maps = by_chunk.entry(chunk).or_insert_with(|| {
                    framed_maps(&self.world, chunk)
                        .filter(|id| self.pictures.has(*id))
                        .collect()
                });
                displayed.extend(maps.iter().copied());
            }
            let packets = maps.show(
                &self.pictures,
                held,
                displayed.iter().copied(),
                |map| displayed.contains(&map) || carries(inventory, &offhand.stack, map),
                self.ticks,
            );
            if !packets.is_empty() {
                views.entry(id).or_default().extend(packets);
            }
        }
    }
}

fn framed_maps(world: &World, chunk: [i32; 2]) -> impl Iterator<Item = i64> {
    world.block_data_in(chunk).filter_map(|(_, data)| {
        if !matches!(data.get("id")?.as_str()?, "ItemFrame" | "GlowItemFrame") {
            return None;
        }
        let item = framed(data)?;
        (item.get(NAME)?.as_str()? == MAP_ITEM).then_some(())?;
        map_in_tag(item.get(TAG)?)
    })
}

fn carries(inventory: &PlayerInventory, offhand: &ItemStack, map: i64) -> bool {
    let slots = (0..INVENTORY_SLOTS).filter_map(|slot| inventory.slot(slot));
    let mut stacks = slots.chain([offhand]).chain(inventory.cursor());
    stacks.any(|stack| map_of(stack) == Some(map))
}

impl<M: Module> Control<'_, M> {
    pub fn draw_map(&mut self, name: &str, picture: MapPicture) -> bool {
        !self.level.closed && self.level.pictures.draw(name, picture)
    }

    pub fn erase_map(&mut self, name: &str) -> bool {
        self.level.erase_map(name)
    }
}
