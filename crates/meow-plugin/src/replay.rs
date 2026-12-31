use meow_contract::{Order, Question, Reply};

use crate::wire::{ask, order};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Recording(pub(crate) u64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Replay(pub(crate) u64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Playback(pub(crate) u64);

impl Recording {
    #[must_use]
    pub fn start(from: [i32; 3], to: [i32; 3], ticks: u32) -> Option<Self> {
        match ask(Question::StartRecording(from, to, ticks)) {
            Reply::Recording(id) => Some(Self(id)),
            _ => None,
        }
    }

    #[must_use]
    pub fn stop(self) -> Option<Replay> {
        match ask(Question::StopRecording(self.0)) {
            Reply::Replay(id) => Some(Replay(id)),
            _ => None,
        }
    }
}

impl Replay {
    #[must_use]
    pub fn play(self) -> Option<Playback> {
        match ask(Question::PlayReplay(self.0)) {
            Reply::Playback(id) => Some(Playback(id)),
            _ => None,
        }
    }

    pub fn forget(self) {
        order(Order::ForgetReplay(self.0));
    }
}

impl Playback {
    pub fn set_speed(self, speed: impl Into<f64>) {
        order(Order::SetReplaySpeed(self.0, speed.into() as f32));
    }

    pub fn jump(self, tick: u32) {
        order(Order::JumpReplay(self.0, tick));
    }

    pub fn stop(self) {
        order(Order::StopReplay(self.0));
    }

    #[must_use]
    pub fn tick(self) -> Option<u32> {
        match ask(Question::ReplayTick(self.0)) {
            Reply::Tick(tick) => Some(tick),
            _ => None,
        }
    }
}
