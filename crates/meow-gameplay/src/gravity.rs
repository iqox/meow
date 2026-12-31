use std::collections::BTreeSet;

use meow_player::{Control, Level, Module};
use meow_world::BlockSet;

const FALLING: [&str; 3] = ["minecraft:sand", "minecraft:red_sand", "minecraft:gravel"];
const POWDER: &str = "_concrete_powder";
const CONCRETE: &str = "_concrete";
const WATER: [&str; 2] = ["minecraft:water", "minecraft:flowing_water"];
const POWDER_DELAY: u32 = 2;
const BESIDE: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

#[derive(Default)]
pub struct Gravity {
    falling: BlockSet,
    powder: BlockSet,
}

#[must_use]
pub fn module() -> Gravity {
    Gravity::default()
}

impl Module for Gravity {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        self.falling = level.blocks_named(|name| FALLING.contains(&name));
        self.powder = level.blocks_named(|name| name.ends_with(POWDER));
    }

    fn settled(&mut self, level: &mut Control<'_, Self>, changed: &[[i32; 3]]) {
        let mut changed_positions = None;
        for position in changed {
            let world = level.world();
            let above = beside(*position, [0, 1, 0]);
            if world
                .block(*position)
                .is_some_and(|block| self.falling.contains(block))
            {
                level.schedule(*position, 1);
            }
            if level
                .world()
                .block(above)
                .is_some_and(|block| self.falling.contains(block))
                && level.terrain().is_replaceable(*position)
                && !changed_positions
                    .get_or_insert_with(|| changed.iter().copied().collect::<BTreeSet<_>>())
                    .contains(&above)
            {
                level.drop_block(above);
            }
            let around = BESIDE.map(|side| beside(*position, side));
            for place in around.into_iter().chain([*position]) {
                let block = level.world().block(place);
                if block.is_some_and(|block| self.powder.contains(block)) {
                    level.schedule(place, POWDER_DELAY);
                }
            }
        }
    }

    fn due(&mut self, level: &mut Control<'_, Self>, position: [i32; 3]) {
        let block = level.world().block(position);
        if !block.is_some_and(|block| self.falling.contains(block) || self.powder.contains(block)) {
            return;
        }
        let terrain = level.terrain();
        let powder = terrain
            .name_at(position)
            .and_then(|name| name.strip_suffix(POWDER));
        let concrete = powder.and_then(|colour| level.block(&format!("{colour}{CONCRETE}")));
        let is_wet = BESIDE
            .iter()
            .any(|side| side[1] >= 0 && is_water(level, beside(position, *side)));
        let falls = terrain.is_replaceable(beside(position, [0, -1, 0]));
        match concrete {
            Some(concrete) if is_wet => {
                let _ = level.set_block(position, concrete);
            }
            Some(concrete) if falls => {
                level.drop_block_hardening(position, concrete);
            }
            None if falls => {
                level.drop_block(position);
            }
            _ => {}
        }
    }
}

fn beside(position: [i32; 3], side: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|axis| position[axis].saturating_add(side[axis]))
}

fn is_water(level: &Level, position: [i32; 3]) -> bool {
    let world = level.world();
    let layers = [world.block(position), world.second_layer(position)];
    let mut names = layers
        .into_iter()
        .flatten()
        .filter_map(|block| level.terrain().name_of(block));
    names.any(|name| WATER.contains(&name))
}
