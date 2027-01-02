use std::collections::{BTreeMap, BTreeSet};

use meow_nbt::NbtTag;
use meow_protocol::{ContainerSetData, ItemStack};
use meow_world::World;

use crate::station::Station;

pub(crate) const FURNACE_SLOTS: usize = 3;
pub(crate) const INGREDIENT_SLOT: usize = 0;
pub(crate) const FUEL_SLOT: usize = 1;
pub(crate) const RESULT_SLOT: usize = 2;
pub(crate) const BREWING_SLOTS: usize = 5;
pub(crate) const REAGENT_SLOT: usize = 0;
pub(crate) const BOTTLE_SLOTS: std::ops::RangeInclusive<usize> = 1..=3;
pub(crate) const POWDER_SLOT: usize = 4;
pub(crate) const BREWING_ID: &str = "BrewingStand";
pub const BREW_TICKS: u16 = 400;
const POWDER_LEFT: &str = "FuelAmount";
const POWDER_TOTAL: &str = "FuelTotal";
const BURN_LEFT: &str = "BurnTime";
const BURN_TOTAL: &str = "BurnDuration";
const COOKED: &str = "CookTime";
const COOKED_KEY: i32 = 0;
const BURN_LEFT_KEY: i32 = 1;
const BURN_TOTAL_KEY: i32 = 2;
const COOLING_RATE: u16 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Furnace {
    pub station: Station,
    pub ingredient: Option<ItemStack>,
    pub fuel: Option<ItemStack>,
    pub result: Option<ItemStack>,
    pub burn_left: u16,
    pub burn_total: u16,
    pub cooked: u16,
    pub is_cooking: bool,
}

impl Furnace {
    #[doc(hidden)]
    #[must_use]
    pub fn cooling_ticks(&self) -> u16 {
        self.cooked.div_ceil(COOLING_RATE)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrewingStand {
    pub reagent: Option<ItemStack>,
    pub bottles: [Option<ItemStack>; 3],
    pub fuel: Option<ItemStack>,
    pub brews_left: u16,
    pub brews_total: u16,
    pub brewed: u16,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Heat {
    pub(crate) is_brewing_stand: bool,
    pub(crate) burn_left: u16,
    pub(crate) burn_total: u16,
    pub(crate) cooked: u16,
}

impl Heat {
    pub(crate) fn read(data: &NbtTag) -> Self {
        let ticks = |name| match data.get(name) {
            Some(NbtTag::Short(ticks)) => u16::try_from(*ticks).unwrap_or(0),
            _ => 0,
        };
        if data.get("id").and_then(NbtTag::as_str) == Some(BREWING_ID) {
            let left = ticks(COOKED).min(BREW_TICKS);
            return Self {
                is_brewing_stand: true,
                burn_left: ticks(POWDER_LEFT),
                burn_total: ticks(POWDER_TOTAL),
                cooked: if left == 0 { 0 } else { BREW_TICKS - left },
            };
        }
        Self {
            is_brewing_stand: false,
            burn_left: ticks(BURN_LEFT),
            burn_total: ticks(BURN_TOTAL),
            cooked: ticks(COOKED),
        }
    }

    pub(crate) fn write(self, data: NbtTag) -> Option<NbtTag> {
        let NbtTag::Compound(mut fields) = data else {
            return None;
        };
        let [left, total] = if self.is_brewing_stand {
            [POWDER_LEFT, POWDER_TOTAL]
        } else {
            [BURN_LEFT, BURN_TOTAL]
        };
        for (name, ticks) in [
            (left, self.burn_left),
            (total, self.burn_total),
            (COOKED, self.shown_time()),
        ] {
            let ticks = NbtTag::Short(i16::try_from(ticks).ok()?);
            fields.insert(name.to_owned(), ticks);
        }
        Some(NbtTag::Compound(fields))
    }

    const fn shown_time(self) -> u16 {
        if !self.is_brewing_stand || self.cooked == 0 {
            return self.cooked;
        }
        let left = BREW_TICKS.saturating_sub(self.cooked);
        if left == 0 { 1 } else { left }
    }

    fn after(self, ticks: u64, fire: Burning) -> Self {
        let ticks = u16::try_from(ticks).unwrap_or(u16::MAX);
        if self.is_brewing_stand {
            let cooked = self.cooked.saturating_add(ticks).min(BREW_TICKS);
            return Self { cooked, ..self };
        }
        let burnt = ticks.min(self.burn_left);
        let cooked = if fire.is_cooking {
            self.cooked.saturating_add(burnt)
        } else if self.burn_left == 0 {
            self.cooked
                .saturating_sub(ticks.saturating_mul(COOLING_RATE))
        } else {
            self.cooked
        };
        Self {
            burn_left: self.burn_left - burnt,
            cooked,
            ..self
        }
    }

    pub(crate) fn shown_since(self, last: Option<Self>, window: u8) -> Vec<ContainerSetData> {
        let values = |heat: Self| {
            [
                (COOKED_KEY, heat.shown_time()),
                (BURN_LEFT_KEY, heat.burn_left),
                (BURN_TOTAL_KEY, heat.burn_total),
            ]
        };
        let last = last.map(values);
        let changed = values(self)
            .into_iter()
            .filter(|value| last.is_none_or(|last| !last.contains(value)));
        changed
            .map(|(key, value)| ContainerSetData {
                window,
                key,
                value: value.into(),
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
struct Burning {
    since: u64,
    is_cooking: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Fires {
    burning: BTreeMap<[i32; 3], Burning>,
    paused: BTreeSet<[i32; 3]>,
}

impl Fires {
    pub(crate) fn light(&mut self, position: [i32; 3], now: u64, is_cooking: bool) {
        let burning = Burning {
            since: now,
            is_cooking,
        };
        self.burning.insert(position, burning);
    }

    pub(crate) fn put_out(&mut self, position: [i32; 3]) {
        self.burning.remove(&position);
        self.paused.remove(&position);
    }

    pub(crate) fn heat(&self, position: [i32; 3], stored: Heat, now: u64) -> (Heat, bool) {
        match self.burning.get(&position) {
            Some(burning) => {
                let ticks = now.saturating_sub(burning.since);
                (stored.after(ticks, *burning), burning.is_cooking)
            }
            None => (stored, false),
        }
    }

    pub(crate) fn store(&mut self, world: &mut World, now: u64) {
        let positions: Vec<[i32; 3]> = self.burning.keys().copied().collect();
        for position in positions {
            self.store_one(world, position, now);
        }
    }

    fn store_one(&mut self, world: &mut World, position: [i32; 3], now: u64) {
        let Some(data) = world.block_data(position) else {
            self.burning.remove(&position);
            return;
        };
        let Some(fire) = self.burning.get_mut(&position) else {
            return;
        };
        let heat = Heat::read(data).after(now.saturating_sub(fire.since), *fire);
        let stored = heat.write((**data).clone());
        if stored.is_some_and(|stored| world.set_block_data(position, stored).is_ok()) {
            fire.since = now;
        }
    }

    pub(crate) fn pause(
        &mut self,
        world: &mut World,
        now: u64,
        is_used: impl Fn([i32; 3]) -> bool,
    ) -> Vec<[i32; 3]> {
        let unused = self.burning.keys().copied();
        let unused: Vec<[i32; 3]> = unused.filter(|position| !is_used(*position)).collect();
        for position in unused {
            self.store_one(world, position, now);
            self.burning.remove(&position);
            self.paused.insert(position);
        }
        self.paused
            .extract_if(.., |position| is_used(*position))
            .collect()
    }

    pub(crate) fn is_paused(&self, position: [i32; 3]) -> bool {
        self.paused.contains(&position)
    }

    pub(crate) fn resume(&mut self, position: [i32; 3]) {
        self.paused.remove(&position);
    }

    pub(crate) fn forget(&mut self, is_unloaded: impl Fn([i32; 3]) -> bool) {
        self.burning.retain(|position, _| !is_unloaded(*position));
        self.paused.retain(|position| !is_unloaded(*position));
    }
}
