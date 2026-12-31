use meow_contract::{SceneData, SceneStep, ViewAim, ViewData};

use crate::player::Player;
use crate::screen::{Fade, ShakeKind};
use crate::world::Position;

const MAX_TRAVEL_VIEWS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View(ViewData);

impl View {
    #[must_use]
    pub fn at(position: impl Into<Position>) -> Self {
        let Position { x, y, z } = position.into();
        Self(ViewData {
            position: [x, y, z],
            aim: ViewAim::Turned {
                pitch: 0.0,
                yaw: 0.0,
            },
        })
    }

    #[must_use]
    pub fn looking_at(mut self, target: impl Into<Position>) -> Self {
        let Position { x, y, z } = target.into();
        self.0.aim = ViewAim::LookingAt([x, y, z]);
        self
    }

    #[must_use]
    pub fn turned(mut self, pitch: impl Into<f64>, yaw: impl Into<f64>) -> Self {
        self.0.aim = ViewAim::Turned {
            pitch: pitch.into() as f32,
            yaw: yaw.into() as f32,
        };
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene(SceneData);

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene {
    #[must_use]
    pub const fn new() -> Self {
        Self(SceneData {
            steps: Vec::new(),
            is_locked: true,
        })
    }

    #[must_use]
    pub fn unlocked(mut self) -> Self {
        self.0.is_locked = false;
        self
    }

    #[must_use]
    pub fn cut(mut self, view: View) -> Self {
        self.0.steps.push(SceneStep::Cut(view.0));
        self
    }

    #[must_use]
    pub fn glide(mut self, view: View, ticks: u32) -> Self {
        self.0.steps.push(SceneStep::Glide(view.0, ticks));
        self
    }

    #[must_use]
    pub fn travel(mut self, views: impl IntoIterator<Item = View>, ticks: u32) -> Self {
        let views = views
            .into_iter()
            .take(MAX_TRAVEL_VIEWS + 1)
            .map(|view| view.0)
            .collect();
        self.0.steps.push(SceneStep::Travel(views, ticks));
        self
    }

    #[must_use]
    pub fn follow(mut self, player: Player, offset: [f32; 3]) -> Self {
        self.0.steps.push(SceneStep::Follow(player.0, offset));
        self
    }

    #[must_use]
    pub fn watch(mut self, player: Player) -> Self {
        self.0.steps.push(SceneStep::Watch(player.0));
        self
    }

    #[must_use]
    pub fn wait(mut self, ticks: u32) -> Self {
        self.0.steps.push(SceneStep::Wait(ticks));
        self
    }

    #[must_use]
    pub fn fade(mut self, fade: Fade) -> Self {
        self.0.steps.push(SceneStep::Fade(fade.wire()));
        self
    }

    #[must_use]
    pub fn zoom(mut self, degrees: impl Into<f64>, ticks: u32) -> Self {
        self.0
            .steps
            .push(SceneStep::Zoom(degrees.into() as f32, ticks));
        self
    }

    #[must_use]
    pub fn shake(mut self, kind: ShakeKind, strength: impl Into<f64>, ticks: u32) -> Self {
        self.0
            .steps
            .push(SceneStep::Shake(kind, strength.into() as f32, ticks));
        self
    }

    #[must_use]
    pub fn stay(mut self) -> Self {
        self.0.steps.push(SceneStep::Stay);
        self
    }

    pub(crate) fn wire(self) -> SceneData {
        self.0
    }
}
