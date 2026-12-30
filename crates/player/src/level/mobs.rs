use std::collections::{BTreeMap, BTreeSet};

use xo_protocol::{Enchantment, GamePacket, RemoveActor};

use super::attack::reach_of;
use super::{Level, LevelEvent, Moving, PlayerId};
use crate::dropped_item::Terrain;
use crate::hit::push_from;
use crate::mob::MAX_SEEN;
use crate::stored_item::item_named;

impl Level {
    pub const fn enable_mobs(&mut self, enabled: bool) {
        self.mobs.enable(enabled);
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
            Some(looting),
            self.ticks,
        ) {
            self.wear_weapon(id, out);
        }
    }

    pub(super) fn tick_mobs(
        &mut self,
        relocated: &BTreeSet<PlayerId>,
        views: &mut BTreeMap<PlayerId, Vec<GamePacket>>,
    ) {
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
        if self.mobs.all.is_empty() && !self.mobs.view_changed {
            return;
        }
        if !self.mobs.view_changed && self.mobs.changed.is_empty() && relocated.is_empty() {
            return;
        }
        for (&id, member) in &mut self.members {
            let Some(session) = member.session() else {
                continue;
            };
            let mut packets = Vec::new();
            let wanted = (self.mobs.view_changed || relocated.contains(&id)).then(|| {
                let wanted: BTreeSet<_> = session
                    .chunks()
                    .sent()
                    .flat_map(|chunk| self.mobs.at(chunk))
                    .take(MAX_SEEN)
                    .collect();
                for &old in member.visible_mobs.difference(&wanted) {
                    packets.push(GamePacket::RemoveActor(RemoveActor {
                        unique_id: i64::try_from(old).unwrap_or_default(),
                    }));
                }
                for &new in wanted.difference(&member.visible_mobs) {
                    if let Some(mob) = self.mobs.all.get(&new) {
                        packets.push(mob.appearance(new));
                    }
                }
                wanted
            });
            let visible = wanted.as_ref().unwrap_or(&member.visible_mobs);
            for actor in self.mobs.changed.intersection(visible) {
                if let Some(mob) = self.mobs.all.get(actor) {
                    packets.extend(mob.events(*actor, member.visible_mobs.contains(actor)));
                }
            }
            if let Some(wanted) = wanted {
                member.visible_mobs = wanted;
            }
            if !packets.is_empty() {
                views.entry(id).or_default().extend(packets);
            }
        }
        self.mobs.clear_updates();
    }
}
