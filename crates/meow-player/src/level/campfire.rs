use meow_nbt::NbtTag;
use meow_protocol::{ItemStack, SpawnCatalog};
use meow_world::World;

use crate::level::Level;
use crate::placement::integer;
use crate::stored_item::{StoredStack, item_named, read_stored};

const OWNER: usize = usize::MAX;
const COOK_TICKS: u32 = 600;
const RETRY_TICKS: u32 = 20;
pub(crate) const ID: &str = "Campfire";
pub(crate) const SLOTS: [(&str, &str); 4] = [
    ("Item1", "ItemTime1"),
    ("Item2", "ItemTime2"),
    ("Item3", "ItemTime3"),
    ("Item4", "ItemTime4"),
];

pub(crate) fn is_campfire(name: &str) -> bool {
    matches!(name, "minecraft:campfire" | "minecraft:soul_campfire")
}

pub(crate) fn food(name: &str) -> Option<&'static str> {
    Some(match name {
        "minecraft:beef" => "minecraft:cooked_beef",
        "minecraft:chicken" => "minecraft:cooked_chicken",
        "minecraft:cod" => "minecraft:cooked_cod",
        "minecraft:kelp" => "minecraft:dried_kelp",
        "minecraft:mutton" => "minecraft:cooked_mutton",
        "minecraft:porkchop" => "minecraft:cooked_porkchop",
        "minecraft:potato" => "minecraft:baked_potato",
        "minecraft:rabbit" => "minecraft:cooked_rabbit",
        "minecraft:salmon" => "minecraft:cooked_salmon",
        _ => return None,
    })
}

pub(crate) fn is_lit(world: &World, catalog: &SpawnCatalog, position: [i32; 3]) -> bool {
    world
        .block(position)
        .and_then(|block| catalog.blocks.state(block))
        .is_some_and(|state| {
            is_campfire(&state.name)
                && state.states.get("extinguished").and_then(integer) == Some(0)
        })
}

pub(crate) fn contents(data: &NbtTag, catalog: &SpawnCatalog) -> Option<Vec<ItemStack>> {
    SLOTS
        .into_iter()
        .filter_map(|(slot, _)| data.get(slot))
        .map(|item| match read_stored(item, catalog) {
            StoredStack::Known(stack) => Some(Some(stack)),
            StoredStack::Empty => Some(None),
            StoredStack::Unknown => None,
        })
        .collect::<Option<Vec<_>>>()
        .map(|items| items.into_iter().flatten().collect())
}

pub(super) fn is_due(owner: usize) -> bool {
    owner == OWNER
}

impl Level {
    pub(crate) fn stir_campfire(&mut self, position: [i32; 3], finish: bool) {
        let elapsed = self
            .campfires
            .remove(&position)
            .flatten()
            .map_or(0, |start| self.ticks.saturating_sub(start));
        let Some(data) = self.world.block_data(position) else {
            return;
        };
        if data.get("id").and_then(NbtTag::as_str) != Some(ID)
            || !self.terrain().name_at(position).is_some_and(is_campfire)
        {
            return;
        }
        let NbtTag::Compound(mut fields) = (**data).clone() else {
            return;
        };
        let lit = is_lit(&self.world, &self.catalog, position);
        let mut cooked = Vec::new();
        let mut earliest = None;
        for (slot, time) in SLOTS {
            let Some(item) = fields.get(slot) else {
                continue;
            };
            let result = item
                .get("Name")
                .and_then(NbtTag::as_str)
                .and_then(food)
                .and_then(|name| item_named(name, &self.catalog));
            if result.is_none()
                || !matches!(read_stored(item, &self.catalog), StoredStack::Known(stack) if stack.count == 1 && stack.metadata == 0)
            {
                continue;
            }
            let remaining = fields
                .get(time)
                .and_then(NbtTag::as_i32)
                .map_or(COOK_TICKS, |saved| {
                    u32::try_from(saved)
                        .unwrap_or_default()
                        .min(COOK_TICKS)
                        .saturating_sub(u32::try_from(elapsed).unwrap_or(u32::MAX))
                });
            if let Some(result) = result.filter(|_| finish && lit && remaining == 0) {
                cooked.push((slot, time, result));
            } else {
                earliest =
                    Some(earliest.map_or(remaining, |earliest: u32| earliest.min(remaining)));
            }
            fields.insert(time.to_owned(), NbtTag::Int(remaining.cast_signed()));
        }
        let [x, y, z] = position;
        let above = [x, y + 1, z];
        let plan = if cooked.is_empty() {
            None
        } else {
            self.dropped
                .plan_scatter(&self.world, above, cooked.iter().map(|(_, _, item)| item))
        };
        if plan.is_some() {
            for (slot, time, _) in &cooked {
                fields.remove(*slot);
                fields.remove(*time);
            }
        } else if !cooked.is_empty() {
            let turn = (x ^ y ^ z.wrapping_mul(5)).unsigned_abs() % RETRY_TICKS;
            let retry = RETRY_TICKS + turn;
            earliest = Some(earliest.map_or(retry, |earliest| earliest.min(retry)));
        }
        let next = NbtTag::Compound(fields);
        if **data != next && self.world.set_block_data(position, next).is_err() {
            return;
        }
        if let Some(plan) = plan {
            self.dropped.apply_scatter(above, plan);
            self.share_block(position, None);
        }
        if lit && let Some(remaining) = earliest {
            self.campfires.insert(position, Some(self.ticks));
            if !self.schedule(OWNER, position, remaining) {
                self.settling.add(position);
            }
        }
    }

    pub(crate) fn store_campfires(&mut self) {
        let active: Vec<_> = self
            .campfires
            .iter()
            .filter_map(|(&position, start)| start.map(|_| position))
            .collect();
        for position in active {
            self.stir_campfire(position, false);
        }
    }

    pub(crate) fn pause_campfires(&mut self, is_used: impl Fn([i32; 3]) -> bool) {
        let changes: Vec<_> = self
            .campfires
            .iter()
            .filter_map(|(&position, start)| {
                let used = is_used(position);
                (used != start.is_some()).then_some((position, used))
            })
            .collect();
        for (position, used) in changes {
            self.stir_campfire(position, false);
            if !used && let Some(start) = self.campfires.get_mut(&position) {
                *start = None;
            }
        }
    }
}
