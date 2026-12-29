use std::collections::{BTreeMap, BTreeSet};

use xo_protocol::{
    ACTOR_FLAG_HAS_COLLISION, ACTOR_FLAG_HAS_GRAVITY, ActorMetadata, AddActor, GamePacket,
    METADATA_EXPERIENCE_VALUE, MOVE_FLAG_ON_GROUND, MetadataValue, MoveActorAbsolute, SetActorData,
};
use xo_world::MIN_Y;

use crate::dropped_item::{Body, Terrain, to_wire};
use crate::level::{Moving, PlayerId, chunk_of};
use crate::projectile::Target;

const FIRST_ORB: u64 = 1 << 46;
const MAX_ORBS: usize = 1_024;
const MAX_PER_CHUNK: usize = 16;
const LIFE: u16 = 6_000;
const PICKUP_DELAY: u64 = 6;
const REACH: f64 = 7.25;
const MERGE_DISTANCE: f64 = 0.75;
const HALF_SIZE: f64 = 0.125;
const GRAVITY: f64 = 0.04;
const WATER_RISE: f64 = 0.02;

type Chunk = [i32; 2];

#[derive(Debug, Default)]
pub(crate) struct Orbs {
    pub(crate) active: BTreeMap<u64, Orb>,
    chunks: BTreeMap<Chunk, BTreeSet<u64>>,
    pub(crate) collected: BTreeMap<PlayerId, u32>,
    last: u64,
}

#[derive(Debug)]
pub(crate) struct Orb {
    points: u32,
    shown_points: u32,
    points_changed: bool,
    age: u64,
    remaining: u16,
    position: [f64; 3],
    velocity: [f64; 3],
    sent: [f32; 3],
    moved: bool,
    on_ground: bool,
}

impl Orbs {
    pub(crate) fn drop(&mut self, position: [f32; 3], points: u32) {
        let chunk = chunk_of(position);
        let position = position.map(f64::from);
        let at_limit = self.active.len() >= MAX_ORBS;
        let nearby = self.nearby(position, None);
        let ids = self.chunks.get(&chunk);
        let fallback = || {
            if at_limit || is_full(ids) {
                self.nearest(ids.into_iter().flatten(), position, None, f64::INFINITY)
            } else {
                None
            }
        };
        if let Some(id) = nearby.or_else(fallback) {
            self.add_points(id, points, LIFE);
            return;
        }
        if at_limit {
            return;
        }
        self.last += 1;
        let id = FIRST_ORB + self.last;
        self.active.insert(
            id,
            Orb {
                points,
                shown_points: points,
                points_changed: false,
                age: 0,
                remaining: LIFE,
                position,
                velocity: [0.0; 3],
                sent: to_wire(position),
                moved: false,
                on_ground: false,
            },
        );
        self.chunks.entry(chunk).or_default().insert(id);
    }

    fn nearby(&self, position: [f64; 3], except: Option<u64>) -> Option<u64> {
        let [left, near] = chunk_of(to_wire(position.map(|axis| axis - MERGE_DISTANCE)));
        let [right, far] = chunk_of(to_wire(position.map(|axis| axis + MERGE_DISTANCE)));
        let ids = (left..=right)
            .flat_map(|x| (near..=far).map(move |z| [x, z]))
            .filter_map(|chunk| self.chunks.get(&chunk))
            .flatten();
        self.nearest(ids, position, except, MERGE_DISTANCE * MERGE_DISTANCE)
    }

    fn nearest<'a>(
        &self,
        ids: impl Iterator<Item = &'a u64>,
        position: [f64; 3],
        except: Option<u64>,
        limit: f64,
    ) -> Option<u64> {
        ids.filter_map(|&id| {
            if Some(id) == except {
                return None;
            }
            let distance = distance_squared(self.active.get(&id)?.position, position);
            (distance <= limit).then_some((id, distance))
        })
        .min_by(|(_, left), (_, right)| left.total_cmp(right))
        .map(|(id, _)| id)
    }

    fn add_points(&mut self, id: u64, points: u32, remaining: u16) {
        if let Some(orb) = self.active.get_mut(&id) {
            orb.points = orb.points.saturating_add(points);
            orb.remaining = orb.remaining.max(remaining);
        }
    }

    fn leave(&mut self, id: u64, chunk: Chunk) {
        if let Some(ids) = self.chunks.get_mut(&chunk) {
            ids.remove(&id);
            if ids.is_empty() {
                self.chunks.remove(&chunk);
            }
        }
    }

    fn merge(&mut self, kept: u64, merged: u64, gone: &mut Vec<u64>) {
        if let Some(orb) = self.active.remove(&merged) {
            self.add_points(kept, orb.points, orb.remaining);
            self.leave(merged, chunk_of(orb.position()));
            gone.push(merged);
        }
    }

    pub(crate) fn tick(&mut self, terrain: Terrain<'_>, targets: &[Target]) -> Vec<u64> {
        let ids: Vec<_> = self.active.keys().copied().collect();
        let mut gone = Vec::new();
        for id in ids {
            let Some(orb) = self.active.get_mut(&id) else {
                continue;
            };
            let before = orb.position;
            let chunk = chunk_of(orb.position());
            orb.age += 1;
            orb.remaining -= 1;
            orb.moved = false;
            let mut collector = None;
            if orb.remaining != 0 && terrain.world.is_loaded(chunk) {
                collector = orb.advance(&terrain, targets);
            }
            if let Some(player) = collector {
                let points = self.collected.entry(player).or_default();
                *points = points.saturating_add(orb.points);
            }
            if collector.is_some()
                || orb.remaining == 0
                || orb.position[1] < f64::from(MIN_Y) - 16.0
            {
                self.active.remove(&id);
                self.leave(id, chunk);
                gone.push(id);
                continue;
            }
            let destination = chunk_of(orb.position());
            let position = orb.position;
            if destination != chunk && !terrain.world.is_loaded(destination) {
                orb.position[0] = before[0];
                orb.position[2] = before[2];
                orb.velocity[0] = 0.0;
                orb.velocity[2] = 0.0;
                orb.update_movement();
                continue;
            }
            orb.update_movement();
            if destination != chunk {
                let ids = self.chunks.get(&destination);
                if is_full(ids)
                    && let Some(other) =
                        self.nearest(ids.into_iter().flatten(), position, None, f64::INFINITY)
                {
                    self.merge(id, other, &mut gone);
                }
                self.leave(id, chunk);
                self.chunks.entry(destination).or_default().insert(id);
            }
            if position != before
                && let Some(other) = self.nearby(position, Some(id))
            {
                self.merge(id.min(other), id.max(other), &mut gone);
            }
        }
        for orb in self.active.values_mut() {
            orb.points_changed = orb.points != orb.shown_points;
            orb.shown_points = orb.points;
        }
        gone    }
}

impl Orb {
    fn value(&self) -> (u32, MetadataValue) {
        let points = i32::try_from(self.points).unwrap_or(i32::MAX);
        (METADATA_EXPERIENCE_VALUE, MetadataValue::Int(points))
    }

    fn body(&self) -> Body {
        Body {
            low: self.position.map(|axis| axis - HALF_SIZE),
            high: self.position.map(|axis| axis + HALF_SIZE),
        }
    }

    fn advance(&mut self, terrain: &Terrain<'_>, targets: &[Target]) -> Option<PlayerId> {
        let body = self.body();
        let target = targets
            .iter()
            .filter_map(|target| {
                let feet = std::array::from_fn(|axis| {
                    if axis == 1 {
                        target.body.low[axis]
                    } else {
                        f64::midpoint(target.body.low[axis], target.body.high[axis])
                    }
                });
                let distance = distance_squared(self.position, feet);
                (distance <= REACH * REACH).then_some((target, distance))
            })
            .min_by(|(_, left), (_, right)| left.total_cmp(right));

        if terrain.submerges(to_wire([self.position[0], body.high[1], self.position[2]])) {
            self.velocity[1] = WATER_RISE;
        } else {
            self.velocity[1] -= GRAVITY;
        }
        if let Some((target, _)) = target {
            if self.age >= PICKUP_DELAY && (0..3).all(|axis| body.overlaps(&target.body, axis)) {
                return Some(target.id);
            }
            let delta: [f64; 3] = std::array::from_fn(|axis| {
                let span = target.body.high[axis] - target.body.low[axis];
                let centre = if axis == 1 { 0.35 } else { 0.5 };
                target.body.low[axis] + span * centre - self.position[axis]
            });
            let distance = distance_squared(delta, [0.0; 3]).sqrt();
            let pull = 0.18 * (1.0 - distance / REACH).max(0.0).powi(2);
            for (velocity, delta) in self.velocity.iter_mut().zip(delta) {
                *velocity += delta * pull / distance.max(0.1);
            }
        }
        let velocity = self.velocity.map(|axis| (axis * 0.85).clamp(-0.6, 0.6));
        let step = if terrain.overlaps(body) {
            terrain
                .way_out(body)
                .unwrap_or_else(|| terrain.clip(body, velocity))
        } else {
            terrain.clip(body, velocity)
        };
        self.on_ground = velocity[1] < 0.0 && step[1] > velocity[1];
        for (axis, step) in step.into_iter().enumerate() {
            self.position[axis] += step;
            self.velocity[axis] = if step.abs() < 0.001 {
                0.0
            } else {
                velocity[axis]
            };
        }
        None
    }

    fn update_movement(&mut self) {
        if self.position() != self.sent {
            self.sent = self.position();
            self.moved = true;
        }
    }
}

impl Moving for Orb {
    fn position(&self) -> [f32; 3] {
        to_wire(self.position)
    }

    fn appearance(&self, id: u64) -> GamePacket {
        let mut metadata = ActorMetadata::default();
        let (key, value) = self.value();
        metadata.0.insert(key, value);
        metadata.set_flag(ACTOR_FLAG_HAS_GRAVITY);
        metadata.set_flag(ACTOR_FLAG_HAS_COLLISION);
        GamePacket::AddActor(Box::new(AddActor {
            runtime_id: id,
            kind: "minecraft:xp_orb".to_owned(),
            position: self.position(),
            velocity: to_wire(self.velocity),
            rotation: [0.0; 3],
            metadata,
        }))
    }

    fn movement(&self, id: u64) -> Option<GamePacket> {
        self.moved.then(|| {
            GamePacket::MoveActorAbsolute(MoveActorAbsolute {
                runtime_id: id,
                flags: if self.on_ground {
                    MOVE_FLAG_ON_GROUND
                } else {
                    0
                },
                position: self.position(),
                rotation: [0.0; 3],
            })
        })
    }
    fn news(&self, id: u64) -> Option<GamePacket> {
        self.points_changed.then(|| {
            GamePacket::SetActorData(SetActorData {
                runtime_id: id,
                metadata: ActorMetadata(BTreeMap::from([self.value()])),
                tick: 0,
            })
        })
    }
}

fn distance_squared(left: [f64; 3], right: [f64; 3]) -> f64 {
    left.into_iter()
        .zip(right)
        .map(|(a, b)| (a - b).powi(2))
        .sum()
}

fn is_full(ids: Option<&BTreeSet<u64>>) -> bool {
    ids.is_some_and(|ids| ids.len() >= MAX_PER_CHUNK)
}
