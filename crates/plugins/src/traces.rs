use std::collections::BTreeSet;

use xo_player::{BASE_WALK_SPEED, Control, PlayerId, Zone};

use crate::shelf::Shelf;

#[derive(Default)]
pub(crate) struct Traces {
    pub(crate) bots: BTreeSet<PlayerId>,
    pub(crate) displays: BTreeSet<u64>,
    pub(crate) frozen: BTreeSet<PlayerId>,
    pub(crate) slowed: BTreeSet<PlayerId>,
    pub(crate) boss_bars: BTreeSet<PlayerId>,
    pub(crate) hidden_hud: BTreeSet<PlayerId>,
    pub(crate) hidden_players: BTreeSet<(PlayerId, PlayerId)>,
    pub(crate) kept_zones: Vec<Zone>,
}

impl Traces {
    pub(crate) fn erase(&mut self, level: &mut Control<'_, Shelf>) {
        let traces = std::mem::take(self);
        for id in traces.bots {
            level.remove_puppet(id);
        }
        for id in traces.displays {
            level.remove_display(id);
        }
        for id in traces.frozen {
            if let Some(mut player) = level.player(id) {
                player.unfreeze();
            }
        }
        for id in traces.slowed {
            if let Some(mut player) = level.player(id) {
                player.set_walk_speed(BASE_WALK_SPEED);
            }
        }
        for id in traces.boss_bars {
            if let Some(mut player) = level.player(id) {
                player.hide_boss_bar();
            }
        }
        for id in traces.hidden_hud {
            if let Some(mut player) = level.player(id) {
                player.show_hud();
            }
        }
        for (viewer, target) in traces.hidden_players {
            if let Some(mut player) = level.player(viewer) {
                player.show_player(target);
            }
        }
        for zone in traces.kept_zones {
            level.release(zone);
        }
    }

    pub(crate) fn take_from(&mut self, other: &mut Self) {
        self.bots.append(&mut other.bots);
        self.displays.append(&mut other.displays);
        self.frozen.append(&mut other.frozen);
        self.slowed.append(&mut other.slowed);
        self.boss_bars.append(&mut other.boss_bars);
        self.hidden_hud.append(&mut other.hidden_hud);
        self.hidden_players.append(&mut other.hidden_players);
        self.kept_zones.append(&mut other.kept_zones);
    }

    pub(crate) fn forget(&mut self, player: PlayerId) {
        for players in [
            &mut self.bots,
            &mut self.frozen,
            &mut self.slowed,
            &mut self.boss_bars,
            &mut self.hidden_hud,
        ] {
            players.remove(&player);
        }
        self.hidden_players
            .retain(|&(viewer, target)| viewer != player && target != player);
    }
}
