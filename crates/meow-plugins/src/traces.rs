use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use meow_player::{
    BASE_WALK_SPEED, BossBar, Combat, Control, PlaySession, PlaybackId, PlayerId, RecordingId,
    Replay, Sidebar, Structure, Zone,
};

use crate::shelf::Shelf;

#[derive(Default)]
pub(crate) struct Traces {
    pub(crate) bots: BTreeSet<PlayerId>,
    pub(crate) displays: BTreeSet<u64>,
    pub(crate) frozen: BTreeSet<PlayerId>,
    pub(crate) walk_speeds: BTreeMap<PlayerId, f32>,
    pub(crate) boss_bars: BTreeMap<PlayerId, BossBar>,
    pub(crate) sidebars: BTreeMap<PlayerId, Sidebar>,
    pub(crate) name_tags: BTreeMap<PlayerId, String>,
    pub(crate) list_names: BTreeMap<PlayerId, String>,
    pub(crate) texts_below: BTreeMap<PlayerId, String>,
    pub(crate) health_label: Option<String>,
    pub(crate) list_title: Option<String>,
    pub(crate) combat: Option<Combat>,
    pub(crate) hidden_hud: BTreeSet<PlayerId>,
    pub(crate) hidden_players: BTreeSet<(PlayerId, PlayerId)>,
    pub(crate) kept_zones: Vec<Zone>,
    pub(crate) scenes: BTreeMap<PlayerId, u64>,
    pub(crate) chests: BTreeMap<PlayerId, u32>,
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
        for (id, speed) in traces.walk_speeds {
            if let Some(mut player) = level.player(id)
                && let Some(present) = player.session().map(PlaySession::walk_speed)
                && present.to_bits() == speed.to_bits()
            {
                player.set_walk_speed(BASE_WALK_SPEED);
            }
        }
        for (id, bar) in traces.boss_bars {
            if let Some(mut player) = level.player(id)
                && player.session().and_then(PlaySession::boss_bar) == Some(&bar)
            {
                player.hide_boss_bar();
            }
        }
        for (id, sidebar) in traces.sidebars {
            if let Some(mut player) = level.player(id)
                && player.session().and_then(PlaySession::sidebar) == Some(&sidebar)
            {
                player.hide_sidebar();
            }
        }
        for (id, tag) in traces.name_tags {
            if let Some(mut player) = level.player(id)
                && player.name_tag() == Some(tag.as_str())
            {
                player.clear_name_tag();
            }
        }
        for (id, name) in traces.list_names {
            if let Some(mut player) = level.player(id)
                && player.list_name() == Some(name.as_str())
            {
                player.clear_list_name();
            }
        }
        for (id, text) in traces.texts_below {
            if let Some(mut player) = level.player(id)
                && player.text_below_name() == Some(text.as_str())
            {
                player.set_text_below_name("");
            }
        }
        if traces.health_label.is_some() && level.health_label() == traces.health_label.as_deref() {
            level.hide_health_below_names();
        }
        if traces.list_title.is_some() && level.list_title() == traces.list_title.as_deref() {
            level.hide_scores_in_list();
        }
        if traces.combat.is_some() && level.combat() == traces.combat {
            level.set_combat(None);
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
        for (id, number) in traces.scenes {
            if let Some(mut player) = level.player(id)
                && player.scene() == Some(number)
            {
                player.release_camera();
            }
        }
        for (id, chest) in traces.chests {
            if level.chest_shown(id) == Some(chest) {
                level.close_chest(id);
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
        self.walk_speeds.append(&mut other.walk_speeds);
        self.boss_bars.append(&mut other.boss_bars);
        self.sidebars.append(&mut other.sidebars);
        self.name_tags.append(&mut other.name_tags);
        self.list_names.append(&mut other.list_names);
        self.texts_below.append(&mut other.texts_below);
        self.health_label = other.health_label.take().or(self.health_label.take());
        self.list_title = other.list_title.take().or(self.list_title.take());
        self.combat = other.combat.take().or(self.combat);
        self.hidden_hud.append(&mut other.hidden_hud);
        self.hidden_players.append(&mut other.hidden_players);
        self.kept_zones.append(&mut other.kept_zones);
        self.scenes.append(&mut other.scenes);
        self.chests.append(&mut other.chests);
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
            &mut self.hidden_hud,
            &mut self.locked_input,
        ] {
            players.remove(&player);
        }
        self.walk_speeds.remove(&player);
        self.boss_bars.remove(&player);
        self.sidebars.remove(&player);
        self.name_tags.remove(&player);
        self.list_names.remove(&player);
        self.texts_below.remove(&player);
        self.scenes.remove(&player);
        self.chests.remove(&player);
        self.hidden_players
            .retain(|&(viewer, target)| viewer != player && target != player);
    }
}
