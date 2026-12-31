use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

use super::navigation::{Navigation, Routes, clear_sight, closed_door, route};
use super::{Mob, MobPose, Mobs};
use crate::dropped_item::Terrain;
use crate::level::PlayerId;

pub(super) const PERIOD: u64 = 10;
const PLANS_PER_TICK: usize = 64;
const ATTACKS_PER_TICK: usize = 8;
const RANGE_SQUARED: f64 = 16.0 * 16.0;

#[derive(Debug, Default)]
pub(crate) struct Cadence {
    pub(crate) enabled: bool,
    phases: [(BTreeSet<u64>, u64); PERIOD as usize],
}

fn phase(value: u64) -> usize {
    usize::try_from(value % PERIOD).unwrap_or_default()
}

impl Cadence {
    pub(super) fn insert(&mut self, id: u64) {
        self.phases[phase(id)].0.insert(id);
    }

    pub(super) fn remove(&mut self, id: u64) {
        self.phases[phase(id)].0.remove(&id);
    }

    pub(crate) fn due(&self, tick: u64) -> bool {
        self.enabled && !self.phases[phase(tick)].0.is_empty()
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct NearbyPlayer<'a> {
    pub(crate) id: PlayerId,
    pub(crate) eye: [f64; 3],
    pub(crate) feet: [f64; 3],
    pub(crate) held: Option<&'a str>,
    pub(crate) target: bool,
    pub(crate) visible: &'a BTreeMap<u64, MobPose>,
}

#[derive(Clone, Copy)]
pub(crate) enum Act {
    Hit(PlayerId, [f64; 2]),
    Shoot(u64, [f64; 3], [f64; 3]),
    OpenDoor([i32; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Goal {
    Float,
    AvoidBlock,
    FleeSun,
    Panic,
    AvoidMobType,
    StayNearHome,
    HurtByTarget,
    NearestAttackableTarget,
    LeapAtTarget,
    Melee,
    Ranged,
    Tempt,
    FollowParent,
    RandomStroll,
    RandomSwim,
    RandomHover,
    RandomFly,
    LookAtPlayer,
    RandomLookAround,
}

use Goal::{
    AvoidBlock, AvoidMobType, FleeSun, Float, FollowParent, HurtByTarget, LeapAtTarget,
    LookAtPlayer, Melee, NearestAttackableTarget, Panic, RandomFly, RandomHover, RandomLookAround,
    RandomStroll, RandomSwim, Ranged, StayNearHome, Tempt,
};

pub(super) fn goals(profile: &str) -> Option<&'static [Goal]> {
    Some(match profile {
        "still" => &[],
        "wander" | "grazer" => &[
            Float,
            AvoidBlock,
            Panic,
            AvoidMobType,
            StayNearHome,
            Tempt,
            FollowParent,
            RandomStroll,
            LookAtPlayer,
            RandomLookAround,
        ],
        "hunter" => &[
            Float,
            AvoidBlock,
            AvoidMobType,
            HurtByTarget,
            NearestAttackableTarget,
            LeapAtTarget,
            Melee,
            RandomStroll,
            LookAtPlayer,
            RandomLookAround,
        ],
        "archer" => &[
            Float,
            AvoidBlock,
            FleeSun,
            AvoidMobType,
            HurtByTarget,
            NearestAttackableTarget,
            Ranged,
            RandomStroll,
            LookAtPlayer,
            RandomLookAround,
        ],
        "swimmer" => &[RandomSwim, LookAtPlayer, RandomLookAround],
        "flyer" => &[StayNearHome, RandomFly, LookAtPlayer, RandomLookAround],
        "hover" => &[StayNearHome, RandomHover, LookAtPlayer, RandomLookAround],
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug)]
struct Memory {
    player: PlayerId,
    position: [f64; 3],
    seen: u64,
}

const MEMORY_TICKS: u64 = 100;
const SIGHT_PER_TICK: usize = 96;
const NEIGHBORS_PER_PLAN: usize = 48;

struct Senses<'a, 'p> {
    terrain: Terrain<'a>,
    players: &'p [NearbyPlayer<'p>],
    tick: u64,
    daylight: bool,
    sight: usize,
    shade: usize,
    repellent: usize,
    routes: Routes,
}

#[derive(Clone, Copy, Default)]
struct Neighbors {
    threat: Option<[f64; 3]>,
    adult: Option<[f64; 3]>,
}

#[derive(Default)]
struct Intent {
    step: Option<[f64; 3]>,
    look: Option<[f64; 3]>,
    target: Option<Memory>,
    visible: bool,
    action: Option<Act>,
}

#[derive(Debug, Default)]
pub(super) struct Brain {
    pitch: f32,
    pitch_goal: f32,
    gait: [f64; 3],
    body_yaw: f32,
    head_yaw: f32,
    body_goal: f32,
    head_goal: f32,
    step: [f64; 3],
    until: u64,
    hit_until: u64,
    flee: [f64; 3],
    attack_at: u64,
    route: Vec<[f64; 3]>,
    route_goal: Option<[f64; 3]>,
    blocked: bool,
    search_at: u64,
    memory: Option<Memory>,
    attacker: Option<(PlayerId, u64)>,
    leap: bool,
    leap_at: u64,
    shade_at: u64,
    repellent: Option<[i32; 3]>,
    pub(super) floats: bool,
}

impl Brain {
    pub(super) fn pushed(&mut self, push: [f64; 3], tick: u64, attacker: Option<PlayerId>) {
        if let Some(player) = attacker {
            self.attacker = Some((player, tick));
        }
        self.gait = [0.0; 3];
        self.hit_until = tick + 5;
        self.flee = push;
        self.route.clear();
    }

    pub(super) fn drive(&self, tick: u64, position: [f64; 3], nav: Navigation) -> [f64; 3] {
        if tick < self.until && tick >= self.hit_until {
            self.route.last().map_or(self.step, |point| {
                let delta = difference(*point, position);
                let speed = length_squared(self.step).sqrt();
                nav.direction(delta, speed.min(length_squared(delta).sqrt()))
            })
        } else {
            [0.0; 3]
        }
    }

    pub(super) fn rotation(&self) -> [f32; 3] {
        [self.pitch, self.body_yaw, self.head_yaw]
    }

    pub(super) fn turning(&self) -> bool {
        self.body_yaw != self.body_goal
            || self.head_yaw != self.head_goal
            || self.pitch != self.pitch_goal
    }

    pub(super) fn pace(&mut self, tick: u64, target: [f64; 3]) -> [f64; 3] {
        if tick < self.hit_until {
            return [0.0; 3];
        }
        for (pace, goal) in self.gait.iter_mut().zip(target) {
            let error = goal - *pace;
            *pace = if error.abs() < 0.005 {
                goal
            } else {
                *pace + error * 0.6
            };
        }
        self.gait
    }

    pub(super) fn observe(&mut self, drive: [f64; 3], step: [f64; 3]) {
        if drive != [0.0; 3] && (0..3).map(|axis| drive[axis] * step[axis]).sum::<f64>() < 0.0001 {
            self.gait = [0.0; 3];
            self.until = 0;
            self.blocked = true;
            self.route.clear();
        }
        if drive != [0.0; 3]
            && step[0].hypot(step[2]) > 0.008
            && let Some(yaw) = yaw(step)
        {
            self.body_goal = yaw;
        }
        self.pitch += (self.pitch_goal - self.pitch).clamp(-12.0, 12.0);
        self.body_yaw = turn(self.body_yaw, self.body_goal, 10.0);
        self.head_yaw = turn(self.head_yaw, self.head_goal, 18.0);
    }

    fn stop(&mut self) {
        self.gait = [0.0; 3];
        self.pitch_goal = self.pitch;
        self.step = [0.0; 3];
        self.route.clear();
        self.blocked = false;
        self.memory = None;
        self.floats = false;
        self.leap = false;
        self.repellent = None;
        self.body_goal = self.body_yaw;
        self.head_goal = self.head_yaw;
    }

    fn steer(&mut self, step: [f64; 3], look: [f64; 3], tick: u64) {
        let facing = if look == [0.0; 3] { step } else { look };
        if let Some(yaw) = yaw(facing) {
            self.head_goal = yaw;
        }
        self.pitch_goal = pitch(facing);
        self.step = step;
        self.until = tick + PERIOD;
    }
}

fn turn(old: f32, goal: f32, max: f32) -> f32 {
    let angle = (goal - old + 180.0).rem_euclid(360.0) - 180.0;
    if angle.abs() <= max {
        goal
    } else {
        (old + angle.clamp(-max, max)).rem_euclid(360.0)
    }
}

#[allow(clippy::cast_possible_truncation)]
fn yaw([x, _, z]: [f64; 3]) -> Option<f32> {
    (x != 0.0 || z != 0.0).then(|| ((-x).atan2(z).to_degrees() as f32).rem_euclid(360.0))
}

#[allow(clippy::cast_possible_truncation)]
fn pitch([x, y, z]: [f64; 3]) -> f32 {
    (-y).atan2(x.hypot(z)).to_degrees() as f32
}

impl Mobs {
    pub(crate) fn plan(
        &mut self,
        terrain: Terrain<'_>,
        players: &[NearbyPlayer<'_>],
        ticks: u64,
        daylight: bool,
    ) -> Vec<Act> {
        let mut actions = Vec::new();
        if players.is_empty() {
            return actions;
        }
        let mut senses = Senses {
            terrain,
            players,
            tick: ticks,
            daylight,
            sight: SIGHT_PER_TICK,
            shade: 8,
            repellent: 128,
            routes: Routes::default(),
        };
        let (ids, cursor) = &mut self.cadence.phases[phase(ticks)];
        let order = ids
            .range((Excluded(*cursor), Unbounded))
            .chain(ids.range(..=*cursor));
        let first = order.clone().next().copied();
        for &id in order.take(PLANS_PER_TICK) {
            *cursor = id;
            let Some(mob) = self.all.get(&id).filter(|mob| mob.death == 0) else {
                continue;
            };
            let nearest = players
                .iter()
                .map(|player| {
                    (
                        length_squared(difference(player.feet, mob.position)),
                        player,
                    )
                })
                .filter(|(distance, _)| *distance < RANGE_SQUARED)
                .min_by(|(a, _), (b, _)| a.total_cmp(b))
                .map(|(_, player)| player);
            let neighbors = if nearest.is_some() {
                neighbors(mob, &self.all, &self.chunks)
            } else {
                Neighbors::default()
            };
            let Some(mob) = self.all.get_mut(&id) else {
                continue;
            };
            let Some(nearest) = nearest else {
                mob.brain.stop();
                continue;
            };
            if let Some(act) = mob.plan(
                id,
                &mut senses,
                neighbors,
                nearest,
                actions.len() < ATTACKS_PER_TICK,
            ) {
                actions.push(act);
                if matches!(act, Act::Hit(..)) {
                    mob.swing = true;
                    self.changed.insert(id);
                }
            }
            if mob.brain.drive(ticks, mob.position, mob.species.navigation) != [0.0; 3]
                || mob.brain.turning()
            {
                self.awake.insert(id);
            }
        }
        if ids.len() <= PLANS_PER_TICK
            && let Some(first) = first
        {
            *cursor = first;
        }
        actions
    }
}

fn neighbors(
    mob: &Mob,
    all: &BTreeMap<u64, Mob>,
    chunks: &BTreeMap<[i32; 2], BTreeSet<u64>>,
) -> Neighbors {
    let baby = mob.species.goals.contains(&FollowParent) && mob.flag("IsBaby");
    if !baby && mob.species.threat == "-" {
        return Neighbors::default();
    }
    let at = crate::dropped_item::block_at(mob.position);
    let low = [(at[0] - 8).div_euclid(16), (at[2] - 8).div_euclid(16)];
    let high = [(at[0] + 8).div_euclid(16), (at[2] + 8).div_euclid(16)];
    let ids = (low[0]..=high[0])
        .flat_map(|x| (low[1]..=high[1]).map(move |z| [x, z]))
        .filter_map(|chunk| chunks.get(&chunk))
        .flatten()
        .take(NEIGHBORS_PER_PLAN);
    let mut threat = (64.0, None);
    let mut adult = (64.0, None);
    for other in ids
        .filter_map(|id| all.get(id))
        .filter(|other| other.death == 0)
    {
        let distance = length_squared(difference(other.position, mob.position));
        if distance < threat.0
            && mob
                .species
                .threat
                .split(',')
                .any(|kind| kind == other.species.name)
        {
            threat = (distance, Some(other.position));
        }
        if baby
            && distance < adult.0
            && other.species.name == mob.species.name
            && !other.flag("IsBaby")
        {
            adult = (distance, Some(other.position));
        }
    }
    Neighbors {
        threat: threat.1,
        adult: adult.1,
    }
}

impl Senses<'_, '_> {
    fn visible(&mut self, origin: [f64; 3], eye: [f64; 3]) -> bool {
        if self.sight == 0 {
            return false;
        }
        self.sight -= 1;
        clear_sight(self.terrain, origin, eye)
    }
}

impl Mob {
    fn eye(&self) -> [f64; 3] {
        let body = self.body();
        let [x, y, z] = self.position;
        [x, y + (body.high[1] - y) * 0.8, z]
    }

    fn plan(
        &mut self,
        id: u64,
        senses: &mut Senses<'_, '_>,
        neighbors: Neighbors,
        nearest: &NearbyPlayer<'_>,
        can_attack: bool,
    ) -> Option<Act> {
        let tick = senses.tick;
        let eye = self.eye();
        let mut plan = Intent::default();
        self.brain.floats = false;
        self.brain.leap = false;
        for &goal in self.species.goals {
            match goal {
                Float => self.brain.floats = self.species.rules & super::WATER == 0,
                HurtByTarget | NearestAttackableTarget if plan.target.is_none() => {
                    let preferred = if goal == HurtByTarget {
                        self.brain
                            .attacker
                            .filter(|(_, hit)| tick - hit < MEMORY_TICKS)
                            .map(|(id, _)| id)
                    } else {
                        None
                    };
                    if goal == NearestAttackableTarget || preferred.is_some() {
                        self.find_target(senses, &mut plan, preferred);
                    }
                }
                Melee | Ranged if plan.step.is_none() => {
                    self.fight(id, senses, &mut plan, goal == Melee, can_attack);
                }
                LeapAtTarget
                    if plan.step.is_none()
                        && self.species.leaps
                        && self.ground
                        && tick >= self.brain.leap_at
                        && plan.visible =>
                {
                    if let Some(target) = plan.target {
                        let delta = difference(target.position, self.position);
                        if (4.0..16.0).contains(&length_squared(delta)) {
                            self.brain.leap = true;
                            self.brain.leap_at = tick + 40;
                            plan.step = Some(horizontal(delta, self.species.pace * 1.6));
                        }
                    }
                }
                LookAtPlayer | RandomLookAround if plan.look.is_none() => {
                    let glance = tick.wrapping_add(id.wrapping_mul(73)) % 120;
                    let delta = difference(nearest.eye, eye);
                    if goal == LookAtPlayer
                        && glance < 30
                        && length_squared(delta) < 36.0
                        && senses.visible(eye, nearest.eye)
                    {
                        plan.look = Some(delta);
                    } else if goal == RandomLookAround && (60..80).contains(&glance) {
                        let facing = f64::from(self.brain.body_yaw).to_radians();
                        let (sin, cos) = facing.sin_cos();
                        plan.look = Some([0.6 * cos - sin, 0.05, 0.6 * sin + cos]);
                    }
                }
                _ if plan.step.is_none() => {
                    plan.step = self.travel(goal, senses, neighbors, &mut plan.look, id);
                }
                _ => {}
            }
        }
        let step = plan.step.unwrap_or_default();
        if self.species.doors
            && can_attack
            && self.brain.blocked
            && plan.action.is_none()
            && let Some(at) = closed_door(senses.terrain, self.body(), step)
        {
            plan.action = Some(Act::OpenDoor(at));
            self.brain.blocked = false;
            self.brain.route.clear();
        }
        let step = self.routed(step, plan.target.map(|target| target.position), senses);
        self.brain.steer(step, plan.look.unwrap_or_default(), tick);
        plan.action
    }

    fn find_target(
        &mut self,
        senses: &mut Senses<'_, '_>,
        plan: &mut Intent,
        preferred: Option<PlayerId>,
    ) {
        let position = self.position;
        let candidates = senses.players.iter().filter_map(move |player| {
            let distance = length_squared(difference(player.feet, position));
            (player.target
                && preferred.is_none_or(|id| id == player.id)
                && distance < RANGE_SQUARED)
                .then_some((distance, player))
        });
        let mut best = [None, None];
        for candidate in candidates.clone() {
            if best[0].is_none_or(|(distance, _)| candidate.0 < distance) {
                best[1] = best[0];
                best[0] = Some(candidate);
            } else if best[1].is_none_or(|(distance, _)| candidate.0 < distance) {
                best[1] = Some(candidate);
            }
        }
        let eye = self.eye();
        let visible = best
            .into_iter()
            .flatten()
            .find(|(_, player)| senses.visible(eye, player.eye))
            .or_else(|| {
                if best[1].is_none() || senses.sight == 0 {
                    return None;
                }
                let mut farther: Vec<_> = candidates
                    .filter(|(_, player)| {
                        best.into_iter()
                            .flatten()
                            .all(|(_, nearer)| nearer.id != player.id)
                    })
                    .collect();
                farther.sort_unstable_by(|(a, first), (b, second)| {
                    a.total_cmp(b).then_with(|| first.id.cmp(&second.id))
                });
                farther
                    .into_iter()
                    .take(senses.sight)
                    .find(|(_, player)| senses.visible(eye, player.eye))
            });
        if let Some((_, player)) = visible {
            let memory = Memory {
                player: player.id,
                position: player.feet,
                seen: senses.tick,
            };
            plan.target = Some(memory);
            plan.visible = true;
            self.brain.memory = Some(memory);
            return;
        }
        if preferred.is_none() {
            self.brain.memory = self.brain.memory.filter(|memory| {
                senses.tick - memory.seen < MEMORY_TICKS
                    && senses
                        .players
                        .iter()
                        .any(|player| player.id == memory.player && player.target)
            });
            plan.target = self.brain.memory;
        }
    }

    fn fight(
        &mut self,
        id: u64,
        senses: &Senses<'_, '_>,
        plan: &mut Intent,
        melee: bool,
        can_attack: bool,
    ) {
        let Some(target) = plan.target else { return };
        let delta = difference(target.position, self.position);
        let distance = length_squared(delta);
        let tick = senses.tick;
        let player = plan
            .visible
            .then(|| senses.players.iter().find(|p| p.id == target.player))
            .flatten();
        if let Some(player) = player {
            let eye = self.eye();
            let aim = difference(player.eye, eye);
            plan.look.get_or_insert(aim);
            if can_attack
                && tick >= self.brain.attack_at
                && tick >= self.brain.hit_until
                && player.visible.contains_key(&id)
                && distance < if melee { 2.0 } else { 144.0 }
            {
                self.brain.attack_at = tick + if melee { 20 } else { 60 };
                plan.action = Some(if melee {
                    Act::Hit(target.player, [delta[0], delta[2]])
                } else {
                    Act::Shoot(id, eye, aim)
                });
            }
        }
        let pace = self.species.pace;
        let speed = if melee || !plan.visible {
            if distance < 1.5 { 0.0 } else { pace }
        } else if distance < 25.0 {
            -pace
        } else if distance > 81.0 {
            pace
        } else {
            0.0
        };
        plan.step = Some(self.species.navigation.direction(delta, speed));
    }

    fn travel(
        &mut self,
        goal: Goal,
        senses: &mut Senses<'_, '_>,
        neighbors: Neighbors,
        look: &mut Option<[f64; 3]>,
        id: u64,
    ) -> Option<[f64; 3]> {
        let tick = senses.tick;
        let pace = self.species.pace;
        Some(match goal {
            Panic
                if self.hit_at.is_some_and(|hit| tick - hit < 40)
                    && length_squared(self.brain.flee) > 0.0 =>
            {
                horizontal(self.brain.flee, pace * 1.75)
            }
            Tempt if self.species.food != "-" => {
                let (distance, player) = senses
                    .players
                    .iter()
                    .filter(|player| {
                        player.held.is_some_and(|item| {
                            self.species.food.split(',').any(|food| item == food)
                        })
                    })
                    .map(|player| {
                        (
                            length_squared(difference(player.feet, self.position)),
                            player,
                        )
                    })
                    .filter(|(distance, _)| *distance < 100.0)
                    .min_by(|(a, _), (b, _)| a.total_cmp(b))?;
                let eye = self.eye();
                if !senses.visible(eye, player.eye) {
                    return None;
                }
                look.get_or_insert_with(|| difference(player.eye, eye));
                self.species.navigation.direction(
                    difference(player.feet, self.position),
                    if distance > 2.25 { pace * 1.16 } else { 0.0 },
                )
            }
            AvoidMobType => horizontal(difference(self.position, neighbors.threat?), pace * 1.35),
            FollowParent => {
                let delta = difference(neighbors.adult?, self.position);
                if length_squared(delta) < 6.25 {
                    return None;
                }
                self.species.navigation.direction(delta, pace * 1.15)
            }
            StayNearHome if self.species.home > 0.0 => {
                let delta = difference(self.home, self.position);
                if length_squared(delta) <= self.species.home.powi(2) {
                    return None;
                }
                self.species.navigation.direction(delta, pace)
            }
            AvoidBlock if self.species.avoid != "-" => self.avoid_block(senses)?,
            FleeSun
                if senses.daylight
                    && self.species.sun
                    && senses.shade > 0
                    && tick >= self.brain.shade_at =>
            {
                senses.shade -= 1;
                let shelter = self.flee_sun(senses.terrain);
                self.brain.shade_at = tick + if shelter.is_some() { PERIOD } else { 80 };
                shelter?
            }
            RandomStroll => self.wander(id, tick, false),
            RandomSwim
                if self
                    .species
                    .navigation
                    .in_water(senses.terrain, self.body()) =>
            {
                self.wander(id, tick, true)
            }
            RandomHover => {
                let [x, _, z] = self.wander(id, tick, true);
                let rise = (self.home[1] + 0.6 - self.position[1]).clamp(-pace / 3.0, pace / 3.0);
                [x, rise, z]
            }
            RandomFly => self.wander(id, tick, true),
            _ => return None,
        })
    }

    fn avoid_block(&mut self, senses: &mut Senses<'_, '_>) -> Option<[f64; 3]> {
        use crate::dropped_item::{block_at, to_wire};

        let center = |at: [i32; 3]| {
            let [x, y, z] = at.map(f64::from);
            [x + 0.5, y, z + 0.5]
        };
        let repels = |at| {
            senses
                .terrain
                .name_at(to_wire(center(at)))
                .and_then(|name| name.strip_prefix("minecraft:"))
                .is_some_and(|name| self.species.avoid.split(',').any(|block| block == name))
        };
        self.brain.repellent = self.brain.repellent.filter(|&at| {
            let delta = difference(self.position, center(at));
            length_squared(delta) < 64.0 && repels(at)
        });
        if self.brain.repellent.is_none() {
            let [x, y, z] = block_at(self.position);
            let nearby = [0, 1, 2, 3]
                .into_iter()
                .flat_map(|r| {
                    [
                        [r, 0],
                        [-r, 0],
                        [0, r],
                        [0, -r],
                        [r, r],
                        [r, -r],
                        [-r, r],
                        [-r, -r],
                    ]
                })
                .skip(7)
                .take(senses.repellent);
            for [dx, dz] in nearby {
                senses.repellent -= 1;
                let at = [x + dx, y, z + dz];
                if repels(at) {
                    self.brain.repellent = Some(at);
                    break;
                }
            }
        }
        let mut delta = difference(self.position, center(self.brain.repellent?));
        if delta[0].hypot(delta[2]) < 0.01 {
            delta[0] = 1.0;
        }
        Some(horizontal(delta, self.species.pace * 1.35))
    }

    fn flee_sun(&self, terrain: Terrain<'_>) -> Option<[f64; 3]> {
        let [x, y, z] = crate::dropped_item::block_at(self.eye());
        let shaded = |x, z| {
            (y + 1..=y + 8).any(|above| {
                terrain.world.block([x, above, z]).is_some_and(|block| {
                    terrain.collision.boxes(block) == [meow_protocol::CollisionBox::CUBE]
                })
            })
        };
        if shaded(x, z) {
            return None;
        }
        for distance in 1..=4 {
            for [dx, dz] in [[distance, 0], [-distance, 0], [0, distance], [0, -distance]] {
                if shaded(x + dx, z + dz) {
                    let offset = [f64::from(dx), 0.0, f64::from(dz)];
                    return Some(horizontal(offset, self.species.pace * 1.25));
                }
            }
        }
        None
    }

    fn routed(
        &mut self,
        mut step: [f64; 3],
        goal: Option<[f64; 3]>,
        senses: &mut Senses<'_, '_>,
    ) -> [f64; 3] {
        let nav = self.species.navigation;
        if !self.brain.route.is_empty()
            && match (self.brain.route_goal, goal) {
                (Some(before), Some(now)) => length_squared(difference(now, before)) > 9.0,
                (None, None) => false,
                _ => true,
            }
        {
            self.brain.route.clear();
        }
        if step == [0.0; 3] {
            self.brain.route.clear();
            self.brain.blocked = false;
        } else {
            if self.brain.blocked && senses.tick >= self.brain.search_at {
                let path = route(
                    senses.terrain,
                    self.body(),
                    nav,
                    step,
                    goal,
                    &mut senses.routes,
                );
                if let Some(path) = path {
                    self.brain.route = path;
                    self.brain.route_goal = goal;
                    self.brain.blocked = false;
                    self.brain.search_at = senses.tick + 20;
                }
            }
            if self
                .brain
                .route
                .last()
                .is_some_and(|point| nav.reached(difference(*point, self.position)))
            {
                self.brain.route.pop();
            }
            if let Some(point) = self.brain.route.last() {
                step = nav.direction(
                    difference(*point, self.position),
                    length_squared(step).sqrt(),
                );
            }
        }
        step
    }

    pub(super) fn leap(&mut self) -> bool {
        std::mem::take(&mut self.brain.leap)
    }
}

fn difference(to: [f64; 3], from: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| to[axis] - from[axis])
}

pub(super) fn horizontal([x, _, z]: [f64; 3], speed: f64) -> [f64; 3] {
    let distance = x.hypot(z);
    let scale = if distance > 0.0 {
        speed / distance
    } else {
        0.0
    };
    [x * scale, 0.0, z * scale]
}

pub(super) fn scale_to(delta: [f64; 3], speed: f64) -> [f64; 3] {
    let length = length_squared(delta).sqrt();
    if length == 0.0 {
        [0.0; 3]
    } else {
        delta.map(|value| value * speed / length)
    }
}

fn length_squared(position: [f64; 3]) -> f64 {
    position.into_iter().map(|axis| axis * axis).sum()
}

impl Mob {
    fn wander(&self, id: u64, tick: u64, free: bool) -> [f64; 3] {
        let speed = self.species.pace;
        let shift = id.wrapping_mul(73);
        let phase = tick.wrapping_add(shift % 97);
        let walking = 30 + shift % 21;
        let period = if free {
            31
        } else {
            walking + self.species.pause
        };
        if !free && phase % period >= walking {
            return [0.0; 3];
        }
        let choice = shift.wrapping_add(phase / period * 13);
        let [x, _, z] = match choice % 4 {
            0 => [speed, 0.0, 0.0],
            1 => [0.0, 0.0, speed],
            2 => [-speed, 0.0, 0.0],
            _ => [0.0, 0.0, -speed],
        };
        let y = if free {
            if choice & 4 == 0 {
                speed / 3.0
            } else {
                -speed / 3.0
            }
        } else {
            0.0
        };
        [x, y, z]
    }
}
