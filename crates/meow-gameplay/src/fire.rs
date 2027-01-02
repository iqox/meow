use std::collections::BTreeSet;

use meow_player::{
    Blast, Cause, Click, Control, Impact, Level, Module, PlayerId, Projectile, Sound, Struck,
    Weather, Zone,
};
use meow_protocol::{Enchantment, GameMode, ItemStack};

use crate::light::sees_sky;
use crate::plants::center;

const FLINT: &str = "minecraft:flint_and_steel";
const FIRE_CHARGE: &str = "minecraft:fire_charge";
const TNT: &str = "minecraft:tnt";
const FIRE: &str = "minecraft:fire";
const SOUL_FIRE: &str = "minecraft:soul_fire";
const FLINT_SOUND: &str = "fire.ignite";
const FIRE_CHARGE_SOUND: &str = "mob.blaze.shoot";
const FUSE_SOUND: &str = "random.fuse";
const FIZZ_SOUND: &str = "random.fizz";
const FUSE_TICKS: u32 = 80;
const SHORTEST_CHAINED_FUSE: u32 = 10;
const CHAINED_FUSES: f64 = 20.0;
const HOP: [f32; 3] = [0.0, 0.2, 0.0];
const HALF_HEIGHT: f32 = 0.49;
const BLOCK_BLAST_HEIGHT: f32 = 0.0625;
const POWER: f32 = 4.0;
const BLAST_REACH: i32 = 8;
const MAX_BLASTS_PER_TICK: usize = 8;
const BURNING_STEP: f64 = 30.0;
const BURNING_VARIATION: f64 = 10.0;
const FADING_CHANCE: f64 = 1.0 / 12.0;
const PLANK_BURN_CHANCE: f64 = 1.0 / 8.0;
const AROUND: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

#[derive(Default)]
pub struct Fire;

#[must_use]
pub fn module() -> Fire {
    Fire
}

impl Module for Fire {
    type Player = ();

    fn applied(&mut self, level: &mut Control<'_, Self>, id: PlayerId, click: Click) {
        let shared: &Level = level;
        let held = shared
            .player(id)
            .and_then(|session| session.inventory().held());
        let (Some(held), Some(position)) = (held, click.block) else {
            return;
        };
        let Some(tool) = shared.item_name(held).map(str::to_owned) else {
            return;
        };
        let is_tnt = shared.terrain().name_at(position) == Some(TNT);
        let fire_aspect = held.enchantment_level(Enchantment::FireAspect) > 0;
        match tool.as_str() {
            FLINT | FIRE_CHARGE => {}
            _ if is_tnt && fire_aspect => {
                if may_change(level, id, position, None)
                    && prime(level, position, FUSE_TICKS, Some(id))
                    && let Some(mut player) = level.player(id)
                {
                    player.damage_held(1);
                }
                return;
            }
            _ if tool.ends_with("_shovel") => {
                put_out(level, id, position);
                return;
            }
            _ => return,
        }
        let is_lit = if is_tnt {
            may_change(level, id, position, None) && prime(level, position, FUSE_TICKS, Some(id))
        } else {
            light(level, id, position, click.face)
        };
        if is_lit {
            use_up(level, id, position, &tool);
        }
    }

    fn projectile_hit(&mut self, level: &mut Control<'_, Self>, impact: &Impact) {
        let Struck::Block { position, .. } = impact.struck else {
            return;
        };
        if impact.kind == "minecraft:arrow"
            && level.projectile_is_burning(impact.id)
            && level.terrain().name_at(position) == Some(TNT)
            && match impact.thrower {
                Some(id) => may_change(level, id, position, None),
                None => level.may_edit(Zone::between(position, position)),
            }
        {
            prime(level, position, FUSE_TICKS, impact.thrower);
        }
    }

    fn settled(&mut self, level: &mut Control<'_, Self>, changed: &[[i32; 3]]) {
        for position in changed {
            for place in
                std::iter::once(*position).chain(AROUND.map(|side| beside(*position, side)))
            {
                let Some(current @ (FIRE | SOUL_FIRE)) = level.terrain().name_at(place) else {
                    continue;
                };
                let ground_changed = beside(place, [0, -1, 0]) == *position;
                let expected = if is_soul_ground(level, place) {
                    SOUL_FIRE
                } else {
                    FIRE
                };
                if !holds_fire(level, place) {
                    if level.may_edit(Zone::between(place, place)) {
                        let _ = level.set_block(place, level.world().air());
                    }
                } else if ground_changed
                    && current != expected
                    && level.may_edit(Zone::between(place, place))
                    && let Some(flame) = level.block(expected)
                {
                    let _ = level.set_block(place, flame);
                    keep_burning(level, place);
                } else if *position == place
                    || ground_changed
                    || level.terrain().name_at(*position) == Some(TNT)
                {
                    keep_burning(level, place);
                }
            }
        }
    }

    fn due(&mut self, level: &mut Control<'_, Self>, position: [i32; 3]) {
        if !is_fire(level, position) {
            return;
        }
        for place in AROUND.map(|side| beside(position, side)) {
            if level.terrain().name_at(place) == Some(TNT)
                && level.may_edit(Zone::between(place, place))
            {
                prime(level, place, FUSE_TICKS, None);
            }
        }
        let is_rained_on = level.weather() != Weather::Clear && sees_sky(level, position);
        let wood_feeds_fire = !is_rained_on
            && level.terrain().name_at(position) == Some(FIRE)
            && burn_planks(level, position);
        let goes_out = !burns_forever(level, position)
            && (is_rained_on || (!wood_feeds_fire && level.roll() < FADING_CHANCE))
            && level.may_edit(Zone::between(position, position));
        if goes_out {
            let air = level.world().air();
            let _ = level.set_block(position, air);
        } else {
            keep_burning(level, position);
        }
    }

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        for ([x, y, z], lit_by) in level.ready_tnt(MAX_BLASTS_PER_TICK) {
            blow_up(level, [x, y, z], lit_by);
        }
    }
}

fn prime(
    level: &mut Control<'_, Fire>,
    position: [i32; 3],
    fuse: u32,
    lit_by: Option<PlayerId>,
) -> bool {
    let [x, _, z] = center(position);
    let [_, y, _] = position;
    #[allow(clippy::cast_precision_loss)]
    let start = [x, y as f32, z];
    let air = level.world().air();
    let Some(id) = level.launch(Projectile::primed_tnt(fuse), lit_by, start, HOP) else {
        return false;
    };
    let is_there = level.terrain().name_at(position) == Some(TNT);
    if is_there && level.set_block(position, air).is_err() {
        level.remove_projectile(id);
        return false;
    }
    level.play_sound(&Sound::new(FUSE_SOUND), start);
    true
}

fn burn_planks(level: &mut Control<'_, Fire>, flame: [i32; 3]) -> bool {
    let mut fed = false;
    let air = level.world().air();
    for place in AROUND.map(|side| beside(flame, side)) {
        let burns = level.terrain().name_at(place).is_some_and(|name| {
            name.starts_with("minecraft:") && name.ends_with("_planks") && feeds_fire(name)
        });
        if burns && level.may_edit(Zone::between(place, place)) {
            fed = true;
            if level.roll() < PLANK_BURN_CHANCE {
                let _ = level.set_block(place, air);
            }
        }
    }
    fed
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn blow_up(level: &mut Control<'_, Fire>, [x, y, z]: [f32; 3], lit_by: Option<PlayerId>) {
    let block_origin = [x, y + BLOCK_BLAST_HEIGHT, z];
    let breakable = if level.may_blast(block_origin, POWER) {
        breakable_around(level, block_origin.map(|axis| axis.floor() as i32))
    } else {
        BTreeSet::new()
    };
    let mut chained = Vec::new();
    let blast = level.explode_with_block_origin(
        [x, y + HALF_HEIGHT, z],
        block_origin,
        POWER,
        |place, name| {
            let breaks = breakable.contains(&place);
            if breaks && name == TNT {
                chained.push(place);
            }
            breaks
        },
    );
    let Some(blast) = blast else {
        return;
    };
    let cause = Cause::Explosion(lit_by.filter(|id| level.player(*id).is_some()));
    for hit in &blast.reached {
        if let Some(mut player) = level.player(hit.id) {
            let damage = player
                .session()
                .map_or(hit.damage, |session| session.resist(hit.damage, cause));
            player.hurt(damage, cause).push(hit.push);
        }
    }
    chained.retain(|place| {
        let fuse = SHORTEST_CHAINED_FUSE + (level.roll() * CHAINED_FUSES) as u32;
        prime(level, *place, fuse, lit_by)
    });
    scatter(level, blast, &chained);
}

fn breakable_around(level: &mut Control<'_, Fire>, [x, y, z]: [i32; 3]) -> BTreeSet<[i32; 3]> {
    let whole = Zone::between(
        [x - BLAST_REACH, y - BLAST_REACH, z - BLAST_REACH],
        [x + BLAST_REACH, y + BLAST_REACH, z + BLAST_REACH],
    );
    let is_free = level.may_edit(whole);
    let sides = || -BLAST_REACH..=BLAST_REACH;
    sides()
        .flat_map(|east| sides().map(move |up| [east, up]))
        .flat_map(|[east, up]| sides().map(move |south| [x + east, y + up, z + south]))
        .filter(|place| is_free || level.may_edit(Zone::between(*place, *place)))
        .collect()
}

fn scatter(level: &mut Control<'_, Fire>, blast: Blast, chained: &[[i32; 3]]) {
    let mut piles: Vec<([i32; 3], ItemStack)> = Vec::new();
    for (place, block) in blast.broken {
        if chained.contains(&place) {
            continue;
        }
        for drop in level.block_drops(block) {
            let same = piles.iter_mut().find(|(_, pile)| {
                let count = drop.count;
                *pile
                    == ItemStack {
                        count: pile.count,
                        ..drop.clone()
                    }
                    && count > 0
            });
            match same {
                Some((_, pile)) => pile.count = pile.count.saturating_add(drop.count),
                None => piles.push((place, drop)),
            }
        }
    }
    for (place, stack) in blast.spilled.into_iter().chain(piles) {
        level.drop_item(place, stack);
    }
}

fn light(level: &mut Control<'_, Fire>, id: PlayerId, position: [i32; 3], face: u8) -> bool {
    let kindled = level.world().block(position).and_then(|block| {
        let name = level.terrain().name_of(block)?;
        if name.ends_with("campfire") {
            level.with_block_property(block, "extinguished", 0)
        } else if name.ends_with("candle") || name.ends_with("candle_cake") {
            level.with_block_property(block, "lit", 1)
        } else {
            None
        }
        .filter(|kindled| *kindled != block)
    });
    if let Some(kindled) = kindled {
        return may_change(level, id, position, Some(kindled))
            && level.set_block(position, kindled).is_ok();
    }
    let Some(side) = AROUND.get(usize::from(face)) else {
        return false;
    };
    let place = beside(position, *side);
    let is_open = level.world().block(place) == Some(level.world().air());
    let is_soul = is_soul_ground(level, place);
    let flame = level.block(if is_soul { SOUL_FIRE } else { FIRE });
    let Some(flame) = flame.filter(|_| is_open && holds_fire(level, place)) else {
        return false;
    };
    may_change(level, id, place, Some(flame)) && level.set_block(place, flame).is_ok()
}

fn put_out(level: &mut Control<'_, Fire>, id: PlayerId, position: [i32; 3]) {
    let doused = level.world().block(position).and_then(|block| {
        let is_campfire = level.terrain().name_of(block)?.ends_with("campfire");
        let doused = level.with_block_property(block, "extinguished", 1)?;
        (is_campfire && doused != block).then_some(doused)
    });
    if let Some(doused) = doused
        && may_change(level, id, position, Some(doused))
        && level.set_block(position, doused).is_ok()
    {
        level.play_sound(&Sound::new(FIZZ_SOUND), center(position));
        if let Some(mut player) = level.player(id) {
            player.damage_held(1);
        }
    }
}

fn use_up(level: &mut Control<'_, Fire>, id: PlayerId, position: [i32; 3], tool: &str) {
    let sound = if tool == FLINT {
        FLINT_SOUND
    } else {
        FIRE_CHARGE_SOUND
    };
    level.play_sound(&Sound::new(sound), center(position));
    let Some(mut player) = level.player(id) else {
        return;
    };
    let mode = player.session().map(|session| session.game_mode());
    if tool == FLINT {
        player.damage_held(1);
    } else if mode == Some(GameMode::Survival) {
        player.take_item(FIRE_CHARGE, 1);
    }
}

fn may_change(
    level: &mut Control<'_, Fire>,
    id: PlayerId,
    position: [i32; 3],
    block: Option<u32>,
) -> bool {
    level.player(id).is_some_and(|mut player| match block {
        Some(block) => player.may_place(position, block),
        None => player.may_break(position),
    })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn keep_burning(level: &mut Control<'_, Fire>, position: [i32; 3]) {
    if burns_forever(level, position)
        && !AROUND
            .iter()
            .any(|side| level.terrain().name_at(beside(position, *side)) == Some(TNT))
    {
        return;
    }
    let ticks = BURNING_STEP + level.roll() * BURNING_VARIATION;
    level.schedule(position, ticks as u32);
}

fn is_fire(level: &Level, position: [i32; 3]) -> bool {
    matches!(level.terrain().name_at(position), Some(FIRE | SOUL_FIRE))
}

fn is_soul_ground(level: &Level, position: [i32; 3]) -> bool {
    let ground = level.terrain().name_at(beside(position, [0, -1, 0]));
    matches!(ground, Some("minecraft:soul_sand" | "minecraft:soul_soil"))
}

fn burns_forever(level: &Level, position: [i32; 3]) -> bool {
    let ground = level.terrain().name_at(beside(position, [0, -1, 0]));
    is_soul_ground(level, position)
        || matches!(ground, Some("minecraft:netherrack" | "minecraft:magma"))
}

fn holds_fire(level: &Level, position: [i32; 3]) -> bool {
    let ground = level.world().block(beside(position, [0, -1, 0]));
    ground.is_none_or(|ground| level.is_full_block(ground))
        || AROUND.iter().any(|side| {
            let name = level.terrain().name_at(beside(position, *side));
            name.is_some_and(feeds_fire)
        })
}

fn feeds_fire(name: &str) -> bool {
    let is_nether_wood = name.contains("crimson") || name.contains("warped");
    !is_nether_wood
        && ["_planks", "_log", "_wood", "_wool", "_leaves", "bookshelf"]
            .iter()
            .any(|kind| name.ends_with(kind))
        || matches!(name, TNT | "minecraft:hay_block" | "minecraft:coal_block")
}

fn beside(position: [i32; 3], side: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|axis| position[axis].saturating_add(side[axis]))
}
