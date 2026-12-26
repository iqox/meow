use std::collections::BTreeMap;

use xo_player::{
    Click, Control, Death, Impact, Level, Module, PlaySession, PlayerId, PlayerProfile, Projectile,
    Sound, Struck, highest_enchantment_level,
};
use xo_protocol::{ACTOR_EVENT_FISH_HOOK_BITE, Enchantment, GameMode, ItemStack};

use crate::experience::points_between;

const ROD: &str = "minecraft:fishing_rod";
const HOOK_KIND: &str = "fishing_hook";
const HOOK_SPEED: f32 = 1.0;
const HOOK_GRAVITY: f32 = 0.07;
const HOOK_DRAG: f32 = 0.05;
const MAX_HOOK_DISTANCE: f32 = 33.0;
const MIN_WAIT_TICKS: u16 = 100;
const MAX_WAIT_TICKS: u16 = 600;
const LURE_STEP_TICKS: u16 = 100;
const LOWEST_WAIT_TICKS: u16 = 20;
const MIN_BITE_TICKS: u16 = 20;
const MAX_BITE_TICKS: u16 = 40;
const BITE_DIP: f32 = 0.1;
const WATER_PROBE: f32 = 0.05;
const PRIZE_SURFACE_OFFSET: f32 = 0.02;
const HOOKED_HEIGHT_RATIO: f32 = 0.5;
const PULL_SCALE: f32 = 0.1;
const PULL_UP_SCALE: f32 = 0.08;
const XP_MIN: u8 = 1;
const XP_MAX: u8 = 6;
const SPLASH_SOUND: &str = "random.splash";
const XP_SOUND: &str = "random.orb";
const FISH_WEIGHT: f64 = 85.0;
const JUNK_WEIGHT: f64 = 10.0;
const TREASURE_WEIGHT: f64 = 5.0;
const LUCK_FISH_DELTA: f64 = -0.15;
const LUCK_JUNK_DELTA: f64 = -1.95;
const LUCK_TREASURE_DELTA: f64 = 2.1;
const WEAR_PRIZE: u32 = 1;
const WEAR_BLOCK: u32 = 2;
const WEAR_PLAYER: u32 = 5;

const FISH: [(&str, u32); 4] = [
    ("cod", 60),
    ("salmon", 25),
    ("tropical_fish", 2),
    ("pufferfish", 13),
];

#[derive(Clone, Copy)]
enum JunkKind {
    Plain,
    WornBoots,
    WaterPotion,
}

const JUNK: [(&str, u32, JunkKind); 11] = [
    ("bowl", 10, JunkKind::Plain),
    ("leather", 10, JunkKind::Plain),
    ("leather_boots", 10, JunkKind::WornBoots),
    ("rotten_flesh", 10, JunkKind::Plain),
    ("stick", 5, JunkKind::Plain),
    ("string", 5, JunkKind::Plain),
    ("potion", 10, JunkKind::WaterPotion),
    ("bone", 10, JunkKind::Plain),
    ("ink_sac", 1, JunkKind::Plain),
    ("tripwire_hook", 10, JunkKind::Plain),
    ("waterlily", 17, JunkKind::Plain),
];

#[derive(Clone, Copy)]
enum TreasureKind {
    Plain,
    WornTool,
    EnchantedBook,
}

const TREASURE: [(&str, TreasureKind); 6] = [
    ("bow", TreasureKind::WornTool),
    ("fishing_rod", TreasureKind::WornTool),
    ("name_tag", TreasureKind::Plain),
    ("nautilus_shell", TreasureKind::Plain),
    ("saddle", TreasureKind::Plain),
    ("enchanted_book", TreasureKind::EnchantedBook),
];

#[derive(Clone, Copy, Debug)]
enum HookState {
    Flying,
    Water { surface: f32, wait: u16, bite: u16 },
    Block,
    Player(PlayerId),
}

#[derive(Clone, Copy, Debug)]
struct Hook {
    id: u64,
    state: HookState,
}

#[derive(Clone, Debug)]
pub struct Fishing {
    hooks: BTreeMap<PlayerId, Hook>,
    gives_experience: bool,
}

impl Default for Fishing {
    fn default() -> Self {
        Self {
            hooks: BTreeMap::new(),
            gives_experience: true,
        }
    }
}

impl Fishing {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[must_use]
pub fn module() -> Fishing {
    Fishing::default()
}

pub(crate) fn without_experience() -> Fishing {
    Fishing {
        gives_experience: false,
        ..Fishing::default()
    }
}

impl Module for Fishing {
    type Player = ();

    fn clicked(&mut self, level: &mut Control<'_, Self>, id: PlayerId, click: Click) {
        if click.is_answered {
            return;
        }
        let Some(held) = held_rod(level, id) else {
            return;
        };
        if let Some(hook) = self.hooks.remove(&id) {
            self.pull(level, id, hook, &held);
        } else {
            self.cast(level, id);
        }
    }

    fn held(&mut self, level: &mut Control<'_, Self>, id: PlayerId, _: u8) {
        if self.hooks.contains_key(&id)
            && held_rod(level, id).is_none()
            && let Some(hook) = self.hooks.remove(&id)
        {
            level.remove_projectile(hook.id);
        }
    }

    fn died(&mut self, level: &mut Control<'_, Self>, id: PlayerId, _: &Death) {
        self.clear_for(level, id);
    }

    fn left(&mut self, level: &mut Control<'_, Self>, id: PlayerId, _: &PlayerProfile) {
        self.clear_for(level, id);
    }

    fn stopping(&mut self, level: &mut Control<'_, Self>) {
        for (_, hook) in std::mem::take(&mut self.hooks) {
            level.remove_projectile(hook.id);
        }
    }

    fn projectile_hit(&mut self, level: &mut Control<'_, Self>, impact: &Impact) {
        let Some(thrower) = impact.thrower else {
            return;
        };
        let Some(hook) = self.hooks.get_mut(&thrower) else {
            return;
        };
        if hook.id != impact.id || !matches!(hook.state, HookState::Flying) {
            return;
        }
        match impact.struck {
            Struck::Block { .. } => {
                hook.state = HookState::Block;
            }
            Struck::Player(victim) => {
                let is_hookable = level
                    .player(thrower)
                    .is_some_and(|mut player| player.may_hurt(victim));
                if is_hookable {
                    hook.state = HookState::Player(victim);
                } else {
                    self.hooks.remove(&thrower);
                    level.remove_projectile(impact.id);
                }
            }
        }
    }

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        let ids: Vec<PlayerId> = self.hooks.keys().copied().collect();
        for id in ids {
            let Some(mut hook) = self.hooks.remove(&id) else {
                continue;
            };
            let Some(held) = held_rod(level, id) else {
                level.remove_projectile(hook.id);
                continue;
            };
            let Some(hook_pos) = level.projectile_position(hook.id) else {
                continue;
            };
            let Some(player_pos) = level.position(id) else {
                level.remove_projectile(hook.id);
                continue;
            };
            if point_distance(player_pos, hook_pos) > MAX_HOOK_DISTANCE {
                level.remove_projectile(hook.id);
                continue;
            }
            if step_hook(level, &held, &mut hook, hook_pos) {
                self.hooks.insert(id, hook);
            } else {
                level.remove_projectile(hook.id);
            }
        }
    }
}

impl Fishing {
    fn cast(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        let hook = Projectile::new(HOOK_KIND)
            .with_gravity(HOOK_GRAVITY)
            .with_drag(HOOK_DRAG)
            .parks();
        let Some(mut player) = level.player(id) else {
            return;
        };
        let Some(proj_id) = player.throw(hook, HOOK_SPEED) else {
            return;
        };
        self.hooks.insert(
            id,
            Hook {
                id: proj_id,
                state: HookState::Flying,
            },
        );
    }

    fn pull(&self, level: &mut Control<'_, Self>, id: PlayerId, hook: Hook, rod: &ItemStack) {
        let hook_pos = level.projectile_position(hook.id);
        level.remove_projectile(hook.id);
        let blows = match hook.state {
            HookState::Water { surface, bite, .. } if bite > 0 => {
                if let (Some(player_pos), Some(hook_pos)) = (level.position(id), hook_pos) {
                    let luck = rod.enchantment_level(Enchantment::LuckOfTheSea);
                    if let Some(prize) = choose_prize(level, luck) {
                        let spawn = [
                            hook_pos[0],
                            hook_pos[1].max(surface + PRIZE_SURFACE_OFFSET),
                            hook_pos[2],
                        ];
                        let velocity = pull_velocity(player_pos, hook_pos);
                        level.drop_item_at(spawn, velocity, prize);
                    }
                    if self.gives_experience && !Level::is_puppet(id) {
                        let points = points_between(XP_MIN, XP_MAX, level.roll());
                        if let Some(mut player) = level.player(id)
                            && let Some(experience) = player.session().map(PlaySession::experience)
                        {
                            player.set_experience(experience.plus(points));
                            player.play_sound(&Sound::new(XP_SOUND));
                        }
                    }
                }
                WEAR_PRIZE
            }
            HookState::Block => WEAR_BLOCK,
            HookState::Player(victim) => {
                let thrower_pos = level.position(id);
                let victim_pos = level.position(victim);
                let can_pull = level
                    .player(id)
                    .is_some_and(|mut player| player.may_hurt(victim));
                if can_pull
                    && let (Some(thrower_pos), Some(victim_pos)) = (thrower_pos, victim_pos)
                    && let Some(mut target) = level.player(victim)
                {
                    target.push(pull_velocity(thrower_pos, victim_pos));
                }
                WEAR_PLAYER
            }
            HookState::Flying | HookState::Water { .. } => 0,
        };
        if blows > 0
            && let Some(mut player) = level.player(id)
        {
            player.damage_held(blows);
        }
    }

    fn clear_for(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        if let Some(hook) = self.hooks.remove(&id) {
            level.remove_projectile(hook.id);
        }
        let hooked: Vec<PlayerId> = self
            .hooks
            .iter()
            .filter(|(_, hook)| matches!(hook.state, HookState::Player(victim) if victim == id))
            .map(|(thrower, _)| *thrower)
            .collect();
        for thrower in hooked {
            if let Some(hook) = self.hooks.remove(&thrower) {
                level.remove_projectile(hook.id);
            }
        }
    }
}

fn step_hook(
    level: &mut Control<'_, Fishing>,
    held: &ItemStack,
    hook: &mut Hook,
    hook_pos: [f32; 3],
) -> bool {
    match &mut hook.state {
        HookState::Flying => {
            if let Some(surface) = level.water_surface(hook_pos) {
                let lure = held.enchantment_level(Enchantment::Lure);
                let wait = wait_ticks(lure, level.roll());
                hook.state = HookState::Water {
                    surface,
                    wait,
                    bite: 0,
                };
                level.move_projectile(hook.id, [hook_pos[0], surface, hook_pos[2]]);
            }
            true
        }
        HookState::Water {
            surface,
            wait,
            bite,
        } => {
            if level
                .water_surface([hook_pos[0], *surface - WATER_PROBE, hook_pos[2]])
                .is_none()
            {
                return false;
            }
            if *bite > 0 {
                *bite -= 1;
                if *bite == 0 {
                    level.move_projectile(hook.id, [hook_pos[0], *surface, hook_pos[2]]);
                    let lure = held.enchantment_level(Enchantment::Lure);
                    *wait = wait_ticks(lure, level.roll());
                }
                return true;
            }
            *wait = wait.saturating_sub(1);
            if *wait == 0 {
                *bite = ticks_between(MIN_BITE_TICKS, MAX_BITE_TICKS, level.roll());
                let dipped = [hook_pos[0], *surface - BITE_DIP, hook_pos[2]];
                level.move_projectile(hook.id, dipped);
                level.actor_event(dipped, hook.id, ACTOR_EVENT_FISH_HOOK_BITE, 0);
                level.play_sound(&Sound::new(SPLASH_SOUND), dipped);
            }
            true
        }
        HookState::Block => true,
        HookState::Player(victim) => {
            let Some(target_pos) = hooked_point(level, *victim) else {
                return false;
            };
            if target_pos != hook_pos {
                level.move_projectile(hook.id, target_pos);
            }
            true
        }
    }
}

fn held_rod(level: &Level, id: PlayerId) -> Option<ItemStack> {
    let session = level.player(id)?;
    if !session.is_alive() || session.game_mode() == GameMode::Spectator {
        return None;
    }
    let held = session.inventory().held()?;
    (level.item_name(held) == Some(ROD)).then(|| held.clone())
}

fn hooked_point(level: &Level, victim: PlayerId) -> Option<[f32; 3]> {
    let session = level.player(victim)?;
    if !session.is_alive()
        || matches!(
            session.game_mode(),
            GameMode::Creative | GameMode::Spectator
        )
    {
        return None;
    }
    let [x, y, z] = session.position();
    Some([x, y + session.pose().height() * HOOKED_HEIGHT_RATIO, z])
}

fn point_distance(left: [f32; 3], right: [f32; 3]) -> f32 {
    left.iter()
        .zip(right)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f32>()
        .sqrt()
}

fn pull_velocity(target: [f32; 3], origin: [f32; 3]) -> [f32; 3] {
    let diff: [f32; 3] = std::array::from_fn(|axis| target[axis] - origin[axis]);
    let distance = point_distance(target, origin);
    [
        diff[0] * PULL_SCALE,
        diff[1] * PULL_SCALE + distance.sqrt() * PULL_UP_SCALE,
        diff[2] * PULL_SCALE,
    ]
}

fn wait_ticks(lure: u8, roll: f64) -> u16 {
    let raw = ticks_between(MIN_WAIT_TICKS, MAX_WAIT_TICKS, roll);
    raw.saturating_sub(LURE_STEP_TICKS.saturating_mul(u16::from(lure)))
        .max(LOWEST_WAIT_TICKS)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn ticks_between(low: u16, high: u16, roll: f64) -> u16 {
    let choices = f64::from(high - low) + 1.0;
    high.min(low + (roll * choices) as u16)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn index_below(len: usize, roll: f64) -> usize {
    if len == 0 {
        return 0;
    }
    ((roll * len as f64) as usize).min(len - 1)
}

fn choose_prize(level: &mut Control<'_, Fishing>, luck: u8) -> Option<ItemStack> {
    let luck = f64::from(luck);
    let fish = (FISH_WEIGHT + LUCK_FISH_DELTA * luck).max(0.0);
    let junk = (JUNK_WEIGHT + LUCK_JUNK_DELTA * luck).max(0.0);
    let treasure = (TREASURE_WEIGHT + LUCK_TREASURE_DELTA * luck).max(0.0);
    let total = fish + junk + treasure;
    let pick = level.roll() * total;
    if total <= 0.0 || pick < fish {
        choose_fish(level)
    } else if pick < fish + junk {
        choose_junk(level)
    } else {
        choose_treasure(level)
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn pick_weighted<T: Copy>(entries: &[(T, u32)], roll: f64) -> Option<T> {
    let total: u32 = entries.iter().map(|(_, weight)| *weight).sum();
    if total == 0 {
        return None;
    }
    let mut left = ((roll * f64::from(total)) as u32).min(total - 1);
    for &(entry, weight) in entries {
        if left < weight {
            return Some(entry);
        }
        left -= weight;
    }
    entries.last().map(|(entry, _)| *entry)
}

fn choose_fish(level: &mut Control<'_, Fishing>) -> Option<ItemStack> {
    let name = pick_weighted(&FISH, level.roll())?;
    level.item(name, 1)
}

fn choose_junk(level: &mut Control<'_, Fishing>) -> Option<ItemStack> {
    let weights: Vec<_> = JUNK
        .iter()
        .map(|&(name, weight, kind)| ((name, kind), weight))
        .collect();
    let (name, kind) = pick_weighted(&weights, level.roll())?;
    let stack = level.item(name, 1)?;
    Some(match kind {
        JunkKind::Plain => stack,
        JunkKind::WaterPotion => ItemStack {
            metadata: 0,
            ..stack
        },
        JunkKind::WornBoots => worn_item(level, stack),
    })
}

fn choose_treasure(level: &mut Control<'_, Fishing>) -> Option<ItemStack> {
    let index = index_below(TREASURE.len(), level.roll());
    let (name, kind) = TREASURE[index];
    let stack = level.item(name, 1)?;
    Some(match kind {
        TreasureKind::Plain => stack,
        TreasureKind::WornTool => worn_item(level, stack),
        TreasureKind::EnchantedBook => {
            let ench_index = index_below(Enchantment::ALL.len(), level.roll());
            let enchantment = Enchantment::ALL[ench_index];
            let highest = highest_enchantment_level(enchantment);
            let power = u8::try_from(points_between(1, highest, level.roll())).unwrap_or(1);
            stack.enchanted(enchantment, power)
        }
    })
}

fn worn_item(level: &mut Control<'_, Fishing>, stack: ItemStack) -> ItemStack {
    let uses = level.durability(stack.network_id).unwrap_or(1);
    let max_damage = uses.saturating_sub(1).max(1);
    let damage = ticks_between(1, max_damage, level.roll());
    stack.with_damage(i32::from(damage))
}
