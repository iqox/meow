use std::collections::{BTreeMap, BTreeSet};

use meow_protocol::{Enchantment, GameMode, GamePacket, RemoveActor};

use super::attack::reach_of;
use super::{Level, LevelEvent, PlayerId};
use crate::combat::{Cause, Harm, MOB_ATTACK};
use crate::dropped_item::{Terrain, to_wire};
use crate::hit::push_from;
use crate::interaction::{is_other_half, opened_like, used_block};
use crate::mob::{Act, MAX_SEEN, NearbyPlayer};
use crate::projectile::Projectile;
use crate::stored_item::item_named;

impl Level {
    pub const fn enable_mobs(&mut self, enabled: bool) {
        self.mobs.enable(enabled);
    }

    pub const fn enable_mob_ai(&mut self, enabled: bool) {
        self.mobs.cadence.enabled = enabled;
    }

    pub fn spawn_mob(&mut self, kind: &str, position: [f32; 3]) -> Option<u64> {
        self.mobs.spawn(&self.world, kind, position)
    }

    #[must_use]
    pub fn mob_count(&self) -> usize {
        self.mobs.all.len()
    }

    #[must_use]
    pub fn mob_health(&self, id: u64) -> Option<f32> {
        Some(self.mobs.all.get(&id)?.health)
    }

    pub(super) fn attack_mob(
        &mut self,
        id: PlayerId,
        target: u64,
        out: &mut Vec<(PlayerId, LevelEvent)>,
    ) {
        let combat = self.combat.unwrap_or_default();
        let (Some(attacker), Some(mob)) = (self.player(id), self.mobs.all.get(&target)) else {
            return;
        };
        let body = mob.body();
        let distance: f64 = attacker
            .eye()
            .into_iter()
            .map(f64::from)
            .enumerate()
            .map(|(axis, eye)| (eye - eye.clamp(body.low[axis], body.high[axis])).powi(2))
            .sum();
        if distance > f64::from(reach_of(attacker, combat)).powi(2) {
            return;
        }
        let strike = attacker.strike();
        let push = push_from(
            attacker,
            mob.position(),
            mob.resistance(),
            combat.push,
            strike.knockback_level,
        );
        let (fire, looting) = attacker.inventory().held().map_or((0, 0), |item| {
            (
                u16::from(item.enchantment_level(Enchantment::FireAspect)) * 80,
                item.enchantment_level(Enchantment::Looting),
            )
        });
        if self.mobs.strike(
            target,
            strike.power(),
            push,
            fire,
            Some((id, looting)),
            self.ticks,
        ) {
            self.wear_weapon(id, out);
        }
    }

    pub(super) fn tick_mobs(
        &mut self,
        relocated: &BTreeSet<PlayerId>,
        views: &mut BTreeMap<PlayerId, Vec<GamePacket>>,
        out: &mut Vec<(PlayerId, LevelEvent)>,
    ) {
        self.plan_creatures(out);
        self.mobs.tick(
            Terrain {
                world: &self.world,
                blocks: &self.catalog.blocks,
                collision: &self.catalog.collision,
            },
            self.ticks,
            self.combat.unwrap_or_default(),
        );
        for reward in std::mem::take(&mut self.mobs.rewards) {
            let experience = reward.experience(|| self.dropped.next_roll());
            if experience != 0 {
                self.orbs.drop(reward.position, experience);
            }
            for (name, count) in reward.drops(|| self.dropped.next_roll()) {
                if let Some(mut stack) = item_named(&format!("minecraft:{name}"), &self.catalog) {
                    stack.count = count;
                    self.dropped
                        .drop_at(&self.world, reward.position, [0.0, 0.2, 0.0], stack, 10);
                }
            }
        }
        let compact = self.mobs.cadence.enabled;
        let motion_turn = self.ticks.is_multiple_of(2);
        if motion_turn || !compact {
            self.mobs.changed.append(&mut self.mobs.deferred_motion);
        }
        if self.mobs.all.is_empty() && !self.mobs.view_changed {
            return;
        }
        if !self.mobs.view_changed && self.mobs.changed.is_empty() && relocated.is_empty() {
            return;
        }
        let mut updates: Vec<_> = self
            .mobs
            .changed
            .iter()
            .filter_map(|&id| {
                self.mobs
                    .all
                    .get(&id)
                    .map(|mob| (id, mob, mob.pose(compact), false))
            })
            .collect();
        for (&id, member) in &mut self.members {
            let Some(session) = member.session() else {
                continue;
            };
            let viewer = session.position();
            let wanted = (self.mobs.view_changed || relocated.contains(&id)).then(|| {
                session
                    .chunks()
                    .sent()
                    .flat_map(|chunk| self.mobs.at(chunk))
                    .take(MAX_SEEN)
                    .collect::<BTreeSet<_>>()
            });
            let mut packets = Vec::new();
            let mut added = BTreeSet::new();
            if let Some(wanted) = wanted {
                member.visible_mobs.retain(|&old, _| {
                    if wanted.contains(&old) {
                        return true;
                    }
                    packets.push(GamePacket::RemoveActor(RemoveActor {
                        unique_id: old.cast_signed(),
                    }));
                    false
                });
                for new in wanted {
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        member.visible_mobs.entry(new)
                        && let Some(mob) = self.mobs.all.get(&new)
                    {
                        packets.push(mob.appearance(new, compact));
                        entry.insert(mob.pose(false));
                        added.insert(new);
                    }
                }
            }
            let mut updates = updates.iter_mut().peekable();
            for (&actor, previous) in &mut member.visible_mobs {
                while updates.next_if(|(id, ..)| *id < actor).is_some() {}
                let Some((_, mob, pose, deferred)) = updates.next_if(|(id, ..)| *id == actor)
                else {
                    continue;
                };
                let was_visible = !added.contains(&actor);
                if was_visible {
                    if compact {
                        let far = pose.far_from(viewer);
                        if far && !motion_turn {
                            *deferred |= *pose != *previous;
                        } else if let Some(movement) =
                            pose.update(actor, *previous, 1 + u64::from(far))
                        {
                            packets.push(movement);
                            *previous = *pose;
                        }
                    } else if let Some(movement) = mob.movement(actor) {
                        packets.push(movement);
                        *previous = *pose;
                    }
                }
                packets.extend(mob.events(actor, was_visible));
            }
            if !packets.is_empty() {
                views
                    .entry(id)
                    .and_modify(|pending| pending.append(&mut packets))
                    .or_insert(packets);
            }
        }
        self.mobs.deferred_motion.extend(
            updates
                .into_iter()
                .filter_map(|(id, _, _, deferred)| deferred.then_some(id)),
        );
        self.mobs.clear_updates();
    }
}

impl Level {
    fn plan_creatures(&mut self, out: &mut Vec<(PlayerId, LevelEvent)>) {
        if !self.mobs.cadence.due(self.ticks) {
            return;
        }
        let items = &self.catalog.items;
        let players: Vec<_> = self
            .members
            .iter()
            .filter_map(|(&id, member)| {
                let player = member.session()?;
                let mode = player.game_mode();
                if !player.is_alive() || mode == GameMode::Spectator || Self::is_puppet(id) {
                    return None;
                }
                Some(NearbyPlayer {
                    id,
                    eye: player.eye().map(f64::from),
                    feet: player.position().map(f64::from),
                    held: player
                        .inventory()
                        .held()
                        .and_then(|held| {
                            items
                                .iter()
                                .find(|item| i32::from(item.runtime_id) == held.network_id)
                        })
                        .map(|item| item.name.as_str())
                        .and_then(|item| item.strip_prefix("minecraft:")),
                    target: matches!(mode, GameMode::Survival | GameMode::Adventure),
                    visible: &member.visible_mobs,
                })
            })
            .take(64)
            .collect();
        let terrain = Terrain {
            world: &self.world,
            blocks: &self.catalog.blocks,
            collision: &self.catalog.collision,
        };
        for action in self.mobs.plan(
            terrain,
            &players,
            self.ticks,
            self.time().rem_euclid(24_000) < 12_000,
        ) {
            match action {
                Act::Hit(id, away) => self.creature_damage(id, away, false, out),
                Act::OpenDoor(at) => self.open_creature_door(at, out),
                Act::Shoot(id, origin, delta) => {
                    let flight = (delta[0].hypot(delta[2]) / 1.45).ceil().max(1.0);
                    let speed = [
                        delta[0] / flight,
                        delta[1] / flight + 0.025 * (flight + 1.0),
                        delta[2] / flight,
                    ];
                    self.projectiles.launch(
                        Projectile::mob_arrow(),
                        Some(id),
                        to_wire(origin),
                        to_wire(speed),
                    );
                }
            }
        }
    }

    fn open_creature_door(&mut self, at: [i32; 3], out: &mut Vec<(PlayerId, LevelEvent)>) {
        let palette = &self.catalog.blocks;
        let Some(current) = self.world.block(at) else {
            return;
        };
        let Some(used) = used_block(palette, current, 0.0)
            .filter(|used| used.sound == meow_protocol::SOUND_DOOR_OPEN)
        else {
            return;
        };
        let [x, y, z] = at;
        let Some((other, block)) = [([x, y + 1, z], true), ([x, y - 1, z], false)]
            .into_iter()
            .find_map(|(other, above)| {
                let half = self.world.block(other)?;
                is_other_half(palette, current, half, above)
                    .then(|| opened_like(palette, half, used.block).map(|block| (other, block)))
                    .flatten()
            })
        else {
            return;
        };
        if self.set_blocks(&[(at, used.block), (other, block)]).is_ok() {
            self.sound_at(used.sound, to_wire(at.map(f64::from)), out);
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    pub(super) fn creature_damage(
        &mut self,
        id: PlayerId,
        [x, z]: [f64; 2],
        arrow: bool,
        out: &mut Vec<(PlayerId, LevelEvent)>,
    ) {
        let Some(combat) = self.combat else { return };
        let Some(player) = self.player(id) else {
            return;
        };
        let push_factor = 1.0 - player.knockback_resistance();
        let distance = x.hypot(z);
        let velocity = (distance > 0.0).then(|| {
            [
                (x / distance) as f32 * combat.push[0] * push_factor,
                combat.push[1] * push_factor,
                (z / distance) as f32 * combat.push[0] * push_factor,
            ]
        });
        let base = if arrow { 2.0 } else { 3.0 };
        let harm = Harm::Suffered {
            base,
            power: base,
            cause: if arrow {
                Cause::Projectile(None)
            } else {
                MOB_ATTACK
            },
            weapon: None,
            is_critical: false,
            push: velocity,
        };
        if self.harm(id, harm, out).is_some() {
            self.wear_armour(id, base, out);
        }
    }
}
