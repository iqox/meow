use xo_contract::{DisplayData, DisplayKind, Order, Question, Reply};

use crate::item::Item;
use crate::player::Player;
use crate::wire::{ask, order};
use crate::world::{Block, Position};

#[derive(Clone, Debug, PartialEq)]
pub struct Display(DisplayData);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Shown(pub(crate) u64);

impl Display {
    fn new(kind: DisplayKind) -> Self {
        Self(DisplayData {
            kind,
            position: [0.0; 3],
            scale: 1.0,
            only_for: None,
        })
    }

    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::new(DisplayKind::Text(text.into()))
    }

    #[must_use]
    pub fn item(item: impl Into<Item>) -> Self {
        Self::new(DisplayKind::Item(item.into().0))
    }

    #[must_use]
    pub fn block(block: impl Into<Block>) -> Self {
        let block = block.into().0;
        Self::new(DisplayKind::Block {
            name: block.name,
            properties: block.properties,
        })
    }

    #[must_use]
    pub fn at(mut self, position: impl Into<Position>) -> Self {
        let Position { x, y, z } = position.into();
        self.0.position = [x, y, z];
        self
    }

    #[must_use]
    pub fn scale(mut self, scale: impl Into<f64>) -> Self {
        self.0.scale = scale.into() as f32;
        self
    }

    #[must_use]
    pub fn only_for(mut self, player: Player) -> Self {
        self.0.only_for = Some(player.0);
        self
    }

    pub fn show(self) -> Option<Shown> {
        match ask(Question::ShowDisplay(self.0)) {
            Reply::Display(id) => Some(Shown(id)),
            _ => None,
        }
    }
}

impl Shown {
    pub fn set_text(self, text: impl Into<String>) {
        order(Order::SetDisplayText(self.0, text.into()));
    }

    pub fn move_to(self, position: impl Into<Position>) {
        let Position { x, y, z } = position.into();
        order(Order::MoveDisplay(self.0, [x, y, z]));
    }

    pub fn remove(self) {
        order(Order::RemoveDisplay(self.0));
    }
}
