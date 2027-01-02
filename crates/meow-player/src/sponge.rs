use std::collections::{BTreeSet, VecDeque};

use meow_protocol::BlockPalette;
use meow_world::{World, column_position};

use crate::placement::is_water;
use crate::session::{BlockEffect, neighbour};

pub(crate) const SPONGE: &str = "minecraft:sponge";
pub(crate) const WET_SPONGE: &str = "minecraft:wet_sponge";
const FARTHEST_WATER: u8 = 7;
const MOST_WATER: usize = 64;

pub(crate) fn water_at(world: &World, blocks: &BlockPalette, position: [i32; 3]) -> bool {
    [world.block(position), world.second_layer(position)]
        .into_iter()
        .flatten()
        .any(|block| is_water(blocks, block))
}

pub(crate) fn water_to_absorb(
    world: &World,
    blocks: &BlockPalette,
    position: [i32; 3],
) -> Vec<[i32; 3]> {
    let mut visited = BTreeSet::from([position]);
    let mut next = VecDeque::from([(position, 0)]);
    let mut water = Vec::new();
    while let Some((place, distance)) = next.pop_front() {
        for beside in (0..6).filter_map(|face| neighbour(place, face)) {
            if !visited.insert(beside) || !water_at(world, blocks, beside) {
                continue;
            }
            water.push(beside);
            if water.len() == MOST_WATER {
                return water;
            }
            if distance + 1 < FARTHEST_WATER {
                next.push_back((beside, distance + 1));
            }
        }
    }
    water
}

pub(crate) fn absorb(
    world: &mut World,
    blocks: &BlockPalette,
    position: [i32; 3],
    water: &[[i32; 3]],
) -> bool {
    if water.is_empty()
        || !water
            .iter()
            .all(|place| world.is_editable(column_position(*place)))
        || !blocks
            .default_state(WET_SPONGE)
            .is_some_and(|wet| world.set_state(position, wet).is_ok())
    {
        return false;
    }
    let air = world.air();
    for &place in water {
        if world
            .second_layer(place)
            .is_some_and(|block| is_water(blocks, block))
        {
            let _ = world.drain(place);
        }
        if world
            .block(place)
            .is_some_and(|block| is_water(blocks, block))
        {
            let _ = world.set(place, air);
        }
    }
    true
}

pub(crate) const fn absorb_sound(position: [i32; 3]) -> BlockEffect {
    BlockEffect::Used {
        position,
        sound: "sponge.absorb",
        data: -1,
    }
}
