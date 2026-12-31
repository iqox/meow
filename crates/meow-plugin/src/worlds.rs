use meow_contract::{Order, Question, Reply};

use crate::wire::{ask, order};

#[must_use]
pub fn open_copy(template: impl Into<String>) -> Option<String> {
    match ask(Question::OpenCopy(template.into())) {
        Reply::Text(name) => Some(name),
        _ => None,
    }
}

pub fn close_copy(name: impl Into<String>) {
    order(Order::CloseCopy(name.into()));
}

#[must_use]
pub fn is_copy() -> bool {
    matches!(ask(Question::IsCopy), Reply::Bool(true))
}

pub fn tell_world(world: impl Into<String>, message: impl Into<String>) {
    order(Order::TellWorld(world.into(), message.into()));
}
