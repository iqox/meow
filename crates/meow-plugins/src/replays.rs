use std::sync::Arc;

use meow_player::{Control, Level, MAX_REPLAY_BYTES, MAX_REPLAY_SPEED, MAX_REPLAY_TICKS, Zone};

use crate::check::{Ledger, is_valid_block_pos};
use crate::shelf::Shelf;

const MAX_PLUGIN_RECORDINGS: usize = 4;
const MAX_PLUGIN_REPLAYS: usize = 4;
const MAX_PLUGIN_PLAYBACKS: usize = 4;
const REPLAY_COST_IN_BLOCKS: u64 = 16_384;

pub(crate) fn start_recording(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    from: [i32; 3],
    to: [i32; 3],
    ticks: u32,
) -> Option<u64> {
    if !is_valid_block_pos(from)
        || !is_valid_block_pos(to)
        || !(1..=MAX_REPLAY_TICKS).contains(&ticks)
        || ledger.traces.recordings.len() >= MAX_PLUGIN_RECORDINGS
    {
        return None;
    }
    ledger.blocks_left = ledger.blocks_left.checked_sub(REPLAY_COST_IN_BLOCKS)?;
    let zone = Zone::between(from, to);
    let recording = level
        .start_recording(zone, u64::from(ticks), MAX_REPLAY_BYTES)
        .ok()?;
    let handle = ledger.next_handle();
    ledger.traces.recordings.insert(handle, recording);
    Some(handle)
}

pub(crate) fn stop_recording(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    handle: u64,
) -> Option<u64> {
    let recording = ledger.traces.recordings.remove(&handle)?;
    let replay = level.stop_recording(recording)?;
    if ledger.traces.replays.len() >= MAX_PLUGIN_REPLAYS {
        return None;
    }
    let next = ledger.next_handle();
    ledger.traces.replays.insert(next, Arc::new(replay));
    Some(next)
}

pub(crate) fn play_replay(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    handle: u64,
) -> Option<u64> {
    let replay = ledger.traces.replays.get(&handle).map(Arc::clone)?;
    ledger
        .traces
        .playbacks
        .retain(|_, playback| level.replay_tick(*playback).is_some());
    if ledger.traces.playbacks.len() >= MAX_PLUGIN_PLAYBACKS {
        return None;
    }
    ledger.blocks_left = ledger.blocks_left.checked_sub(REPLAY_COST_IN_BLOCKS)?;
    let playback = level.play_replay(replay).ok()?;
    let next = ledger.next_handle();
    ledger.traces.playbacks.insert(next, playback);
    Some(next)
}

pub(crate) fn forget_replay(ledger: &mut Ledger, handle: u64) {
    ledger.traces.replays.remove(&handle);
}

pub(crate) fn set_speed(level: &mut Control<'_, Shelf>, ledger: &Ledger, handle: u64, speed: f32) {
    if !speed.is_finite() || !(0.0..=MAX_REPLAY_SPEED).contains(&speed) {
        return;
    }
    if let Some(&playback) = ledger.traces.playbacks.get(&handle) {
        level.set_replay_speed(playback, speed);
    }
}

pub(crate) fn jump(level: &mut Control<'_, Shelf>, ledger: &Ledger, handle: u64, tick: u32) {
    if let Some(&playback) = ledger.traces.playbacks.get(&handle) {
        level.jump_replay(playback, tick);
    }
}

pub(crate) fn stop_playback(level: &mut Control<'_, Shelf>, ledger: &mut Ledger, handle: u64) {
    if let Some(playback) = ledger.traces.playbacks.remove(&handle) {
        level.stop_replay(playback);
    }
}

pub(crate) fn tick(level: &Level, ledger: &mut Ledger, handle: u64) -> Option<u32> {
    let &playback = ledger.traces.playbacks.get(&handle)?;
    let tick = level.replay_tick(playback);
    if tick.is_none() {
        ledger.traces.playbacks.remove(&handle);
    }
    tick
}
