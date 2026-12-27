use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use xo_player::{
    BASE_WALK_SPEED, Control, PlaybackId, PlayerId, RecordingId, Replay, Structure, Zone,
};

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
    pub(crate) scenes: BTreeSet<PlayerId>,
    pub(crate) locked_input: BTreeSet<PlayerId>,
    pub(crate) recordings: BTreeMap<u64, RecordingId>,
    pub(crate) replays: BTreeMap<u64, Arc<Replay>>,
    pub(crate) playbacks: BTreeMap<u64, PlaybackId>,
    pub(crate) maps: BTreeSet<String>,
    pub(crate) buildings: BTreeMap<u64, Arc<Structure>>,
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
        for id in traces.scenes {
            if let Some(mut player) = level.player(id) {
                player.release_camera();
            }
        }
        for id in traces.locked_input {
            if let Some(mut player) = level.player(id) {
                player.unlock_input();
            }
        }
        for recording in traces.recordings.into_values() {
            let _ = level.stop_recording(recording);
        }
        for playback in traces.playbacks.into_values() {
            level.stop_replay(playback);
        }
        for map in traces.maps {
            level.erase_map(&map);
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
        self.scenes.append(&mut other.scenes);
        self.locked_input.append(&mut other.locked_input);
        self.recordings.append(&mut other.recordings);
        self.replays.append(&mut other.replays);
        self.playbacks.append(&mut other.playbacks);
        self.maps.append(&mut other.maps);
        self.buildings.append(&mut other.buildings);
    }

    pub(crate) fn forget(&mut self, player: PlayerId) {
        for players in [
            &mut self.bots,
            &mut self.frozen,
            &mut self.slowed,
            &mut self.boss_bars,
            &mut self.hidden_hud,
            &mut self.scenes,
            &mut self.locked_input,
        ] {
            players.remove(&player);
        }
        self.hidden_players
            .retain(|&(viewer, target)| viewer != player && target != player);
    }
}
