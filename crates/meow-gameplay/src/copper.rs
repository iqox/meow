use meow_player::{Control, Level, Particle, PlayerId};
use meow_protocol::GameMode;
use meow_world::BlockSet;

use crate::plants::{Plants, center};

pub(crate) const WAX: &str = "minecraft:honeycomb";
const WAXED: &str = "waxed_";
const AGES: [&str; 4] = ["", "exposed_", "weathered_", "oxidized_"];
const DOOR: &str = "copper_door";
const UPPER: &str = "upper_block_bit";
const WITH_CONTENTS: [&str; 2] = ["copper_chest", "copper_golem_statue"];

const PRE_WEATHERING_CHANCE: f64 = 64.0 / 1125.0;
const FRESH_CHANCE: f64 = 0.75;
const REACH: i32 = 4;

#[derive(Default)]
pub(crate) struct CopperAges([BlockSet; AGES.len()]);

impl CopperAges {
    pub(crate) fn of(level: &Level) -> Self {
        Self(std::array::from_fn(|age| {
            level.blocks_named(|name| age_of(level, name) == Some(age))
        }))
    }

    pub(crate) fn of_block(&self, block: u32) -> Option<usize> {
        self.0.iter().position(|blocks| blocks.contains(block))
    }

    pub(crate) fn weather(&self, level: &mut Control<'_, Plants>, position: [i32; 3], age: usize) {
        if level.roll() >= PRE_WEATHERING_CHANCE {
            return;
        }
        let Some(chance) = self.chance(level, position, age) else {
            return;
        };
        if level.roll() < chance
            && let Some(changes) = weathered(level, position, age)
        {
            let _ = level.set_blocks(&changes);
        }
    }

    fn chance(&self, level: &Level, [x, y, z]: [i32; 3], age: usize) -> Option<f64> {
        let (mut all, mut older) = (1_u32, 1_u32);
        for side_x in -REACH..=REACH {
            let left = REACH - side_x.abs();
            for side_y in -left..=left {
                let left = left - side_y.abs();
                for side_z in -left..=left {
                    let place = [x + side_x, y + side_y, z + side_z];
                    let other = level.world().block(place);
                    let Some(other) = other.and_then(|block| self.of_block(block)) else {
                        continue;
                    };
                    if other < age {
                        return None;
                    }
                    all += u32::from(place != [x, y, z]);
                    older += u32::from(other > age);
                }
            }
        }
        let share = f64::from(older) / f64::from(all);
        Some(share * share * if age == 0 { FRESH_CHANCE } else { 1.0 })
    }
}

pub(crate) fn can_age(level: &Level, name: &str) -> bool {
    age_of(level, name).is_some_and(|age| age + 1 < AGES.len())
}

fn age_of(level: &Level, name: &str) -> Option<usize> {
    let name = name.strip_prefix("minecraft:")?;
    if !name.contains("copper")
        || name.starts_with(WAXED)
        || WITH_CONTENTS.iter().any(|kind| name.ends_with(kind))
    {
        return None;
    }
    let old = AGES.iter().skip(1).position(|age| name.starts_with(age));
    let exposed = format!("minecraft:{}", aged(name, 1));
    old.map(|age| age + 1)
        .or_else(|| level.block(&exposed).map(|_| 0))
}

fn aged(name: &str, age: usize) -> String {
    let bare = AGES.iter().skip(1).find_map(|old| name.strip_prefix(old));
    let bare = match bare.unwrap_or(name) {
        "copper_block" => "copper",
        bare => bare,
    };
    format!("{}{bare}", AGES.get(age).copied().unwrap_or_default())
}

fn weathered(level: &Level, position: [i32; 3], age: usize) -> Option<Changes> {
    let block = level.world().block(position)?;
    let name = level.terrain().name_of(block)?.strip_prefix("minecraft:")?;
    if name.ends_with(DOOR) && level.block_property(block, UPPER) == Some(1) {
        return None;
    }
    replaced(level, position, &aged(name, age + 1))
}

fn replaced(level: &Level, position: [i32; 3], next: &str) -> Option<Changes> {
    let block = level.world().block(position)?;
    let name = level.terrain().name_of(block)?;
    let mut changes = vec![(position, level.with_name(block, next)?)];
    if name.ends_with(DOOR) {
        let [x, y, z] = position;
        let is_upper = level.block_property(block, UPPER) == Some(1);
        let other = [x, if is_upper { y - 1 } else { y + 1 }, z];
        let half = level.world().block(other)?;
        if level.terrain().name_of(half) == Some(name) {
            changes.push((other, level.with_name(half, next)?));
        }
    }
    Some(changes)
}

type Changes = Vec<([i32; 3], u32)>;

pub(crate) fn treat(
    level: &mut Control<'_, Plants>,
    id: PlayerId,
    position: [i32; 3],
    is_axe: bool,
) {
    let Some((changes, particle)) = treated(level, position, is_axe) else {
        return;
    };
    let Some(mut player) = level.player(id) else {
        return;
    };
    let is_allowed = changes
        .iter()
        .all(|(place, block)| player.may_break(*place) && player.may_place(*place, *block));
    if !is_allowed || level.set_blocks(&changes).is_err() {
        return;
    }
    level.show_effect(&particle, center(position));
    if let Some(mut player) = level.player(id) {
        if is_axe {
            player.damage_held(1);
        } else if player
            .session()
            .is_some_and(|session| session.game_mode() != GameMode::Creative)
        {
            player.take_item(WAX, 1);
        }
    }
}

fn treated(level: &Level, position: [i32; 3], is_axe: bool) -> Option<(Changes, Particle)> {
    let block = level.world().block(position)?;
    let name = level.terrain().name_of(block)?.strip_prefix("minecraft:")?;
    if WITH_CONTENTS.iter().any(|kind| name.ends_with(kind)) {
        return None;
    }
    let (next, particle) = match (is_axe, name.strip_prefix(WAXED)) {
        (true, Some(bare)) => (bare.to_owned(), Particle::wax_off()),
        (true, None) => (scraped(name)?, Particle::scrape()),
        (false, None) if name == "copper_block" => ("waxed_copper".to_owned(), Particle::wax_on()),
        (false, None) => (format!("{WAXED}{name}"), Particle::wax_on()),
        (false, Some(_)) => return None,
    };
    let next = match next.as_str() {
        "copper" => "copper_block",
        next => next,
    };
    Some((replaced(level, position, next)?, particle))
}

fn scraped(name: &str) -> Option<String> {
    AGES.windows(2).find_map(|ages| {
        let bare = name.strip_prefix(ages[1]).filter(|_| !ages[1].is_empty())?;
        Some(format!("{}{bare}", ages[0]))
    })
}
