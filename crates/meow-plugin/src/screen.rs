pub use meow_contract::{BarColour, BarStyle, HudElement, InputLock, ShakeKind};
use meow_contract::{BossBarData, FadeData};

pub(crate) const MAX_HUD_ELEMENTS: usize = 13;
pub(crate) const MAX_INPUT_LOCKS: usize = 11;
const DEFAULT_FADE_TICKS: u32 = 20;

#[derive(Clone, Debug, PartialEq)]
pub struct BossBar(BossBarData);

impl BossBar {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self(BossBarData {
            title: title.into(),
            progress: 1.0,
            colour: BarColour::default(),
            style: BarStyle::default(),
        })
    }

    #[must_use]
    pub fn progress(mut self, progress: impl Into<f64>) -> Self {
        self.0.progress = progress.into() as f32;
        self
    }

    #[must_use]
    pub fn colour(mut self, colour: BarColour) -> Self {
        self.0.colour = colour;
        self
    }

    #[must_use]
    pub fn style(mut self, style: BarStyle) -> Self {
        self.0.style = style;
        self
    }

    pub(crate) fn wire(&self) -> BossBarData {
        self.0.clone()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fade(FadeData);

impl Fade {
    #[must_use]
    pub const fn to(colour: [u8; 3]) -> Self {
        Self(FadeData {
            colour,
            times: [DEFAULT_FADE_TICKS; 3],
        })
    }

    #[must_use]
    pub const fn black() -> Self {
        Self::to([0; 3])
    }

    #[must_use]
    pub const fn times(mut self, darken: u32, stay: u32, clear: u32) -> Self {
        self.0.times = [darken, stay, clear];
        self
    }

    pub(crate) const fn wire(self) -> FadeData {
        self.0
    }
}
