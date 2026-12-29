use std::collections::BTreeMap;

use xo_player::{
    BlockBreak, Control, Death, Experience, Level, Module, PlaySession, PlayerId, Sound,
};
use xo_protocol::{Enchantment, ItemStack};

const ORES: [(&str, u8, u8); 14] = [
    ("coal_ore", 0, 2),
    ("deepslate_coal_ore", 0, 2),
    ("diamond_ore", 3, 7),
    ("deepslate_diamond_ore", 3, 7),
    ("emerald_ore", 3, 7),
    ("deepslate_emerald_ore", 3, 7),
    ("lapis_ore", 2, 5),
    ("deepslate_lapis_ore", 2, 5),
    ("nether_gold_ore", 0, 1),
    ("quartz_ore", 2, 5),
    ("redstone_ore", 1, 5),
    ("deepslate_redstone_ore", 1, 5),
    ("lit_redstone_ore", 1, 5),
    ("lit_deepslate_redstone_ore", 1, 5),
];
const SMELTED: &str = include_str!("../data/experience.txt");
const POINTS_PER_LEVEL: u32 = 7;
const MOST_FOR_A_PLAYER: u32 = 100;
const DAMAGE_PER_POINT: u32 = 2;

#[derive(Clone, Copy, Debug)]
enum Place {
    Held(usize),
    Armour(usize),
    Offhand,
}

#[derive(Clone, Copy, Debug)]
struct Ore {
    low: u8,
    high: u8,
}

#[derive(Debug, Default)]
pub struct Rewards {
    ores: BTreeMap<u32, Ore>,
    whole: Vec<i32>,
    smelted: BTreeMap<i32, f64>,
}

#[must_use]
pub fn module() -> Rewards {
    Rewards::default()
}

impl Module for Rewards {
    type Player = ();

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        collect_orbs(level);
    }

    fn started(&mut self, level: &mut Control<'_, Self>) {
        for (name, low, high) in ORES {
            if let Some(block) = level.block(name) {
                self.ores.insert(block, Ore { low, high });
            }
            self.whole
                .extend(level.item(name, 1).map(|item| item.network_id));
        }
        for line in SMELTED.lines() {
            if let Some((name, points)) = line.split_once(' ')
                && let (Some(item), Ok(points)) = (level.item(name, 1), points.parse())
            {
                self.smelted.insert(item.network_id, points);
            }
        }
    }

    fn collected(
        &mut self,
        level: &mut Control<'_, Self>,
        _id: PlayerId,
        position: [i32; 3],
        stack: &ItemStack,
    ) {
        let each = self.smelted.get(&stack.network_id).copied();
        let points = whole_points(each.unwrap_or(0.0) * f64::from(stack.count), level.roll());
        let [x, y, z] = centre(position);
        level.drop_experience([x, y + 0.65, z], points);
    }

    fn broke(&mut self, level: &mut Control<'_, Self>, _id: PlayerId, broken: &BlockBreak) {
        let mut drops = broken.drops.iter();
        let is_whole = drops.any(|drop| self.whole.contains(&drop.network_id));
        if is_whole || broken.drops.is_empty() {
            return;
        }
        if let Some(ore) = self.ores.get(&broken.block) {
            let points = points_between(ore.low, ore.high, level.roll());
            level.drop_experience(centre(broken.position), points);
        }
    }

    fn died(&mut self, level: &mut Control<'_, Self>, id: PlayerId, death: &Death) {
        if death.keeps_items {
            return;
        }
        let Some(mut player) = level.player(id) else {
            return;
        };
        let lost = player.session().map(PlaySession::experience);
        player.set_experience(Experience::default());
        if death.killer.is_some()
            && let Some([x, y, z]) = level.death_position()
        {
            let lost = u32::from(lost.unwrap_or_default().level);
            level.drop_experience(
                [x, y + 0.5, z],
                (lost * POINTS_PER_LEVEL).min(MOST_FOR_A_PLAYER),
            );
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn centre(position: [i32; 3]) -> [f32; 3] {
    position.map(|axis| axis as f32 + 0.5)
}

pub(crate) fn collect_orbs<M: Module>(level: &mut Control<'_, M>) {
    for (id, points) in level.take_collected_experience() {
        reward(level, id, points);
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn points_between(low: u8, high: u8, roll: f64) -> u32 {
    let choices = f64::from(high - low) + 1.0;
    u32::from(high).min(u32::from(low) + (roll * choices) as u32)
}

pub(crate) fn reward<M: Module>(level: &mut Control<'_, M>, id: PlayerId, points: u32) {
    if points == 0 || Level::is_puppet(id) {
        return;
    }
    let points = mend(level, id, points);
    if let Some(mut player) = level.player(id)
        && let Some(experience) = player.session().map(PlaySession::experience)
    {
        player.set_experience(experience.plus(points));
        player.play_sound(&Sound::new("random.orb"));
    }
}

fn mend<M: Module>(level: &mut Control<'_, M>, id: PlayerId, points: u32) -> u32 {
    let mut worn = worn_items(level, id);
    if worn.is_empty() {
        return points;
    }
    let last = u8::try_from(worn.len() - 1).unwrap_or_default();
    let chosen = points_between(0, last, level.roll()) as usize;
    let (place, item) = worn.swap_remove(chosen);
    let damage = item.damage();
    let repaired =
        damage.min(i32::try_from(points.saturating_mul(DAMAGE_PER_POINT)).unwrap_or(i32::MAX));
    if let Some(mut player) = level.player(id) {
        let item = Some(item.with_damage(damage - repaired));
        match place {
            Place::Held(slot) => player.set_item(slot, item),
            Place::Armour(piece) => player.set_armour(piece, item),
            Place::Offhand => player.set_offhand(item),
        };
    }
    points - repaired.unsigned_abs().div_ceil(DAMAGE_PER_POINT)
}

fn worn_items(level: &Level, id: PlayerId) -> Vec<(Place, ItemStack)> {
    let Some(inventory) = level.player(id).map(PlaySession::inventory) else {
        return Vec::new();
    };
    let held = inventory.held().map(|item| {
        (
            Place::Held(usize::from(inventory.held_slot())),
            item.clone(),
        )
    });
    let armour = inventory.armour().into_iter().enumerate();
    held.into_iter()
        .chain([(Place::Offhand, inventory.offhand().stack)])
        .chain(armour.map(|(piece, item)| (Place::Armour(piece), item.stack)))
        .filter(|(_, item)| item.damage() > 0 && item.enchantment_level(Enchantment::Mending) > 0)
        .collect()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole_points(points: f64, roll: f64) -> u32 {
    points.floor() as u32 + u32::from(roll < points.fract())
}
