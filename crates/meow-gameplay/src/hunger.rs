use std::collections::BTreeMap;

use meow_command::{Access, Argument, Call, Command, Parameter, ParameterKind};
use meow_player::{
    BlockBreak, Caller, Cause, Control, Damage, Death, Decision, Effect, Hunger, Level, Module,
    PlaySession, PlayerId, PlayerView, Reply, Sound,
};
use meow_protocol::{GameMode, ItemStack};

const TIRING: f32 = 4.0;
const HEALING: f32 = 6.0;
const SPRINTED_BLOCK: f32 = 0.1;
const SWUM_BLOCK: f32 = 0.01;
const JUMP: f32 = 0.05;
const SPRINTING_JUMP: f32 = 0.2;
const BLOW: f32 = 0.1;
const EFFECT_TICK: f32 = 0.005;
const BROKEN_BLOCK: f32 = 0.005;
const LONGEST_STEP: f32 = 10.0;

const CAKE: &str = "minecraft:cake";
const BITES: &str = "bite_counter";
const LAST_BITE: i32 = 6;
const SLICE_FOOD: u8 = 2;
const SLICE_SATURATION: f32 = 0.4;
const EATING_SOUND: &str = "random.burp";

const FULL: u8 = 20;
const ENOUGH_TO_HEAL: u8 = 18;
const QUICK_TICKS: u8 = 10;
const SLOW_TICKS: u8 = 80;
const PEACEFUL_HEAL_TICKS: u8 = 20;
const EASY_STARVATION: f32 = 10.0;
const NORMAL_STARVATION: f32 = 1.0;
const DIFFICULTIES: &[&str] = &["peaceful", "easy", "normal", "hard"];
const STARVATION: Cause = Cause::Other("starvation");

pub const FOODS: [(&str, u8, f32); 40] = [
    ("apple", 4, 2.4),
    ("baked_potato", 5, 6.0),
    ("beef", 3, 1.8),
    ("beetroot", 1, 1.2),
    ("beetroot_soup", 6, 7.2),
    ("bread", 5, 6.0),
    ("carrot", 3, 3.6),
    ("chicken", 2, 1.2),
    ("chorus_fruit", 4, 2.4),
    ("cod", 2, 0.4),
    ("cooked_beef", 8, 12.8),
    ("cooked_chicken", 6, 7.2),
    ("cooked_cod", 5, 6.0),
    ("cooked_mutton", 6, 9.6),
    ("cooked_porkchop", 8, 12.8),
    ("cooked_rabbit", 5, 6.0),
    ("cooked_salmon", 6, 9.6),
    ("cookie", 2, 0.4),
    ("dried_kelp", 1, 0.6),
    ("enchanted_golden_apple", 4, 9.6),
    ("glow_berries", 2, 0.4),
    ("golden_apple", 4, 9.6),
    ("golden_carrot", 6, 14.4),
    ("honey_bottle", 6, 1.2),
    ("melon_slice", 2, 1.2),
    ("mushroom_stew", 6, 7.2),
    ("mutton", 2, 1.2),
    ("poisonous_potato", 2, 1.2),
    ("porkchop", 3, 1.8),
    ("potato", 1, 0.6),
    ("pufferfish", 1, 0.2),
    ("pumpkin_pie", 8, 4.8),
    ("rabbit", 3, 1.8),
    ("rabbit_stew", 10, 12.0),
    ("rotten_flesh", 4, 0.8),
    ("salmon", 2, 0.4),
    ("spider_eye", 2, 3.2),
    ("suspicious_stew", 6, 7.2),
    ("sweet_berries", 2, 0.4),
    ("tropical_fish", 1, 0.2),
];

#[derive(Debug)]
pub struct Appetite {
    foods: BTreeMap<i32, (u8, f32)>,
    starvation: Starvation,
}

#[derive(Clone, Copy, Debug)]
enum Starvation {
    Above(f32),
    Normal,
    Peaceful,
}

impl Starvation {
    fn named(difficulty: &str) -> Option<Self> {
        Some(match difficulty {
            "peaceful" => Self::Peaceful,
            "easy" => Self::Above(EASY_STARVATION),
            "normal" => Self::Normal,
            "hard" => Self::Above(0.0),
            _ => return None,
        })
    }
}

#[must_use]
pub fn module() -> Appetite {
    Appetite {
        foods: BTreeMap::new(),
        starvation: Starvation::Above(EASY_STARVATION),
    }
}

impl Appetite {
    #[must_use]
    pub fn starving_down_to(self, health: f32) -> Self {
        Self {
            starvation: Starvation::Above(health),
            ..self
        }
    }

    #[must_use]
    pub fn normal(self) -> Self {
        Self {
            starvation: Starvation::Normal,
            ..self
        }
    }

    #[must_use]
    pub fn peaceful(self) -> Self {
        Self {
            starvation: Starvation::Peaceful,
            ..self
        }
    }

    fn exhaust(&self, level: &mut Control<'_, Self>, id: PlayerId, points: f32) {
        if matches!(self.starvation, Starvation::Peaceful) {
            return;
        }
        if let Some(hunger) = Level::player(level, id)
            .filter(|_| !Level::is_puppet(id))
            .and_then(hunger_of)
            && let Some(mut player) = level.player(id)
        {
            player.set_hunger(tired(hunger, points));
        }
    }

    fn pass_tick(&self, level: &mut Control<'_, Self>, id: PlayerId) {
        let Some(session) = Level::player(level, id) else {
            return;
        };
        let Some(hunger) = hunger_of(session) else {
            return;
        };
        let health = session.health();
        let is_hurt = session.natural_regeneration() && health < session.max_health();
        let is_quick = hunger.food == FULL && hunger.saturation > 0.0;
        let heals = is_hurt && hunger.food >= ENOUGH_TO_HEAL;
        let Some(ticks) = level.data(id) else {
            return;
        };
        if matches!(self.starvation, Starvation::Peaceful) {
            *ticks = (*ticks + 1) % PEACEFUL_HEAL_TICKS;
            let feeds = hunger.food < FULL && (*ticks).is_multiple_of(QUICK_TICKS);
            let heals = is_hurt && *ticks == 0;
            if (feeds || heals)
                && let Some(mut player) = level.player(id)
            {
                if feeds {
                    player.set_hunger(fed(hunger, 1, 0.0));
                }
                if heals {
                    player.heal(1.0);
                }
            }
            return;
        }
        if !heals && hunger.food > 0 {
            *ticks = 0;
            return;
        }
        *ticks += 1;
        if *ticks < if is_quick { QUICK_TICKS } else { SLOW_TICKS } {
            return;
        }
        *ticks = 0;
        let Some(mut player) = level.player(id) else {
            return;
        };
        if heals {
            let spent = if is_quick {
                hunger.saturation.min(HEALING)
            } else {
                HEALING
            };
            player.heal(spent / HEALING);
            player.set_hunger(tired(hunger, spent));
        } else {
            match self.starvation {
                Starvation::Above(limit) if health > limit => {
                    player.hurt(1.0, STARVATION);
                }
                Starvation::Normal if health > NORMAL_STARVATION => {
                    player.hurt((health - NORMAL_STARVATION).min(1.0), STARVATION);
                }
                _ => {}
            }
        }
    }
}

impl Module for Appetite {
    type Player = u8;

    fn commands(&self) -> Vec<Command> {
        let kind = ParameterKind::Choice {
            name: "Difficulty",
            values: DIFFICULTIES,
        };
        vec![Command {
            name: "difficulty",
            description: "Changes how hard hunger is in this world",
            aliases: &[],
            access: Access::Operator,
            overloads: vec![vec![Parameter::required("difficulty", kind)]],
        }]
    }

    fn run(
        &mut self,
        _: &mut Control<'_, Self>,
        _: Caller,
        call: &Call,
    ) -> Result<Vec<Reply>, Reply> {
        let Some(Argument::Choice(name)) = call.arguments.first() else {
            return Err(Reply::failed("The difficulty is missing"));
        };
        if let Some(starvation) = Starvation::named(name) {
            self.starvation = starvation;
        }
        Ok(vec![Reply::done(format!(
            "Changed the difficulty of this world to {name}"
        ))])
    }

    fn started(&mut self, level: &mut Control<'_, Self>) {
        for (name, food, saturation) in FOODS {
            if let Some(item) = level.item(name, 1) {
                self.foods.insert(item.network_id, (food, saturation));
            }
        }
    }

    fn joined(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        if let Some(mut player) = level.player(id)
            && let Some(hunger) = player.session().map(PlaySession::hunger)
        {
            player.set_hunger(hunger);
        }
    }

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        for id in level.players() {
            if !Level::is_puppet(id) {
                let effect = Level::player(level, id)
                    .map_or(0, |session| session.effect_level(Effect::Hunger));
                if effect > 0 {
                    self.exhaust(level, id, f32::from(effect) * EFFECT_TICK);
                }
                self.pass_tick(level, id);
            }
        }
    }

    fn moved(&mut self, level: &mut Control<'_, Self>, id: PlayerId, from: [f32; 3]) {
        let Some(session) = Level::player(level, id).filter(|session| !session.is_flying()) else {
            return;
        };
        let (to, pose) = (session.position(), session.pose());
        let walked = (to[0] - from[0]).hypot(to[2] - from[2]);
        let cost = match (pose.swimming, pose.sprinting) {
            (true, _) => SWUM_BLOCK,
            (false, true) => SPRINTED_BLOCK,
            (false, false) => return,
        };
        if walked <= LONGEST_STEP {
            self.exhaust(level, id, walked * cost);
        }
    }

    fn jumped(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        let session = Level::player(level, id);
        let is_sprinting = session.is_some_and(|session| session.pose().sprinting);
        let cost = if is_sprinting { SPRINTING_JUMP } else { JUMP };
        self.exhaust(level, id, cost);
    }

    fn broke(&mut self, level: &mut Control<'_, Self>, id: PlayerId, _: &BlockBreak) {
        self.exhaust(level, id, BROKEN_BLOCK);
    }

    fn hurt(&mut self, level: &mut Control<'_, Self>, id: PlayerId, damage: &Damage) {
        if let Cause::Attack(attacker) = damage.cause {
            self.exhaust(level, attacker, BLOW);
        }
        if !matches!(damage.cause, Cause::Fall | Cause::Void | Cause::Other(_)) {
            self.exhaust(level, id, BLOW);
        }
    }

    fn used(&mut self, level: &mut Control<'_, Self>, id: PlayerId, position: [i32; 3]) {
        let Some(cake) = level
            .terrain()
            .block(position)
            .filter(|block| level.terrain().name_of(*block) == Some(CAKE))
        else {
            return;
        };
        let Some(session) = Level::player(level, id).filter(|session| session.is_alive()) else {
            return;
        };
        let hunger = session.hunger();
        if hunger.food >= FULL && session.game_mode() != GameMode::Creative {
            return;
        }
        let Some(bites) = level.block_property(cake, BITES) else {
            return;
        };
        let left = if bites >= LAST_BITE {
            Some(level.world().air())
        } else {
            level.with_block_property(cake, BITES, bites + 1)
        };
        if left.is_some_and(|left| level.set_block(position, left).is_ok())
            && let Some(mut player) = level.player(id)
        {
            player.set_hunger(fed(hunger, SLICE_FOOD, SLICE_SATURATION));
            burp(level, id);
        }
    }

    fn consumed(&mut self, level: &mut Control<'_, Self>, id: PlayerId, stack: &ItemStack) {
        if let Some((food, saturation)) = self.foods.get(&stack.network_id)
            && let Some(mut player) = level.player(id)
            && let Some(hunger) = player.session().map(PlaySession::hunger)
        {
            player.set_hunger(fed(hunger, *food, *saturation));
            burp(level, id);
        }
    }

    fn may_die(&mut self, player: &mut PlayerView<'_, u8>, death: &mut Death) -> Decision {
        if death.cause == STARVATION {
            death.message = Some(format!("{} starved to death", player.profile.name));
        }
        Decision::Allow
    }

    fn died(&mut self, level: &mut Control<'_, Self>, id: PlayerId, _: &Death) {
        if let Some(mut player) = level.player(id) {
            player.set_hunger(Hunger::default());
        }
    }
}

fn hunger_of(session: &PlaySession) -> Option<Hunger> {
    let is_mortal = matches!(
        session.game_mode(),
        GameMode::Survival | GameMode::Adventure
    );
    (is_mortal && session.is_alive() && !session.is_hunger_paused()).then(|| session.hunger())
}

fn burp(level: &mut Control<'_, Appetite>, id: PlayerId) {
    if let Some(mouth) = Level::player(level, id).map(PlaySession::position) {
        level.play_sound(&Sound::new(EATING_SOUND), mouth);
    }
}

fn fed(hunger: Hunger, food: u8, saturation: f32) -> Hunger {
    Hunger {
        food: hunger.food.saturating_add(food),
        saturation: hunger.saturation + saturation,
        ..hunger
    }
}

fn tired(mut hunger: Hunger, points: f32) -> Hunger {
    hunger.exhaustion += points;
    while hunger.exhaustion >= TIRING {
        hunger.exhaustion -= TIRING;
        if hunger.saturation > 0.0 {
            hunger.saturation = (hunger.saturation - 1.0).max(0.0);
        } else {
            hunger.food = hunger.food.saturating_sub(1);
        }
    }
    hunger
}
