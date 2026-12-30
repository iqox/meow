use std::collections::BTreeSet;
use std::ops::Bound::{Excluded, Unbounded};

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
    Cow,
    Zombie,
    Skeleton,
    Bat,
}

#[derive(Debug)]
pub(super) struct Brain {
    pub(super) behavior: Option<Behavior>,
    pub(super) yaw: f32,
    step: [f64; 3],
    until: u64,
    hit_until: u64,
    flee: [f64; 3],
    attack_at: u64,
    detour: u8,
}

impl Brain {
    pub(super) fn new(kind: &str) -> Self {
        let behavior = match kind {
            "cow" => Some(Behavior::Cow),
            "zombie" => Some(Behavior::Zombie),
            "skeleton" => Some(Behavior::Skeleton),
            "bat" => Some(Behavior::Bat),
            _ => None,
        };
        Self {
            behavior,
            yaw: 0.0,
            step: [0.0; 3],
            until: 0,
            hit_until: 0,
            flee: [0.0; 3],
            attack_at: 0,
            detour: 0,
        }
    }

    pub(super) fn pushed(&mut self, push: [f64; 3], tick: u64) {
        self.hit_until = tick + 5;
        self.flee = push;
    }

    pub(super) fn drive(&self, tick: u64) -> [f64; 3] {
        if tick < self.until && tick >= self.hit_until {
            self.step
        } else {
            [0.0; 3]
        }
    }

    pub(super) fn observe(&mut self, drive: [f64; 3], step: [f64; 3]) {
        if drive != [0.0; 3] {
            let progress: f64 = (0..3).map(|axis| drive[axis] * step[axis]).sum();
            if progress < 0.0001 {
                self.until = 0;
                self.detour = self.detour % 2 + 1;
            } else {
                self.detour = 0;
            }
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn steer(&mut self, mut step: [f64; 3], tick: u64) {
        if self.detour != 0 {
            let side = if self.detour == 1 { 1.0 } else { -1.0 };
            step = [-side * step[2], step[1], side * step[0]];
        }
        if step[0] != 0.0 || step[2] != 0.0 {
            self.yaw = (-step[0]).atan2(step[2]).to_degrees() as f32;
        }
        self.step = step;
        self.until = tick + PERIOD;
    }
}

impl Mobs {
    pub(crate) fn plan(
        &mut self,
        terrain: Terrain<'_>,
        players: &[NearbyPlayer<'_>],
        ticks: u64,
    ) -> Vec<Act> {
        let mut actions = Vec::new();
        if players.is_empty() {
            return actions;
        }
        let (ids, cursor) = &mut self.cadence.phases[phase(ticks)];
        for &id in ids
            .range((Excluded(*cursor), Unbounded))
            .chain(ids.range(..=*cursor))
            .take(PLANS_PER_TICK)
        {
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
            ) {
                actions.push(act);
            }
            if mob.brain.drive(ticks) != [0.0; 3] {
                self.awake.insert(id);
            }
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
    ) -> Option<Act> {
        let behavior = self.brain.behavior?;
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
            self.brain.step = [0.0; 3];
            return None;
        }
        let origin = [
            self.position[0],
            self.position[1] + self.species.height * 0.8,
            self.position[2],
        ];
        let mut action = None;
        let step = match behavior {
            Behavior::Cow => {
                if self.hit_at.is_some_and(|hit| tick - hit < 40)
                    && length_squared(self.brain.flee) > 0.0
                {
                    horizontal(self.brain.flee, 0.15)
                } else if let Some((distance, delta, _)) = nearest(|player| player.wheat) {
                    horizontal(delta, if distance > 2.25 { 0.1 } else { 0.0 })
                } else {
                    wander(id, tick, 0.067, false)
                }
            }
            Behavior::Bat => wander(id, tick, 0.09, true),
            Behavior::Zombie | Behavior::Skeleton => {
                let Some((distance, delta, target)) = nearest(|player| player.target) else {
                    self.brain.step = [0.0; 3];
                    return None;
                };
                let melee = behavior == Behavior::Zombie;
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
                let speed = if melee {
                    if distance < 1.5 { 0.0 } else { 0.125 }
                } else if distance < 25.0 {
                    -0.1
                } else if distance > 81.0 {
                    0.1
                } else {
                    0.0
                };
                horizontal(delta, speed)
            }
        };
        self.brain.steer(step, tick);
        action
    }
}

fn difference(to: [f64; 3], from: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| to[axis] - from[axis])
}

fn horizontal([x, _, z]: [f64; 3], speed: f64) -> [f64; 3] {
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

fn wander(id: u64, tick: u64, speed: f64, flying: bool) -> [f64; 3] {
    let choice = id
        .wrapping_mul(73)
        .wrapping_add(tick / if flying { 31 } else { 42 });
    let direction = match choice % 4 {
        0 => [speed, 0.0, 0.0],
        1 => [0.0, 0.0, speed],
        2 => [-speed, 0.0, 0.0],
        _ => [0.0, 0.0, -speed],
    };
    if flying {
        [
            direction[0],
            if choice & 4 == 0 {
                speed / 3.0
            } else {
                -speed / 3.0
            },
            direction[2],
        ]
    } else if choice.is_multiple_of(5) {
        direction
    } else {
        [0.0; 3]
    }
}
