use meow_contract::{BurstData, FireworkData, Order};
pub use meow_contract::{BurstShape, Dye};

use crate::wire::order;
use crate::world::Position;

const USUAL_FLIGHT: u32 = 30;
const MAX_BURSTS: usize = 7;
const MAX_COLOURS: usize = 8;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Burst(BurstData);

impl Burst {
    #[must_use]
    pub fn new(shape: BurstShape, colours: &[Dye]) -> Self {
        Self(BurstData {
            shape,
            colours: colours.iter().copied().take(MAX_COLOURS + 1).collect(),
            fades: Vec::new(),
            twinkles: false,
            has_trail: false,
        })
    }

    #[must_use]
    pub fn fading_to(mut self, colours: &[Dye]) -> Self {
        self.0.fades = colours.iter().copied().take(MAX_COLOURS + 1).collect();
        self
    }

    #[must_use]
    pub fn twinkling(mut self) -> Self {
        self.0.twinkles = true;
        self
    }

    #[must_use]
    pub fn with_trail(mut self) -> Self {
        self.0.has_trail = true;
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Firework {
    bursts: Vec<BurstData>,
    flight: u32,
}

impl Default for Firework {
    fn default() -> Self {
        Self {
            bursts: Vec::new(),
            flight: USUAL_FLIGHT,
        }
    }
}

impl Firework {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn flying_for(mut self, ticks: u32) -> Self {
        self.flight = ticks;
        self
    }

    #[must_use]
    pub fn burst(mut self, burst: Burst) -> Self {
        if self.bursts.len() <= MAX_BURSTS {
            self.bursts.push(burst.0);
        }
        self
    }

    pub fn launch(self, position: impl Into<Position>) {
        let Position { x, y, z } = position.into();
        order(Order::LaunchFirework(FireworkData {
            bursts: self.bursts,
            flight: self.flight,
            position: [x, y, z],
        }));
    }
}
