use std::collections::BTreeSet;
use std::ops::Bound::{Excluded, Unbounded};

use super::navigation::{WORLD_SEARCH_BUDGET, route};
use super::{Mob, Mobs};
use crate::dropped_item::Terrain;
use crate::level::PlayerId;
use crate::projectile::first_solid;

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
    pub(crate) wheat: bool,
    pub(crate) target: bool,
    pub(crate) visible: &'a BTreeSet<u64>,
}

#[derive(Clone, Copy)]
pub(crate) enum Act {
    Hit(PlayerId, [f64; 2]),
    Shoot(u64, [f64; 3], [f64; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Behavior {
    Still,
    Wander,
    Grazer,
    Hunter,
    Archer,
    Swimmer,
    Flyer,
}

impl Behavior {
    pub(super) fn read(value: &str) -> Option<Self> {
        Some(match value {
            "still" => Self::Still,
            "wander" => Self::Wander,
            "grazer" => Self::Grazer,
            "hunter" => Self::Hunter,
            "archer" => Self::Archer,
            "swimmer" => Self::Swimmer,
            "flyer" => Self::Flyer,
            _ => return None,
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct Brain {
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
    blocked: bool,
    search_at: u64,
}

impl Brain {
    pub(super) fn pushed(&mut self, push: [f64; 3], tick: u64) {
        self.hit_until = tick + 5;
        self.flee = push;
        self.route.clear();
    }

    pub(super) fn drive(&self, tick: u64, position: [f64; 3]) -> [f64; 3] {
        if tick < self.until && tick >= self.hit_until {
            self.route.last().map_or(self.step, |point| {
                let delta = difference(*point, position);
                let speed = self.step[0].hypot(self.step[2]);
                horizontal(delta, speed.min(delta[0].hypot(delta[2])))
            })
        } else {
            [0.0; 3]
        }
    }

    pub(super) fn rotation(&self) -> [f32; 3] {
        [0.0, self.body_yaw, self.head_yaw]
    }

    pub(super) fn turning(&self) -> bool {
        self.body_yaw != self.body_goal || self.head_yaw != self.head_goal
    }

    pub(super) fn observe(&mut self, drive: [f64; 3], step: [f64; 3]) {
        if drive != [0.0; 3] && (0..3).map(|axis| drive[axis] * step[axis]).sum::<f64>() < 0.0001 {
            self.until = 0;
            self.blocked = true;
            self.route.clear();
        }
        self.body_yaw = turn(self.body_yaw, self.body_goal, 10.0);
        self.head_yaw = turn(self.head_yaw, self.head_goal, 18.0);
    }

    fn stop(&mut self) {
        self.step = [0.0; 3];
        self.route.clear();
        self.blocked = false;
        self.body_goal = self.body_yaw;
        self.head_goal = self.head_yaw;
    }

    fn steer(&mut self, step: [f64; 3], look: [f64; 3], tick: u64) {
        if let Some(yaw) = yaw(step) {
            self.body_goal = yaw;
        }
        if let Some(yaw) = yaw(look).or_else(|| yaw(step)) {
            self.head_goal = yaw;
        }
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

impl Mobs {
    pub(crate) fn plan(
        &mut self,
        terrain: Terrain<'_>,
        players: &[NearbyPlayer<'_>],
        ticks: u64,
    ) -> Vec<Act> {
        let mut actions = Vec::new();
        let mut search_budget = WORLD_SEARCH_BUDGET;
        if players.is_empty() {
            return actions;
        }
        let (ids, cursor) = &mut self.cadence.phases[phase(ticks)];
        let order = ids
            .range((Excluded(*cursor), Unbounded))
            .chain(ids.range(..=*cursor));
        let first = order.clone().next().copied();
        for &id in order.take(PLANS_PER_TICK) {
            *cursor = id;
            let Some(mob) = self.all.get_mut(&id).filter(|mob| mob.death == 0) else {
                continue;
            };
            if let Some(act) = mob.plan(
                id,
                players,
                ticks,
                terrain,
                actions.len() < ATTACKS_PER_TICK,
                &mut search_budget,
            ) {
                actions.push(act);
            }
            if mob.brain.drive(ticks, mob.position) != [0.0; 3] || mob.brain.turning() {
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

impl Mob {
    fn plan(
        &mut self,
        id: u64,
        players: &[NearbyPlayer<'_>],
        tick: u64,
        terrain: Terrain<'_>,
        can_attack: bool,
        search_budget: &mut usize,
    ) -> Option<Act> {
        let behavior = self.species.behavior;
        let nearest = |accepts: fn(&NearbyPlayer<'_>) -> bool| {
            players
                .iter()
                .filter(|player| accepts(player))
                .filter_map(|player| {
                    let delta = difference(player.feet, self.position);
                    let distance = length_squared(delta);
                    (distance < RANGE_SQUARED).then_some((distance, delta, player))
                })
                .min_by(|(a, ..), (b, ..)| a.total_cmp(b))
        };
        if !players
            .iter()
            .any(|player| length_squared(difference(player.feet, self.position)) < RANGE_SQUARED)
        {
            self.brain.stop();
            return None;
        }
        let origin = [
            self.position[0],
            self.position[1] + self.species.height * 0.8,
            self.position[2],
        ];
        let mut action = None;
        let mut look = [0.0; 3];
        let mut step = match behavior {
            Behavior::Still => return None,
            Behavior::Wander | Behavior::Grazer => {
                if self.hit_at.is_some_and(|hit| tick - hit < 40)
                    && length_squared(self.brain.flee) > 0.0
                {
                    horizontal(self.brain.flee, self.species.pace * 1.75)
                } else if let Some((distance, delta, _)) = (behavior == Behavior::Grazer)
                    .then(|| nearest(|player| player.wheat))
                    .flatten()
                {
                    look = delta;
                    horizontal(
                        delta,
                        if distance > 2.25 {
                            self.species.pace * 1.16
                        } else {
                            0.0
                        },
                    )
                } else {
                    self.wander(id, tick)
                }
            }
            Behavior::Flyer => self.wander(id, tick),
            Behavior::Swimmer => {
                let [x, y, z] = self.position;
                let middle = y.midpoint(self.body().high[1]);
                if terrain.submerges(crate::dropped_item::to_wire([x, middle, z])) {
                    self.wander(id, tick)
                } else {
                    [0.0; 3]
                }
            }
            Behavior::Hunter | Behavior::Archer => {
                if let Some((distance, delta, target)) = nearest(|player| player.target) {
                    let melee = behavior == Behavior::Hunter;
                    look = delta;
                    let ready =
                        can_attack && tick >= self.brain.attack_at && tick >= self.brain.hit_until;
                    let aim = difference(target.eye, origin);
                    if ready
                        && target.visible.contains(&id)
                        && distance < if melee { 2.0 } else { 144.0 }
                        && first_solid(terrain, origin, aim).is_none()
                    {
                        self.brain.attack_at = tick + if melee { 20 } else { 60 };
                        action = Some(if melee {
                            Act::Hit(target.id, [delta[0], delta[2]])
                        } else {
                            Act::Shoot(id, origin, aim)
                        });
                    }
                    let pace = self.species.pace;
                    let speed = if melee {
                        if distance < 1.5 { 0.0 } else { pace }
                    } else if distance < 25.0 {
                        -pace
                    } else if distance > 81.0 {
                        pace
                    } else {
                        0.0
                    };
                    horizontal(delta, speed)
                } else {
                    self.wander(id, tick)
                }
            }
        };
        if step == [0.0; 3] {
            self.brain.route.clear();
            self.brain.blocked = false;
        } else if matches!(behavior, Behavior::Flyer | Behavior::Swimmer) {
            if self.brain.blocked {
                step = [step[2], -step[1], -step[0]];
                self.brain.blocked = false;
            }
        } else {
            if self.brain.blocked && tick >= self.brain.search_at && *search_budget >= 4 {
                self.brain.route = route(terrain, self.position, self.body(), step, search_budget);
                self.brain.blocked = false;
                self.brain.search_at = tick + 20;
            }
            if self.brain.route.last().is_some_and(|point| {
                (point[0] - self.position[0]).hypot(point[2] - self.position[2]) < 0.05
            }) {
                self.brain.route.pop();
            }
            if let Some(point) = self.brain.route.last() {
                step = horizontal(difference(*point, self.position), step[0].hypot(step[2]));
            }
        }
        self.brain.steer(step, look, tick);
        action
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

fn length_squared(position: [f64; 3]) -> f64 {
    position.into_iter().map(|axis| axis * axis).sum()
}

impl Mob {
    fn wander(&self, id: u64, tick: u64) -> [f64; 3] {
        let free = matches!(self.species.behavior, Behavior::Flyer | Behavior::Swimmer);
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
