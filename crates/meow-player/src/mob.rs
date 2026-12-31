use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use meow_nbt::NbtTag;
use meow_protocol::{
    ACTOR_EVENT_DEATH, ACTOR_EVENT_HURT, ACTOR_FLAG_HAS_COLLISION, ACTOR_FLAG_HAS_GRAVITY,
    ACTOR_FLAG_MOVING, ACTOR_FLAG_ON_FIRE, ACTOR_FLAG_SWIMMING, ANIMATE_SWING_ARM, ActorEvent,
    ActorMetadata, AddActor, Animate, GamePacket, METADATA_AMBIENT_SOUND_EVENT,
    METADATA_AMBIENT_SOUND_INTERVAL, METADATA_AMBIENT_SOUND_INTERVAL_RANGE, METADATA_HEIGHT,
    METADATA_VARIANT, METADATA_WIDTH, MOVE_FLAG_ON_GROUND, MetadataValue, MoveActorAbsolute,
    MoveActorDelta, SetActorData, WorldSound, rotation_byte,
};
use meow_world::{MIN_Y, World};

use crate::combat::Combat;
use crate::dropped_item::{Body, IDENTIFIER, MOTION, POSITION, Terrain, read_vector, to_wire};
use crate::level::{chunk_of, is_inside};
use crate::projectile::Target;

mod navigation;
mod thought;
use navigation::Navigation;
pub(crate) use thought::{Act, NearbyPlayer};
use thought::{Brain, Cadence, Goal};

const FIRST_MOB: u64 = 1 << 47;
const MAX_MOBS: usize = 5_000;
const POSITION_STEPS_PER_BLOCK: f32 = 256.0;
pub(crate) const MAX_SEEN: usize = 128;
const DEATH_TICKS: u64 = 20;
const FALL: u8 = 1;
const FIREPROOF: u8 = 2;
const AIR: u8 = 4;
const WATER: u8 = 8;
const FLOATS: u8 = 16;
const SLOW_FALL: u8 = 32;
const WATER_HURTS: u8 = 64;
const NO_AI: u32 = 16;
const BABY: u32 = 11;
const SADDLED: u32 = 8;
const COLOR: u32 = 3;
const MARK_VARIANT: u32 = 43;
pub const UNSAVED_MOB_ID: &str = "xo:unsaved_mob_id";
const TYPES: &str = include_str!("../data/mobs.txt");

type Chunk = [i32; 2];

#[derive(Debug)]
struct Species {
    name: &'static str,
    goals: &'static [Goal],
    navigation: Navigation,
    food: &'static str,
    threat: &'static str,
    avoid: &'static str,
    home: f64,
    sun: bool,
    leaps: bool,
    doors: bool,
    pace: f64,
    pause: u64,
    ambient: Option<f32>,
    hops: bool,
    egg: &'static str,
    health: f32,
    width: f64,
    height: f64,
    rules: u8,
    air: u16,
    resistance: f32,
    experience: (u16, u16),
    appearance: [Option<i32>; 3],
    loot: Vec<Loot>,
}

#[derive(Debug)]
struct Loot {
    player: bool,
    chance: f64,
    bonus: f64,
    rolls: (u16, u16),
    entries: Vec<Drop>,
}

#[derive(Debug)]
struct Drop {
    name: &'static str,
    count: (u16, u16),
    weight: u16,
    cooked: &'static str,
    dye: bool,
}

impl Loot {
    fn read(text: &'static str) -> Option<Self> {
        let mut entries = text.split(',');
        let mut fields = entries.next()?.split(':');
        Some(Self {
            player: fields.next()? == "1",
            chance: fields.next()?.parse().ok()?,
            bonus: fields.next()?.parse().ok()?,
            rolls: (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?),
            entries: entries.map(Drop::read).collect::<Option<_>>()?,
        })
    }
}

impl Drop {
    fn read(text: &'static str) -> Option<Self> {
        let mut fields = text.split(':');
        Some(Self {
            name: fields.next()?,
            count: (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?),
            weight: fields.next()?.parse().ok()?,
            cooked: fields.next()?,
            dye: fields.next()? == "1",
        })
    }
}

fn species() -> &'static [Species] {
    static SPECIES: OnceLock<Vec<Species>> = OnceLock::new();
    SPECIES.get_or_init(|| {
        TYPES
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_ascii_whitespace();
                Some(Species {
                    name: fields.next()?,
                    goals: thought::goals(fields.next()?)?,
                    navigation: Navigation::read(fields.next()?)?,
                    food: fields.next()?,
                    threat: fields.next()?,
                    avoid: fields.next()?,
                    home: fields.next()?.parse().ok()?,
                    sun: fields.next()? == "shade",
                    leaps: fields.next()? == "leap",
                    doors: fields.next()? == "doors",
                    pace: fields.next()?.parse().ok()?,
                    pause: fields.next()?.parse().ok()?,
                    ambient: fields.next()?.parse().ok(),
                    hops: fields.next()? == "hop",
                    egg: fields.next()?,
                    health: fields.next()?.parse().ok()?,
                    width: fields.next()?.parse().ok()?,
                    height: fields.next()?.parse().ok()?,
                    rules: fields.next()?.parse().ok()?,
                    air: fields.next()?.parse::<u16>().ok()? * 20,
                    resistance: fields.next()?.parse().ok()?,
                    experience: (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?),
                    appearance: std::array::from_fn(|_| fields.next().and_then(|n| n.parse().ok())),
                    loot: fields.map(Loot::read).collect::<Option<_>>()?,
                })
            })
            .collect()
    })
}

#[derive(Debug)]
pub(crate) struct Mobs {
    enabled: bool,
    last: u64,
    pub(crate) all: BTreeMap<u64, Mob>,
    chunks: BTreeMap<Chunk, BTreeSet<u64>>,
    awake: BTreeSet<u64>,
    dirty: BTreeSet<Chunk>,
    pub(crate) changed: BTreeSet<u64>,
    pub(crate) deferred_motion: BTreeSet<u64>,
    pub(crate) view_changed: bool,
    pub(crate) rewards: Vec<Rewards>,
    pub(crate) cadence: Cadence,
}

impl Default for Mobs {
    fn default() -> Self {
        Self {
            enabled: true,
            last: 0,
            all: BTreeMap::new(),
            chunks: BTreeMap::new(),
            awake: BTreeSet::new(),
            dirty: BTreeSet::new(),
            changed: BTreeSet::new(),
            deferred_motion: BTreeSet::new(),
            view_changed: false,
            rewards: Vec::new(),
            cadence: Cadence::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MobPose {
    position: [f32; 3],
    rotation: [f32; 3],
    ground: bool,
}

impl MobPose {
    pub(crate) fn far_from(self, [x, y, z]: [f32; 3]) -> bool {
        let [px, py, pz] = self.position;
        (px - x).powi(2) + (py - y).powi(2) + (pz - z).powi(2) > 121.0
    }

    fn absolute(self, id: u64) -> MoveActorAbsolute {
        MoveActorAbsolute {
            runtime_id: id,
            flags: if self.ground { MOVE_FLAG_ON_GROUND } else { 0 },
            position: self.position,
            rotation: self.rotation,
        }
    }

    pub(crate) fn update(self, id: u64, previous: Self, ticks: u64) -> Option<GamePacket> {
        if self == previous {
            return None;
        }
        let position_fields =
            std::array::from_fn(|axis| self.position[axis] != previous.position[axis]);
        let rotation_fields = std::array::from_fn(|axis| {
            rotation_byte(self.rotation[axis]) != rotation_byte(previous.rotation[axis])
        });
        let size = 4 * position_fields
            .into_iter()
            .filter(|present| *present)
            .count()
            + rotation_fields
                .into_iter()
                .filter(|present| *present)
                .count();
        if size == 0 && self.ground == previous.ground {
            return None;
        }
        let actor = self.absolute(id);
        Some(if size <= 5 || ticks > 1 {
            GamePacket::MoveActorDelta(MoveActorDelta {
                actor,
                position_fields,
                rotation_fields,
                ticks,
            })
        } else {
            GamePacket::MoveActorAbsolute(actor)
        })
    }
}

#[derive(Debug)]
pub(crate) struct Mob {
    species: &'static Species,
    original: Option<Arc<NbtTag>>,
    pub(crate) health: f32,
    position: [f64; 3],
    velocity: [f64; 3],
    ground: bool,
    jumping: bool,
    next_hop: u64,
    walking: bool,
    swimming: bool,
    swing: bool,
    fall: f32,
    air: u16,
    fire: u16,
    death: u64,
    hit_at: Option<u64>,
    event: Option<u8>,
    moved: Option<[f32; 3]>,
    flags_changed: bool,
    credited: Option<(u64, u8)>,
    brain: Brain,
    home: [f64; 3],
}

#[derive(Debug)]
pub(crate) struct Rewards {
    species: &'static Species,
    pub(crate) position: [f32; 3],
    burned: bool,
    baby: bool,
    color: u8,
    looting: Option<u8>,
}

impl Rewards {
    pub(crate) fn experience(&self, roll: impl FnOnce() -> f64) -> u32 {
        let (min, max) = self.species.experience;
        if self.looting.is_none() || self.baby {
            0
        } else {
            u32::from(between((min, max), roll))
        }
    }

    pub(crate) fn drops(&self, mut roll: impl FnMut() -> f64) -> Vec<(&'static str, u16)> {
        let mut drops = Vec::new();
        if self.baby {
            return drops;
        }
        for pool in &self.species.loot {
            if pool.player && self.looting.is_none() {
                continue;
            }
            let chance = pool.chance + pool.bonus * f64::from(self.looting.unwrap_or_default());
            if chance < 1.0 && roll() >= chance {
                continue;
            }
            let weight = pool.entries.iter().map(|item| item.weight).sum::<u16>();
            if weight == 0 {
                continue;
            }
            for _ in 0..between(pool.rolls, &mut roll) {
                let mut choice = between((0, weight - 1), &mut roll);
                let Some(item) = pool.entries.iter().find(|item| {
                    let picked = choice < item.weight;
                    choice = choice.saturating_sub(item.weight);
                    picked
                }) else {
                    continue;
                };
                let count = between(item.count, &mut roll);
                if item.name == "-" || count == 0 {
                    continue;
                }
                let name = if item.dye {
                    WOOL.get(usize::from(self.color))
                        .copied()
                        .unwrap_or("white_wool")
                } else if self.burned && item.cooked != "-" {
                    item.cooked
                } else {
                    item.name
                };
                drops.push((name, count));
            }
        }
        drops
    }
}

const WOOL: [&str; 16] = [
    "white_wool",
    "orange_wool",
    "magenta_wool",
    "light_blue_wool",
    "yellow_wool",
    "lime_wool",
    "pink_wool",
    "gray_wool",
    "light_gray_wool",
    "cyan_wool",
    "purple_wool",
    "blue_wool",
    "brown_wool",
    "green_wool",
    "red_wool",
    "black_wool",
];

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn between((low, high): (u16, u16), roll: impl FnOnce() -> f64) -> u16 {
    if low < high {
        low + (roll() * (f64::from(high - low) + 1.0)) as u16
    } else {
        low
    }
}

impl Mobs {
    pub(crate) const fn enable(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub(crate) fn spawn(&mut self, world: &World, name: &str, position: [f32; 3]) -> Option<u64> {
        let name = name.strip_prefix("minecraft:").unwrap_or(name);
        self.create(world, position, |kind| kind.name == name)
    }

    pub(crate) fn egg(&mut self, world: &World, name: &str, position: [f32; 3]) -> Option<bool> {
        let egg = name
            .strip_prefix("minecraft:")?
            .strip_suffix("_spawn_egg")?;
        Some(
            self.create(world, position, |kind| kind.egg == egg)
                .is_some(),
        )
    }

    fn create(
        &mut self,
        world: &World,
        position: [f32; 3],
        matches: impl Fn(&Species) -> bool,
    ) -> Option<u64> {
        if !self.enabled || !is_inside(position) || !world.is_editable(chunk_of(position)) {
            return None;
        }
        let kind = species().iter().find(|kind| matches(kind))?;
        self.insert(Mob::new(kind, position.map(f64::from)))
    }

    fn insert(&mut self, mob: Mob) -> Option<u64> {
        if self.all.len() >= MAX_MOBS {
            return None;
        }
        self.last = self.last.checked_add(1)?;
        let id = FIRST_MOB.checked_add(self.last)?;
        let chunk = chunk_of(mob.position());
        self.chunks.entry(chunk).or_default().insert(id);
        self.dirty.insert(chunk);
        if !mob.species.goals.is_empty() {
            self.cadence.insert(id);
        }
        self.all.insert(id, mob);
        self.awake.insert(id);
        self.view_changed = true;
        Some(id)
    }

    pub(crate) fn at(&self, chunk: Chunk) -> impl Iterator<Item = u64> {
        self.chunks.get(&chunk).into_iter().flatten().copied()
    }

    pub(crate) fn owns(&self, id: u64) -> bool {
        (FIRST_MOB + 1..=FIRST_MOB + self.last).contains(&id)
    }

    pub(crate) fn targets(&self) -> impl Iterator<Item = Target> + '_ {
        self.all
            .iter()
            .filter(|(_, mob)| mob.death == 0)
            .map(|(&id, mob)| Target {
                id,
                body: mob.body(),
                is_mob: true,
            })
    }

    fn leave(&mut self, id: u64, chunk: Chunk) {
        if let Some(ids) = self.chunks.get_mut(&chunk) {
            ids.remove(&id);
            if ids.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
    }

    pub(crate) fn restore(&mut self, tag: &NbtTag, chunk: Chunk) -> bool {
        if self.all.len() >= MAX_MOBS {
            return false;
        }
        let Some(mob) = Mob::restore(tag, chunk) else {
            return false;
        };
        self.insert(mob).is_some()
    }

    pub(crate) fn saved(
        &mut self,
        needs_save: impl FnMut(&Chunk) -> bool,
    ) -> impl Iterator<Item = (Chunk, Vec<Arc<NbtTag>>)> {
        self.dirty.extract_if(.., needs_save).map(|chunk| {
            let tags = self
                .chunks
                .get(&chunk)
                .into_iter()
                .flatten()
                .filter_map(|id| {
                    let mob = self.all.get(id)?;
                    (mob.death == 0).then(|| Arc::new(mob.tag(*id)))
                });
            (chunk, tags.collect())
        })
    }

    pub(crate) fn forget_unloaded(&mut self, world: &World) {
        let gone = self
            .chunks
            .extract_if(.., |chunk, _| !world.is_loaded(*chunk));
        for id in gone.flat_map(|(_, ids)| ids) {
            self.all.remove(&id);
            self.awake.remove(&id);
            self.cadence.remove(id);
            self.view_changed = true;
        }
    }

    pub(crate) fn wake(&mut self, [x, _, z]: [i32; 3]) {
        if self.chunks.is_empty() {
            return;
        }
        let first = [(x - 7).div_euclid(16), (z - 7).div_euclid(16)];
        let last = [(x + 7).div_euclid(16), (z + 7).div_euclid(16)];
        for x in first[0]..=last[0] {
            for z in first[1]..=last[1] {
                self.awake
                    .extend(self.chunks.get(&[x, z]).into_iter().flatten());
            }
        }
    }

    pub(crate) fn strike(
        &mut self,
        id: u64,
        amount: f32,
        push: [f32; 3],
        fire: u16,
        credit: Option<(crate::level::PlayerId, u8)>,
        tick: u64,
    ) -> bool {
        let Some(mob) = self.all.get_mut(&id) else {
            return false;
        };
        if !mob.hurt(amount, tick) {
            return false;
        }
        if let Some((_, looting)) = credit {
            mob.credited = Some((tick, looting));
        }
        mob.velocity = push.map(f64::from);
        mob.brain
            .pushed(mob.velocity, tick, credit.map(|(id, _)| id));
        if mob.species.rules & FIREPROOF == 0 && fire > mob.fire {
            mob.flags_changed |= mob.fire == 0;
            mob.fire = fire;
        }
        self.awake.insert(id);
        true
    }

    pub(crate) fn tick(&mut self, terrain: Terrain<'_>, tick: u64, combat: Combat) {
        let awake = std::mem::take(&mut self.awake);
        for id in awake {
            let Some(mob) = self.all.get_mut(&id) else {
                continue;
            };
            let previous = mob.position;
            let rotation = mob.brain.rotation();
            let ground = mob.ground;
            let old = chunk_of(mob.position());
            self.dirty.insert(old);
            if mob.death != 0 && tick >= mob.death {
                self.all.remove(&id);
                self.cadence.remove(id);
                self.leave(id, old);
                self.view_changed = true;
                continue;
            }
            if mob.advance(&terrain, tick, combat, self.cadence.enabled) {
                self.awake.insert(id);
            }
            if mob.event == Some(ACTOR_EVENT_DEATH) {
                self.rewards.push(mob.rewards(tick));
            }
            let new = chunk_of(mob.position());
            mob.moved = (previous != mob.position
                || rotation != mob.brain.rotation()
                || self.cadence.enabled && ground != mob.ground)
                .then(|| mob.wire_position(self.cadence.enabled));
            if mob.moved.is_some() || mob.event.is_some() || mob.flags_changed {
                self.changed.insert(id);
            }
            if new != old {
                self.leave(id, old);
                self.chunks.entry(new).or_default().insert(id);
                self.dirty.insert(new);
                self.view_changed = true;
            }
        }
    }

    pub(crate) fn clear_updates(&mut self) {
        for id in std::mem::take(&mut self.changed) {
            if let Some(mob) = self.all.get_mut(&id) {
                mob.moved = None;
                mob.event = None;
                mob.swing = false;
                mob.flags_changed = false;
            }
        }
        self.view_changed = false;
    }
}

impl Mob {
    fn new(species: &'static Species, position: [f64; 3]) -> Self {
        Self {
            species,
            original: None,
            health: species.health,
            position,
            velocity: [0.0; 3],
            ground: false,
            jumping: false,
            next_hop: 0,
            walking: false,
            swimming: false,
            swing: false,
            fall: 0.0,
            air: species.air,
            fire: 0,
            death: 0,
            hit_at: None,
            event: None,
            moved: None,
            flags_changed: false,
            credited: None,
            brain: Brain::default(),
            home: position,
        }
    }

    fn restore(tag: &NbtTag, chunk: Chunk) -> Option<Self> {
        let name = tag.get(IDENTIFIER)?.as_str()?.strip_prefix("minecraft:")?;
        let species = species().iter().find(|kind| kind.name == name)?;
        let position = read_vector(tag.get(POSITION)?)?;
        if !is_inside(to_wire(position)) || chunk_of(to_wire(position)) != chunk {
            return None;
        }
        let mut mob = Self::new(species, position);
        if let Some(velocity) = tag.get(MOTION).and_then(read_vector) {
            mob.velocity = velocity.map(|axis| axis.clamp(-3.0, 3.0));
        }
        if let Some(NbtTag::List(attributes)) = tag.get("Attributes") {
            let health = attributes.iter().find(|value| {
                value.get("Name").and_then(NbtTag::as_str) == Some("minecraft:health")
            });
            if let Some(NbtTag::Float(value)) = health.and_then(|health| health.get("Current"))
                && value.is_finite()
                && *value > 0.0
            {
                mob.health = value.min(1024.0);
            }
        }
        mob.fire = tag
            .get("Fire")
            .and_then(NbtTag::as_i16)
            .and_then(|value| u16::try_from(value).ok())
            .unwrap_or_default();
        mob.original = Some(Arc::new(tag.clone()));
        Some(mob)
    }

    fn tag(&self, id: u64) -> NbtTag {
        let mut fields = match self.original.as_deref() {
            Some(NbtTag::Compound(fields)) => fields.clone(),
            _ => BTreeMap::new(),
        };
        let vector = |value| NbtTag::List(to_wire(value).map(NbtTag::Float).to_vec());
        if !fields.contains_key("UniqueID") {
            fields.insert(UNSAVED_MOB_ID.to_owned(), NbtTag::Long(id.cast_signed()));
        }
        fields.insert(IDENTIFIER.to_owned(), NbtTag::String(self.name()));
        fields.insert(POSITION.to_owned(), vector(self.position));
        fields.insert(MOTION.to_owned(), vector(self.velocity));
        fields.insert(
            "Fire".to_owned(),
            NbtTag::Short(i16::try_from(self.fire).unwrap_or(i16::MAX)),
        );
        fields.insert("OnGround".to_owned(), NbtTag::Byte(i8::from(self.ground)));
        for (name, value) in ["Variant", "MarkVariant", "Color"]
            .into_iter()
            .zip(self.species.appearance)
        {
            if let Some(value) = value {
                fields.entry(name.to_owned()).or_insert_with(|| {
                    if name == "Color" {
                        NbtTag::Byte(i8::try_from(value).unwrap_or_default())
                    } else {
                        NbtTag::Int(value)
                    }
                });
            }
        }
        let attributes = fields
            .entry("Attributes".to_owned())
            .or_insert_with(|| NbtTag::List(Vec::new()));
        if let NbtTag::List(attributes) = attributes {
            let health = attributes.iter_mut().find(|entry| {
                entry.get("Name").and_then(NbtTag::as_str) == Some("minecraft:health")
            });
            if let Some(NbtTag::Compound(health)) = health {
                health.insert("Current".to_owned(), NbtTag::Float(self.health));
            } else {
                attributes.push(NbtTag::Compound(BTreeMap::from([
                    (
                        "Name".to_owned(),
                        NbtTag::String("minecraft:health".to_owned()),
                    ),
                    ("Base".to_owned(), NbtTag::Float(self.species.health)),
                    ("Max".to_owned(), NbtTag::Float(self.species.health)),
                    ("Current".to_owned(), NbtTag::Float(self.health)),
                ])));
            }
        }
        NbtTag::Compound(fields)
    }

    pub(crate) fn resistance(&self) -> f32 {
        self.species.resistance
    }

    fn tag_field(&self, name: &str) -> Option<&NbtTag> {
        self.original.as_deref()?.get(name)
    }

    fn flag(&self, name: &str) -> bool {
        self.tag_field(name).and_then(NbtTag::as_i8) == Some(1)
    }

    fn scale(&self) -> f64 {
        match self.tag_field("Scale") {
            Some(NbtTag::Float(value)) if (0.1..=4.0).contains(value) => f64::from(*value),
            _ if self.flag("IsBaby") => 0.5,
            _ => 1.0,
        }
    }

    fn color(&self) -> Option<u8> {
        self.tag_field("Color")
            .and_then(NbtTag::as_i8)
            .map(i32::from)
            .or(self.species.appearance[2])
            .and_then(|color| u8::try_from(color).ok())
    }

    fn rewards(&self, tick: u64) -> Rewards {
        Rewards {
            species: self.species,
            position: self.position(),
            burned: self.fire != 0,
            baby: self.flag("IsBaby"),
            color: self.color().unwrap_or_default(),
            looting: self
                .credited
                .filter(|(at, _)| tick - at < 100)
                .map(|(_, level)| level),
        }
    }

    fn name(&self) -> String {
        format!("minecraft:{}", self.species.name)
    }

    pub(crate) fn body(&self) -> Body {
        let [x, y, z] = self.position;
        let scale = self.scale();
        let half = self.species.width * scale * 0.5;
        Body {
            low: [x - half, y, z - half],
            high: [x + half, y + self.species.height * scale, z + half],
        }
    }

    fn hurt(&mut self, amount: f32, tick: u64) -> bool {
        if self.death != 0 || amount <= 0.0 || self.hit_at.is_some_and(|was| tick < was + 10) {
            return false;
        }
        self.hit_at = Some(tick);
        self.health = (self.health - amount).max(0.0);
        self.event = Some(if self.health == 0.0 {
            self.death = tick + DEATH_TICKS;
            ACTOR_EVENT_DEATH
        } else {
            ACTOR_EVENT_HURT
        });
        true
    }

    #[allow(clippy::cast_possible_truncation)]
    fn advance(&mut self, terrain: &Terrain<'_>, tick: u64, combat: Combat, thinks: bool) -> bool {
        if self.death != 0 {
            return true;
        }
        let body = self.body();
        let [x, y, z] = self.position;
        let wet = terrain.submerges(to_wire([x, y.midpoint(body.high[1]), z]));
        let underwater = terrain.submerges(to_wire([x, body.high[1] - 0.02, z]));
        let breathes = if underwater { WATER } else { AIR };
        if self.species.rules & breathes == 0 {
            self.air = self.air.saturating_sub(1);
            if self.air == 0 && tick.is_multiple_of(20) {
                self.hurt(2.0, tick);
            }
        } else {
            self.air = self.species.air;
        }

        let lava = terrain.is_in_lava(self.position);
        let in_liquid = wet || lava;
        if wet && self.species.rules & WATER_HURTS != 0 && tick.is_multiple_of(20) {
            self.hurt(1.0, tick);
        }
        let in_fire = matches!(
            terrain.name_at(self.position()),
            Some("minecraft:fire" | "minecraft:soul_fire")
        );
        let was_on_fire = self.fire != 0;
        if wet {
            self.fire = 0;
        } else if self.species.rules & FIREPROOF == 0 {
            if lava || in_fire {
                self.fire = 100;
            } else {
                self.fire = self.fire.saturating_sub(1);
            }
            if lava && tick.is_multiple_of(10) {
                self.hurt(4.0, tick);
            } else if self.fire != 0 && tick.is_multiple_of(20) {
                self.hurt(1.0, tick);
            }
        }
        self.flags_changed |= was_on_fire != (self.fire != 0);

        let floats = self.species.rules & FLOATS != 0;
        let terminal = if self.species.rules & SLOW_FALL != 0 {
            -0.114
        } else {
            -3.0
        };
        let paddling = thinks && wet && !floats && !self.species.navigation.swims();
        let sinks = paddling && !self.brain.floats && self.species.rules & WATER != 0;
        self.velocity[1] = if sinks {
            (self.velocity[1] - 0.02).clamp(-0.10, 0.10)
        } else if thinks && self.brain.floats && underwater {
            (self.velocity[1] + 0.04).clamp(-0.4, 0.12)
        } else if in_liquid {
            (self.velocity[1] + 0.02).clamp(-0.4, 0.12)
        } else if floats {
            self.velocity[1] * 0.8
        } else {
            (self.velocity[1] - 0.08).max(terminal)
        };
        let drive = if thinks {
            let target = self
                .brain
                .drive(tick, self.position, self.species.navigation);
            self.brain.pace(
                tick,
                if self.species.hops && self.ground && tick < self.next_hop {
                    [0.0; 3]
                } else {
                    target
                },
            )
        } else {
            [0.0; 3]
        };
        let drive = if paddling {
            drive.map(|axis| axis * 0.25)
        } else {
            drive
        };
        let mut desired = std::array::from_fn(|axis| self.velocity[axis] + drive[axis]);
        let mut step = if self.jumping || paddling {
            terrain.clip(body, desired)
        } else {
            self.driven_step(*terrain, body, drive, desired)
        };
        let hop = self.species.hops
            && !in_liquid
            && tick >= self.next_hop
            && step[0].hypot(step[2]) > 0.01;
        let leap = thinks && self.leap() && self.ground && !in_liquid;
        if thinks && self.ground && (hop || leap || step[1] > 0.6) {
            self.jumping = true;
            self.next_hop = tick + 22;
            self.velocity[1] = if leap {
                0.30
            } else if hop {
                0.45
            } else {
                0.42
            };
            desired[1] = self.velocity[1];
            step = terrain.clip(body, desired);
        }
        let horizontal = [x + step[0], y, z + step[2]];
        if !terrain.world.is_editable(chunk_of(to_wire(horizontal)))
            || !is_inside(to_wire(horizontal))
        {
            step[0] = 0.0;
            step[2] = 0.0;
        }
        self.ground = desired[1] < 0.0 && step[1] > desired[1];
        self.jumping &= !self.ground && !in_liquid;
        let walking = thinks && step[0].hypot(step[2]) > 0.01;
        let swimming = thinks && self.species.navigation.swims() && underwater;
        self.flags_changed |= self.walking != walking || self.swimming != swimming;
        self.walking = walking;
        self.swimming = swimming;
        let drag = if in_liquid {
            0.8
        } else if self.ground {
            0.6
        } else {
            0.91
        };
        if thinks {
            self.brain
                .observe(if self.jumping { [0.0; 3] } else { drive }, step);
        }
        for (axis, step) in step.into_iter().enumerate() {
            self.position[axis] += step;
            self.velocity[axis] =
                if (step - desired[axis]).abs() > 0.000_01 || self.velocity[axis].abs() < 0.001 {
                    0.0
                } else {
                    self.velocity[axis] * if axis == 1 { 0.98 } else { drag }
                };
        }
        if in_liquid || self.ground {
            let fall = std::mem::take(&mut self.fall);
            if !in_liquid && self.species.rules & FALL != 0 {
                self.hurt(combat.harm_of_fall(fall), tick);
            }
        } else {
            self.fall += (-step[1]).max(0.0) as f32;
        }
        if self.position[1] < f64::from(MIN_Y) - 16.0 {
            self.hurt(self.health, tick);
        }
        self.death != 0
            || !self.ground && !floats
            || self.velocity != [0.0; 3]
            || thinks && (drive != [0.0; 3] || self.brain.turning())
            || in_liquid
            || in_fire
            || self.fire != 0
            || self.species.rules & breathes == 0
    }

    fn flags(&self) -> ActorMetadata {
        let mut metadata = ActorMetadata::default();
        metadata.set_flag(ACTOR_FLAG_HAS_COLLISION);
        metadata.set_flag(NO_AI);
        if self.walking {
            metadata.set_flag(ACTOR_FLAG_MOVING);
        }
        if self.swimming {
            metadata.set_flag(ACTOR_FLAG_SWIMMING);
        }
        if self.species.rules & FLOATS == 0 {
            metadata.set_flag(ACTOR_FLAG_HAS_GRAVITY);
        }
        if self.flag("IsBaby") {
            metadata.set_flag(BABY);
        }
        if self.flag("Saddled") {
            metadata.set_flag(SADDLED);
        }
        if self.fire != 0 {
            metadata.set_flag(ACTOR_FLAG_ON_FIRE);
        }
        metadata
    }

    fn wire_position(&self, compact: bool) -> [f32; 3] {
        if compact && !self.species.goals.is_empty() {
            self.position()
                .map(|axis| (axis * POSITION_STEPS_PER_BLOCK).round() / POSITION_STEPS_PER_BLOCK)
        } else {
            self.position()
        }
    }

    pub(crate) fn pose(&self, compact: bool) -> MobPose {
        MobPose {
            position: if compact {
                self.moved.unwrap_or_else(|| self.wire_position(true))
            } else {
                self.position()
            },
            rotation: self.brain.rotation(),
            ground: self.ground,
        }
    }

    pub(crate) fn events(&self, id: u64, was_visible: bool) -> impl Iterator<Item = GamePacket> {
        was_visible
            .then(|| self.news(id))
            .flatten()
            .into_iter()
            .chain(self.swing.then_some(GamePacket::Animate(Animate {
                action: ANIMATE_SWING_ARM,
                runtime_id: id,
                data: 0,
            })))
            .chain(self.event.map(|event| {
                GamePacket::ActorEvent(ActorEvent {
                    runtime_id: id,
                    event,
                    data: 0,
                })
            }))
            .chain(self.event.map(|event| GamePacket::ActorSound {
                sound: WorldSound {
                    sound: if event == ACTOR_EVENT_DEATH {
                        "death"
                    } else {
                        "hurt"
                    },
                    position: self.position(),
                    data: -1,
                    is_from_player: false,
                },
                kind: self.name(),
                baby: self.flag("IsBaby"),
                id: id.cast_signed(),
            }))
    }

    pub(crate) fn position(&self) -> [f32; 3] {
        to_wire(self.position)
    }

    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn appearance(&self, id: u64, ambient_sound: bool) -> GamePacket {
        let mut metadata = self.flags();
        if ambient_sound && let Some(interval) = self.species.ambient {
            metadata.0.insert(
                METADATA_AMBIENT_SOUND_INTERVAL,
                MetadataValue::Float(interval),
            );
            metadata.0.insert(
                METADATA_AMBIENT_SOUND_INTERVAL_RANGE,
                MetadataValue::Float(16.0),
            );
            metadata.0.insert(
                METADATA_AMBIENT_SOUND_EVENT,
                MetadataValue::String("ambient".to_owned()),
            );
        }
        let scale = self.scale();
        metadata.0.insert(
            METADATA_WIDTH,
            MetadataValue::Float((self.species.width * scale) as f32),
        );
        metadata.0.insert(
            METADATA_HEIGHT,
            MetadataValue::Float((self.species.height * scale) as f32),
        );
        for (index, key, name) in [
            (0, METADATA_VARIANT, "Variant"),
            (1, MARK_VARIANT, "MarkVariant"),
        ] {
            if let Some(value) = self
                .tag_field(name)
                .and_then(NbtTag::as_i32)
                .or(self.species.appearance[index])
            {
                metadata.0.insert(key, MetadataValue::Int(value));
            }
        }
        if let Some(color) = self.color() {
            metadata.0.insert(COLOR, MetadataValue::Byte(color));
        }
        GamePacket::AddActor(Box::new(AddActor {
            runtime_id: id,
            kind: self.name(),
            position: self.position(),
            velocity: to_wire(self.velocity),
            rotation: self.brain.rotation(),
            metadata,
        }))
    }

    pub(crate) fn movement(&self, id: u64) -> Option<GamePacket> {
        self.moved.map(|position| {
            GamePacket::MoveActorAbsolute(MoveActorAbsolute {
                runtime_id: id,
                flags: if self.ground { MOVE_FLAG_ON_GROUND } else { 0 },
                position,
                rotation: self.brain.rotation(),
            })
        })
    }

    fn news(&self, id: u64) -> Option<GamePacket> {
        self.flags_changed.then(|| {
            GamePacket::SetActorData(SetActorData {
                runtime_id: id,
                metadata: self.flags(),
                tick: 0,
            })
        })
    }
}
