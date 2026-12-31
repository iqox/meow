use std::collections::{BTreeMap, BTreeSet};

use meow_protocol::{
    ACTOR_EVENT_FIREWORK, ACTOR_FLAG_HAS_COLLISION, ACTOR_FLAG_HAS_GRAVITY, ACTOR_FLAG_IGNITED,
    ACTOR_FLAG_ON_FIRE, ActorEvent, ActorMetadata, AddActor, GamePacket, ItemStack,
    METADATA_CUSTOM_DISPLAY, METADATA_FIREWORK, METADATA_FUSE, METADATA_HEIGHT, METADATA_OWNER,
    METADATA_VARIANT, METADATA_WIDTH, MOVE_FLAG_ON_GROUND, MetadataValue, MoveActorAbsolute,
    SetActorData,
};
use meow_world::column_position;

use crate::blast::tnt_push;
use crate::dropped_item::{Body, Terrain, block_at, to_wire};
use crate::firework::Firework;
use crate::level::{Moving, PlayerId};
use crate::screen::Sound;

mod tnt;

pub const FIRST_PROJECTILE_ID: u64 = 1 << 41;
pub const MAX_PROJECTILES: usize = 1_024;
pub const PROJECTILE_LIFE_TICKS: u32 = 1_200;
pub const MAX_PROJECTILE_STAY_TICKS: u32 = PROJECTILE_LIFE_TICKS;
pub const MAX_PROJECTILE_SPEED: f32 = 10.0;
pub const MAX_AIM_DISTANCE: f32 = 128.0;

const TICKS_PAST_THROWER: u32 = 5;
const PLAYER_MARGIN: f64 = 0.3;
const STUCK_CONTACT: f64 = 0.001;
const SIZE: f32 = 0.25;
const DEFAULT_GRAVITY: f32 = 0.03;
const ARROW_GRAVITY: f32 = 0.05;
const XP_BOTTLE_GRAVITY: f32 = 0.07;
const DEFAULT_DRAG: f32 = 0.01;
const TNT_GRAVITY: f32 = 0.04;
const TNT_DRAG: f32 = 0.02;
const TNT_SIZE: f32 = 0.98;
const TNT_CENTER: f32 = 0.49;
const FUSE_NEWS_TICKS: u32 = 5;
const ROCKET_VOLUME: f32 = 3.0;
const ROCKET_LIFT: f32 = 0.04;
const ROCKET_CONTACT_MARGIN: f64 = 0.000_1;

#[derive(Clone, Debug, PartialEq)]
pub struct Projectile {
    kind: String,
    gravity: f32,
    drag: f32,
    firework: Option<Firework>,
    launched_rocket: bool,
    mob_arrow: bool,
    burning: bool,
    attached_to: Option<PlayerId>,
    item: Option<ItemStack>,
    stays: u32,
    variant: Option<i32>,
    parks: bool,
    piercing: u8,
    fuse: Option<u32>,
}

impl Projectile {
    #[must_use]
    pub fn new(kind: &str) -> Self {
        let kind = if kind.contains(':') {
            kind.to_owned()
        } else {
            format!("minecraft:{kind}")
        };
        Self {
            kind,
            gravity: DEFAULT_GRAVITY,
            drag: DEFAULT_DRAG,
            firework: None,
            launched_rocket: false,
            mob_arrow: false,
            burning: false,
            attached_to: None,
            item: None,
            stays: 0,
            variant: None,
            parks: false,
            piercing: 0,
            fuse: None,
        }
    }

    #[must_use]
    pub fn snowball() -> Self {
        Self::new("snowball")
    }

    #[must_use]
    pub fn egg() -> Self {
        Self::new("egg")
    }

    #[must_use]
    pub fn ender_pearl() -> Self {
        Self::new("ender_pearl")
    }

    #[must_use]
    pub fn arrow() -> Self {
        Self::new("arrow").with_gravity(ARROW_GRAVITY)
    }

    #[must_use]
    pub(crate) fn mob_arrow() -> Self {
        Self {
            mob_arrow: true,
            stays: 20,
            ..Self::arrow()
        }
    }

    #[must_use]
    pub fn trident() -> Self {
        Self::new("thrown_trident").with_gravity(ARROW_GRAVITY)
    }

    #[must_use]
    pub fn splash_potion() -> Self {
        Self::new("splash_potion").with_gravity(ARROW_GRAVITY)
    }

    #[must_use]
    pub fn lingering_potion() -> Self {
        Self::new("lingering_potion").with_gravity(ARROW_GRAVITY)
    }

    #[must_use]
    pub fn xp_bottle() -> Self {
        Self::new("xp_bottle").with_gravity(XP_BOTTLE_GRAVITY)
    }

    #[must_use]
    pub fn wind_charge() -> Self {
        Self::new("wind_charge_projectile")
            .with_gravity(0.0)
            .with_drag(0.0)
    }

    #[must_use]
    pub fn primed_tnt(fuse: u32) -> Self {
        Self {
            gravity: TNT_GRAVITY,
            drag: TNT_DRAG,
            stays: MAX_PROJECTILE_STAY_TICKS,
            fuse: Some(fuse.clamp(1, PROJECTILE_LIFE_TICKS)),
            ..Self::new("tnt")
        }
    }

    pub(crate) fn rocket(firework: Firework) -> Self {
        Self {
            gravity: -ROCKET_LIFT,
            drag: 0.0,
            firework: Some(firework),
            ..Self::new("fireworks_rocket")
        }
    }

    #[must_use]
    pub fn shot_firework(firework: Firework) -> Self {
        Self {
            gravity: 0.0,
            launched_rocket: true,
            ..Self::rocket(firework)
        }
    }

    pub(crate) fn attached_rocket(firework: Firework, player: PlayerId) -> Self {
        Self {
            gravity: 0.0,
            drag: 0.0,
            firework: Some(firework),
            attached_to: Some(player),
            ..Self::new("fireworks_rocket")
        }
    }

    #[must_use]
    pub fn with_gravity(mut self, gravity: f32) -> Self {
        if gravity.is_finite() {
            self.gravity = gravity.clamp(-1.0, 1.0);
        }
        self
    }

    #[must_use]
    pub fn with_fire(mut self, burning: bool) -> Self {
        self.burning = burning;
        self
    }

    #[must_use]
    pub fn with_drag(mut self, drag: f32) -> Self {
        if drag.is_finite() {
            self.drag = drag.clamp(0.0, 1.0);
        }
        self
    }

    #[must_use]
    pub fn with_item(mut self, item: ItemStack) -> Self {
        if item.network_id != 0 && item.count > 0 {
            self.item = Some(item);
        }
        self
    }

    #[must_use]
    pub fn stays(mut self, ticks: u32) -> Self {
        self.stays = ticks.min(MAX_PROJECTILE_STAY_TICKS);
        self
    }

    #[must_use]
    pub fn with_variant(mut self, variant: i32) -> Self {
        self.variant = Some(variant);
        self
    }

    #[must_use]
    pub fn parks(mut self) -> Self {
        self.parks = true;
        self
    }

    #[must_use]
    pub fn with_piercing(mut self, level: u8) -> Self {
        self.piercing = level.min(4);
        self
    }

    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Struck {
    Player(PlayerId),
    Block { position: [i32; 3], face: u8 },
    Mob(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Impact {
    pub id: u64,
    pub kind: String,
    pub thrower: Option<PlayerId>,
    pub struck: Struck,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub item: Option<ItemStack>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FireworkBurst {
    pub id: u64,
    pub thrower: Option<PlayerId>,
    pub position: [f32; 3],
    pub firework: Firework,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub struck: Struck,
    pub position: [f32; 3],
    pub distance: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub(crate) id: PlayerId,
    pub(crate) body: Body,
    pub(crate) is_mob: bool,
}

#[derive(Clone, Copy, Debug)]
struct Stuck {
    block: [i32; 3],
    ticks_left: u32,
    just_landed: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Flying {
    projectile: Projectile,
    thrower: Option<PlayerId>,
    origin: [f64; 3],
    position: [f64; 3],
    velocity: [f64; 3],
    age: u32,
    stuck: Option<Stuck>,
    parked: bool,
    pierced: Vec<PlayerId>,
    moved: bool,
}

#[derive(Debug)]
pub(crate) struct Projectiles {
    flying: BTreeMap<u64, Flying>,
    stuck_by_block: BTreeMap<[i32; 3], Vec<u64>>,
    gone: Vec<u64>,
    bursts: Vec<(u64, Flying, bool)>,
    next_id: u64,
}

enum Flight {
    Going,
    Struck(Struck),
    Lost,
}

impl Projectiles {
    pub(crate) fn new() -> Self {
        Self {
            flying: BTreeMap::new(),
            stuck_by_block: BTreeMap::new(),
            gone: Vec::new(),
            bursts: Vec::new(),
            next_id: FIRST_PROJECTILE_ID,
        }
    }

    pub(crate) fn launch(
        &mut self,
        projectile: Projectile,
        thrower: Option<PlayerId>,
        position: [f32; 3],
        velocity: [f32; 3],
    ) -> Option<u64> {
        let mut numbers = position.iter().chain(&velocity);
        let speed = velocity.map(|axis| axis * axis).iter().sum::<f32>().sqrt();
        if self.flying.len() >= MAX_PROJECTILES
            || !numbers.all(|number| number.is_finite())
            || !speed.is_finite()
        {
            return None;
        }
        let slowed = if speed > MAX_PROJECTILE_SPEED {
            MAX_PROJECTILE_SPEED / speed
        } else {
            1.0
        };
        let id = self.next_id;
        self.next_id += 1;
        self.flying.insert(
            id,
            Flying {
                projectile,
                thrower,
                origin: position.map(f64::from),
                position: position.map(f64::from),
                velocity: velocity.map(|axis| f64::from(axis * slowed)),
                age: 0,
                stuck: None,
                parked: false,
                pierced: Vec::new(),
                moved: false,
            },
        );
        Some(id)
    }

    pub(crate) fn position(&self, id: u64) -> Option<[f32; 3]> {
        self.flying.get(&id).map(Moving::position)
    }

    pub(crate) fn is_burning(&self, id: u64) -> bool {
        self.flying
            .get(&id)
            .is_some_and(|flying| flying.projectile.burning)
    }

    pub(crate) fn push_tnt(&mut self, terrain: Terrain<'_>, center: [f64; 3], power: f32) {
        for (&id, flying) in &mut self.flying {
            if flying.projectile.fuse.is_none() {
                continue;
            }
            let Some(push) = tnt_push(terrain, flying.position, f64::from(TNT_SIZE), center, power)
            else {
                continue;
            };
            if let Some(stuck) = flying.stuck.take() {
                untrack_stuck(&mut self.stuck_by_block, stuck.block, id);
                flying.velocity = [0.0; 3];
            }
            flying.parked = false;
            flying.velocity = std::array::from_fn(|axis| flying.velocity[axis] + push[axis]);
        }
    }

    pub(crate) fn move_to(&mut self, id: u64, position: [f32; 3]) -> bool {
        if !position.iter().all(|axis| axis.is_finite()) {
            return false;
        }
        let Some(flying) = self.flying.get_mut(&id) else {
            return false;
        };
        if let Some(stuck) = flying.stuck.take() {
            untrack_stuck(&mut self.stuck_by_block, stuck.block, id);
        }
        flying.position = position.map(f64::from);
        flying.velocity = [0.0; 3];
        flying.parked = true;
        flying.moved = true;
        true
    }

    pub(crate) fn clear_moved(&mut self) {
        for flying in self.flying.values_mut() {
            flying.moved = false;
        }
    }

    pub(crate) fn remove(&mut self, id: u64) -> bool {
        let Some(flying) = self.flying.remove(&id) else {
            return false;
        };
        if let Some(stuck) = flying.stuck {
            untrack_stuck(&mut self.stuck_by_block, stuck.block, id);
        }
        self.gone.push(id);
        true
    }

    pub(crate) fn detach(&mut self, player: PlayerId) {
        let gone = &mut self.gone;
        self.flying.retain(|id, flying| {
            let matches = flying.projectile.attached_to == Some(player);
            if matches {
                gone.push(*id);
            }
            !matches
        });
    }

    pub(crate) fn sync_attached(
        &mut self,
        mut position_of: impl FnMut(PlayerId) -> Option<[f32; 3]>,
    ) {
        let gone = &mut self.gone;
        self.flying.retain(|id, flying| {
            let Some(player) = flying.projectile.attached_to else {
                return true;
            };
            match position_of(player) {
                Some(position) => {
                    flying.position = position.map(f64::from);
                    flying.velocity = [0.0; 3];
                    true
                }
                None => {
                    gone.push(*id);
                    false
                }
            }
        });
    }

    pub(crate) fn release_at(&mut self, block: [i32; 3], terrain: Terrain<'_>) {
        let Some(ids) = self.stuck_by_block.get_mut(&block) else {
            return;
        };
        ids.retain(|id| {
            let Some(flying) = self.flying.get_mut(id) else {
                return false;
            };
            let contact = Body {
                low: flying.position,
                high: flying.position,
            }
            .grown(STUCK_CONTACT);
            if terrain.solids(contact).iter().any(|(position, body)| {
                *position == block && (0..3).all(|axis| contact.overlaps(body, axis))
            }) {
                return true;
            }
            flying.stuck = None;
            flying.velocity = [0.0; 3];
            false
        });
        if ids.is_empty() {
            self.stuck_by_block.remove(&block);
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.flying.is_empty() && self.gone.is_empty() && self.bursts.is_empty()
    }

    pub(crate) fn can_hit_mobs(&self) -> bool {
        self.flying.values().any(|flying| {
            let shot = &flying.projectile;
            !shot.mob_arrow
                && matches!(
                    shot.kind.as_str(),
                    "minecraft:arrow" | "minecraft:thrown_trident"
                )
        })
    }

    pub(crate) fn all(&self) -> &BTreeMap<u64, Flying> {
        &self.flying
    }

    pub(crate) fn take_gone(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.gone)
    }

    pub(crate) fn take_bursts(&mut self) -> Vec<(u64, Flying, bool)> {
        std::mem::take(&mut self.bursts)
    }

    pub(crate) fn tick<'a>(
        &mut self,
        terrain: Terrain<'_>,
        targets: &[Target],
        hidden_from: impl Fn(PlayerId) -> Option<&'a BTreeSet<PlayerId>>,
    ) -> Vec<Impact> {
        let mut impacts = Vec::new();
        let (gone, bursts, stuck_by_block) =
            (&mut self.gone, &mut self.bursts, &mut self.stuck_by_block);
        self.flying.retain(|id, flying| {
            let was_stuck = flying.stuck.map(|stuck| stuck.block);
            let hidden = flying.thrower.and_then(&hidden_from);
            let is_seen = |target: &Target| hidden.is_none_or(|ids| !ids.contains(&target.id));
            let flight = flying.pass_tick(terrain, targets, &is_seen, |flying, struck| {
                impacts.push(flying.impact(*id, struck, None));
            });
            let is_rocket = flying.projectile.firework.is_some();
            if is_rocket && !matches!(flight, Flight::Going) {
                let hit_wall = flying.projectile.launched_rocket
                    && matches!(flight, Flight::Struck(Struck::Block { .. }));
                bursts.push((*id, flying.clone(), hit_wall));
            } else if let Flight::Struck(struck) = flight
                && flying.projectile.fuse.is_none()
            {
                let item = flying.projectile.item.take();
                impacts.push(flying.impact(*id, struck, item));
                if flying.parked {
                    flying.velocity = [0.0; 3];
                }
            }
            let keeps_going = matches!(flight, Flight::Going)
                || ((flying.stuck.is_some() || flying.parked)
                    && matches!(flight, Flight::Struck(_)));
            if keeps_going {
                if was_stuck.is_none()
                    && let Some(stuck) = flying.stuck
                {
                    stuck_by_block.entry(stuck.block).or_default().push(*id);
                }
            } else {
                if let Some(block) = was_stuck {
                    untrack_stuck(stuck_by_block, block, *id);
                }
                gone.push(*id);
            }
            keeps_going
        });
        impacts
    }
}

fn untrack_stuck(stuck_by_block: &mut BTreeMap<[i32; 3], Vec<u64>>, block: [i32; 3], id: u64) {
    if let Some(ids) = stuck_by_block.get_mut(&block) {
        ids.retain(|other| *other != id);
        if ids.is_empty() {
            stuck_by_block.remove(&block);
        }
    }
}

impl Flying {
    fn impact(&self, id: u64, struck: Struck, item: Option<ItemStack>) -> Impact {
        Impact {
            id,
            kind: self.projectile.kind.clone(),
            thrower: self.thrower,
            struck,
            position: to_wire(self.position),
            velocity: to_wire(self.velocity),
            item,
        }
    }

    pub(crate) fn burst(&self, id: u64) -> Vec<GamePacket> {
        let firework = self.projectile.firework.iter();
        let sounds = firework.flat_map(Firework::sounds);
        let sounds = sounds.map(|name| Sound::new(name).volume(ROCKET_VOLUME).at(self.position()));
        let burst = GamePacket::ActorEvent(ActorEvent {
            runtime_id: id,
            event: ACTOR_EVENT_FIREWORK,
            data: 0,
        });
        [burst].into_iter().chain(sounds).collect()
    }

    pub(crate) fn burst_event(&self, id: u64) -> Option<FireworkBurst> {
        let firework = self.projectile.firework.clone()?;
        self.thrower?;
        Some(FireworkBurst {
            id,
            thrower: self.thrower,
            position: self.position(),
            firework,
        })
    }
}

impl Moving for Flying {
    fn position(&self) -> [f32; 3] {
        to_wire(self.position)
    }

    fn appearance(&self, id: u64) -> GamePacket {
        let mut metadata = ActorMetadata::default();
        if self.projectile.burning {
            metadata.set_flag(ACTOR_FLAG_ON_FIRE);
        }
        if let Some(firework) = &self.projectile.firework {
            let content = MetadataValue::Compound(firework.to_nbt());
            metadata.0.insert(METADATA_FIREWORK, content);
        } else {
            metadata.set_flag(ACTOR_FLAG_HAS_COLLISION);
            if !self.parked && self.stuck.is_none() && self.projectile.gravity != 0.0 {
                metadata.set_flag(ACTOR_FLAG_HAS_GRAVITY);
            }
        }
        if let Some(player) = self.projectile.attached_to {
            let unique_id = i64::try_from(player).unwrap_or(i64::MAX);
            metadata
                .0
                .insert(METADATA_CUSTOM_DISPLAY, MetadataValue::Long(unique_id));
        }
        if let Some(variant) = self.projectile.variant {
            metadata
                .0
                .insert(METADATA_VARIANT, MetadataValue::Int(variant));
        }
        if let Some(owner) = self.thrower.filter(|_| self.projectile.parks) {
            let owner = MetadataValue::Long(owner.cast_signed());
            metadata.0.insert(METADATA_OWNER, owner);
        }
        if let Some(left) = self.fuse_left() {
            metadata.set_flag(ACTOR_FLAG_IGNITED);
            metadata.0.insert(METADATA_FUSE, left);
        }
        let size = self.projectile.fuse.map_or(SIZE, |_| TNT_SIZE);
        let sides = [METADATA_WIDTH, METADATA_HEIGHT];
        metadata
            .0
            .extend(sides.map(|side| (side, MetadataValue::Float(size))));
        let velocity = if self.parked || self.stuck.is_some() {
            [0.0; 3]
        } else {
            to_wire(self.velocity)
        };
        GamePacket::AddActor(Box::new(AddActor {
            runtime_id: id,
            kind: self.projectile.kind.clone(),
            position: self.shown_at(if self.is_new() {
                to_wire(self.origin)
            } else {
                self.position()
            }),
            velocity,
            rotation: self.rotation(),
            metadata,
        }))
    }

    fn is_new(&self) -> bool {
        self.age <= 1 && !self.parked && self.stuck.is_none_or(|stuck| stuck.just_landed)
    }

    fn news(&self, id: u64) -> Option<GamePacket> {
        let left = self
            .fuse_left()
            .filter(|_| self.age.is_multiple_of(FUSE_NEWS_TICKS))?;
        Some(GamePacket::SetActorData(SetActorData {
            runtime_id: id,
            metadata: ActorMetadata([(METADATA_FUSE, left)].into()),
            tick: 0,
        }))
    }

    fn movement(&self, id: u64) -> Option<GamePacket> {
        if (self.parked && !self.moved) || self.stuck.is_some_and(|stuck| !stuck.just_landed) {
            return None;
        }
        Some(GamePacket::MoveActorAbsolute(MoveActorAbsolute {
            runtime_id: id,
            flags: if self.stuck.is_some() {
                MOVE_FLAG_ON_GROUND
            } else {
                0
            },
            position: self.shown_at(self.position()),
            rotation: self.rotation(),
        }))
    }
}

impl Flying {
    fn fuse_left(&self) -> Option<MetadataValue> {
        let left = self.tnt_fuse()?;
        Some(MetadataValue::Int(i32::try_from(left).unwrap_or(i32::MAX)))
    }

    fn shown_at(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let raised = self.projectile.fuse.map_or(0.0, |_| TNT_CENTER);
        [x, y + raised, z]
    }

    fn rotation(&self) -> [f32; 3] {
        if self.projectile.fuse.is_some() {
            return [0.0; 3];
        }
        let [x, y, z] = to_wire(self.velocity);
        let yaw = x.atan2(z).to_degrees();
        [y.atan2(x.hypot(z)).to_degrees(), yaw, yaw]
    }

    fn pass_tick(
        &mut self,
        terrain: Terrain<'_>,
        targets: &[Target],
        is_seen: &impl Fn(&Target) -> bool,
        mut on_pierce: impl FnMut(&Self, Struck),
    ) -> Flight {
        if self.parked {
            self.age += u32::from(self.projectile.fuse.is_some());
            return if terrain.world.block(block_at(self.position)).is_none() {
                Flight::Lost
            } else {
                Flight::Going
            };
        }
        if let Some(stuck) = &mut self.stuck {
            stuck.just_landed = false;
            self.age += u32::from(self.projectile.fuse.is_some());
            if terrain.world.block(stuck.block).is_none() {
                return Flight::Lost;
            }
            stuck.ticks_left = stuck.ticks_left.saturating_sub(1);
            return if stuck.ticks_left == 0 {
                Flight::Lost
            } else {
                Flight::Going
            };
        }
        self.age += 1;
        let firework = self.projectile.firework.as_ref();
        if self.age > firework.map_or(PROJECTILE_LIFE_TICKS, Firework::flight)
            || self.projectile.mob_arrow && self.age > 24
        {
            return Flight::Lost;
        }
        if self.projectile.attached_to.is_some() {
            return Flight::Going;
        }
        let kept = 1.0 - f64::from(self.projectile.drag);
        self.velocity = self.velocity.map(|axis| axis * kept);
        self.velocity[1] -= f64::from(self.projectile.gravity);
        let fastest = f64::from(MAX_PROJECTILE_SPEED);
        self.velocity = self.velocity.map(|axis| axis.clamp(-fastest, fastest));
        let longest = self
            .velocity
            .iter()
            .fold(0.0, |most: f64, axis| most.max(axis.abs()));
        let mut parts = 1.0;
        while parts < longest {
            parts += 1.0;
        }
        let step = self.velocity.map(|axis| axis / parts);
        let mut part = 0.0;
        while part < parts {
            part += 1.0;
            let end: [f64; 3] = std::array::from_fn(|axis| self.position[axis] + step[axis]);
            let mut remaining = step;
            let flight = loop {
                let hit = self.advance(remaining, terrain, targets, is_seen);
                if let Flight::Struck(struck @ (Struck::Player(id) | Struck::Mob(id))) = hit
                    && !self.projectile.parks
                    && self.pierced.len() < usize::from(self.projectile.piercing)
                {
                    self.pierced.push(id);
                    on_pierce(self, struck);
                    remaining = std::array::from_fn(|axis| end[axis] - self.position[axis]);
                } else {
                    break hit;
                }
            };
            match flight {
                Flight::Going if self.parked => return Flight::Going,
                Flight::Going => {}
                Flight::Struck(struck) if self.projectile.parks => {
                    self.parked = true;
                    self.moved = true;
                    return Flight::Struck(struck);
                }
                Flight::Struck(Struck::Block { position, face })
                    if self.projectile.stays > 0 && self.projectile.firework.is_none() =>
                {
                    self.stuck = Some(Stuck {
                        block: position,
                        ticks_left: self.projectile.stays,
                        just_landed: true,
                    });
                    return Flight::Struck(Struck::Block { position, face });
                }
                ended => return ended,
            }
        }
        Flight::Going
    }

    fn advance(
        &mut self,
        step: [f64; 3],
        terrain: Terrain<'_>,
        targets: &[Target],
        is_seen: &impl Fn(&Target) -> bool,
    ) -> Flight {
        let start = self.position;
        let end: [f64; 3] = std::array::from_fn(|axis| start[axis] + step[axis]);
        if terrain.world.block(block_at(end)).is_none() {
            return Flight::Lost;
        }
        if self.projectile.launched_rocket
            && self
                .projectile
                .firework
                .as_ref()
                .is_some_and(|firework| firework.bursts().is_empty())
        {
            let body = Body {
                low: start,
                high: start,
            }
            .grown(ROCKET_CONTACT_MARGIN);
            let slide = terrain.clip(body, step);
            self.position = std::array::from_fn(|axis| start[axis] + slide[axis]);
            return Flight::Going;
        }
        let is_near_thrower = self.age <= TICKS_PAST_THROWER;
        let thrower = self
            .thrower
            .filter(|_| is_near_thrower || self.projectile.parks);
        let players = targets
            .iter()
            .filter(|_| self.projectile.firework.is_none() && self.projectile.fuse.is_none())
            .filter(|target| {
                !target.is_mob
                    || !self.projectile.mob_arrow
                        && matches!(
                            self.projectile.kind.as_str(),
                            "minecraft:arrow" | "minecraft:thrown_trident"
                        )
            })
            .filter(|target| {
                Some(target.id) != thrower && !self.pierced.contains(&target.id) && is_seen(target)
            })
            .filter_map(|target| {
                let (part, _) = entry(target.body.grown(PLAYER_MARGIN), start, step)?;
                let struck = if target.is_mob {
                    Struck::Mob(target.id)
                } else {
                    Struck::Player(target.id)
                };
                Some((part, struck))
            });
        let first = players
            .chain(first_solid(terrain, start, step))
            .min_by(|(left, _), (right, _)| left.total_cmp(right));
        let limit = first.map_or(1.0, |(part, _)| part);
        if self.projectile.parks
            && let Some(surface_hit) = water_hit(terrain, start, step, limit)
        {
            self.position = surface_hit;
            self.velocity = [0.0; 3];
            self.parked = true;
            self.moved = true;
            return Flight::Going;
        }
        let Some((part, struck)) = first else {
            self.position = end;
            return Flight::Going;
        };
        self.position = std::array::from_fn(|axis| start[axis] + step[axis] * part);
        Flight::Struck(struck)
    }
}

fn water_hit(
    terrain: Terrain<'_>,
    start: [f64; 3],
    step: [f64; 3],
    limit: f64,
) -> Option<[f64; 3]> {
    const EDGE: f64 = 0.000_1;
    let end: [f64; 3] = std::array::from_fn(|axis| start[axis] + step[axis] * limit);
    let [x0, y0, z0] = block_at(std::array::from_fn(|axis| start[axis].min(end[axis])));
    let [x1, y1, z1] = block_at(std::array::from_fn(|axis| start[axis].max(end[axis])));
    let mut first = None;
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                let low = [x, y, z].map(f64::from);
                let Some(surface) = terrain.water_surface(low) else {
                    continue;
                };
                let high = [low[0] + 1.0, (low[1] + 1.0).min(surface), low[2] + 1.0];
                if let Some((part, _)) = entry(Body { low, high }, start, step)
                    && part <= limit
                    && first.is_none_or(|(earlier, _)| part < earlier)
                {
                    let inside = |axis: usize| {
                        (start[axis] + step[axis] * part).clamp(low[axis], high[axis] - EDGE)
                    };
                    first = Some((part, [inside(0), surface - EDGE, inside(2)]));
                }
            }
        }
    }
    first.map(|(_, position)| position)
}

#[allow(clippy::cast_possible_truncation)]
pub(crate) fn first_aimed_at(
    terrain: Terrain<'_>,
    targets: &[Target],
    eyes: [f32; 3],
    ahead: [f32; 3],
    distance: f32,
) -> Option<Aim> {
    let mut start = eyes.map(f64::from);
    let ahead = ahead.map(f64::from);
    let most = if distance > 0.0 {
        f64::from(distance.min(MAX_AIM_DISTANCE))
    } else {
        0.0
    };
    let mut walked = 0.0;
    while walked < most {
        terrain.world.block(block_at(start))?;
        let length = (most - walked).min(1.0);
        let step = ahead.map(|axis| axis * length);
        let players = targets.iter().filter_map(|target| {
            let (part, _) = entry(target.body, start, step)?;
            Some((part, Struck::Player(target.id)))
        });
        let first = players
            .chain(first_solid(terrain, start, step))
            .min_by(|(left, _), (right, _)| left.total_cmp(right));
        if let Some((part, struck)) = first {
            let position = std::array::from_fn(|axis| start[axis] + step[axis] * part);
            return Some(Aim {
                struck,
                position: to_wire(position),
                distance: (walked + length * part) as f32,
            });
        }
        start = std::array::from_fn(|axis| start[axis] + step[axis]);
        walked += length;
    }
    None
}

pub(crate) fn first_solid(
    terrain: Terrain<'_>,
    start: [f64; 3],
    step: [f64; 3],
) -> Option<(f64, Struck)> {
    let end: [f64; 3] = std::array::from_fn(|axis| start[axis] + step[axis]);
    let path = Body {
        low: std::array::from_fn(|axis| start[axis].min(end[axis])),
        high: std::array::from_fn(|axis| start[axis].max(end[axis])),
    };
    let solids = terrain.solids(path).into_iter();
    solids
        .filter_map(|(position, body)| {
            let (part, face) = entry(body, start, step)?;
            Some((part, Struck::Block { position, face }))
        })
        .min_by(|(left, _), (right, _)| left.total_cmp(right))
}

pub(crate) fn entry(body: Body, start: [f64; 3], step: [f64; 3]) -> Option<(f64, u8)> {
    let (mut enters, mut leaves, mut face) = (0.0_f64, 1.0_f64, 1);
    for (axis, faces) in [(0, [4, 5]), (1, [0, 1]), (2, [2, 3])] {
        if step[axis] == 0.0 {
            if start[axis] < body.low[axis] || start[axis] > body.high[axis] {
                return None;
            }
            continue;
        }
        let low = (body.low[axis] - start[axis]) / step[axis];
        let high = (body.high[axis] - start[axis]) / step[axis];
        if low.min(high) > enters {
            enters = low.min(high);
            face = if low < high { faces[0] } else { faces[1] };
        }
        leaves = leaves.min(low.max(high));
    }
    (enters <= leaves && leaves > 0.0).then_some((enters, face))
}
