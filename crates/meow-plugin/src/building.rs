use meow_contract::{Order, Question, Reply};

use crate::wire::{ask, order};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Building {
    id: u64,
    quarters: u8,
    mirrored: bool,
}

impl Building {
    #[must_use]
    pub fn copy(from: [i32; 3], to: [i32; 3]) -> Option<Self> {
        match ask(Question::CopyBuilding(from, to)) {
            Reply::Building(id) => Some(Self {
                id,
                quarters: 0,
                mirrored: false,
            }),
            _ => None,
        }
    }

    #[must_use]
    pub const fn turned(self, quarters: u8) -> Self {
        Self {
            quarters: (self.quarters + (quarters % 4)) % 4,
            ..self
        }
    }

    #[must_use]
    pub const fn mirrored(self) -> Self {
        Self {
            quarters: (4 - self.quarters) % 4,
            mirrored: !self.mirrored,
            ..self
        }
    }

    pub fn paste(self, position: [i32; 3]) {
        order(Order::PasteBuilding {
            id: self.id,
            position,
            quarters: self.quarters,
            mirrored: self.mirrored,
        });
    }

    pub fn forget(self) {
        order(Order::ForgetBuilding(self.id));
    }
}
