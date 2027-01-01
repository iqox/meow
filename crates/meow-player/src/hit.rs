use meow_protocol::{Enchantment, ItemStack, MiningTable};

use crate::session::PlaySession;

pub const PUSH: f32 = 0.4;
pub const REACH: f32 = 3.0;

const BARE_HAND_DAMAGE: f32 = 1.0;
const CRITICAL_FACTOR: f32 = 1.5;
const PUSH_PER_LEVEL: f32 = 0.5;

const FIRST_BLOCKS: f32 = 3.0;
const MIDDLE_BLOCKS: f32 = 5.0;
const DENSITY_PER_BLOCK: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Strike {
    pub(crate) base: f32,
    pub(crate) bonus: f32,
    pub(crate) strength: f32,
    pub(crate) is_critical: bool,
    pub(crate) knockback_level: u8,
    pub(crate) smash: Option<Smash>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Smash {
    pub(crate) blocks: f32,
    pub(crate) wind_burst: u8,
}

impl Smash {
    fn harm(self, density: u8) -> f32 {
        let first = self.blocks.min(FIRST_BLOCKS);
        let middle = (self.blocks - FIRST_BLOCKS).clamp(0.0, MIDDLE_BLOCKS);
        let last = (self.blocks - FIRST_BLOCKS - MIDDLE_BLOCKS).max(0.0);
        let dense = DENSITY_PER_BLOCK * f32::from(density) * self.blocks;
        first * 4.0 + middle * 2.0 + last + dense
    }
}

impl Strike {
    pub(crate) fn with(
        held: Option<&ItemStack>,
        tools: &MiningTable,
        strength: f32,
        is_critical: bool,
        smashed_blocks: Option<f32>,
    ) -> Self {
        let tool = held.and_then(|held| tools.tool(held.network_id));
        let level = |enchantment| held.map_or(0, |held| held.enchantment_level(enchantment));
        let sharpness = level(Enchantment::Sharpness);
        let smash = smashed_blocks.map(|blocks| Smash {
            blocks,
            wind_burst: level(Enchantment::WindBurst),
        });
        let smash_harm = smash.map_or(0.0, |smash| smash.harm(level(Enchantment::Density)));
        Self {
            base: tool.map_or(BARE_HAND_DAMAGE, |tool| f32::from(tool.damage)),
            bonus: smash_harm
                + if sharpness > 0 {
                    (f32::from(sharpness) + 1.0) / 2.0
                } else {
                    0.0
                },
            strength,
            is_critical,
            knockback_level: level(Enchantment::Knockback),
            smash,
        }
    }

    pub(crate) fn power(&self) -> f32 {
        let factor = if self.is_critical {
            CRITICAL_FACTOR
        } else {
            1.0
        };
        (self.base * self.strength + self.bonus) * factor
    }
}

pub(crate) fn push_away(
    attacker: &PlaySession,
    victim: &PlaySession,
    [horizontal, vertical]: [f32; 2],
    knockback_level: u8,
) -> [f32; 3] {
    let [from_x, _, from_z] = attacker.position();
    let [x, _, z] = victim.position();
    let (away_x, away_z) = (x - from_x, z - from_z);
    let distance = away_x.hypot(away_z);
    let [away_x, away_z] = if distance > 0.0 {
        [away_x / distance, away_z / distance]
    } else {
        let yaw = attacker.rotation()[1].to_radians();
        [-yaw.sin(), yaw.cos()]
    };
    let force = if knockback_level > 0 {
        horizontal / 2.0 + PUSH_PER_LEVEL * f32::from(knockback_level)
    } else {
        horizontal
    };
    let force = force * (1.0 - victim.knockback_resistance());
    [away_x * force, vertical, away_z * force]
}
