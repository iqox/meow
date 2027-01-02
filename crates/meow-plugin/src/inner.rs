use std::vec::IntoIter;

use meow_contract::{
    BlockAt, Blueprint, Happening, Mode, Parameter, PlayerNumber, Question, Reply, Verdict,
};
pub use meow_contract::{Event, Kind, Value};

use crate::display::Shown;
pub use crate::item::SlotItem;
use crate::menu;
pub use crate::options::{
    OptionDefault, OptionKind, describe_options, option_default, option_entry, read_options,
    take_option,
};
use crate::player::Player;
use crate::saved;
use crate::show::GameMode;
pub use crate::state::with_state;
use crate::timer;
use crate::wire::{ask, decide, happening};
use crate::world::{Answer, Block, Position};

#[must_use]
pub fn cause() -> String {
    match ask(Question::Cause) {
        Reply::Text(cause) => cause,
        _ => "other".to_owned(),
    }
}

pub trait Known<T> {
    fn know(self) -> T;
}

impl Known<Player> for PlayerNumber {
    fn know(self) -> Player {
        Player(self)
    }
}

impl Known<Shown> for u64 {
    fn know(self) -> Shown {
        Shown(self)
    }
}

impl Known<Block> for BlockAt {
    fn know(self) -> Block {
        Block(self)
    }
}

impl Known<GameMode> for Mode {
    fn know(self) -> GameMode {
        self.into()
    }
}

impl Known<Self> for String {
    fn know(self) -> Self {
        self
    }
}

impl Known<Self> for f32 {
    fn know(self) -> Self {
        self
    }
}

impl Known<Self> for u32 {
    fn know(self) -> Self {
        self
    }
}

impl Known<Self> for u16 {
    fn know(self) -> Self {
        self
    }
}

impl Known<Self> for u8 {
    fn know(self) -> Self {
        self
    }
}

impl Known<Self> for bool {
    fn know(self) -> Self {
        self
    }
}

impl Known<Self> for [f32; 3] {
    fn know(self) -> Self {
        self
    }
}

impl Known<Position> for [f32; 3] {
    fn know(self) -> Position {
        self.into()
    }
}

impl<T, U> Known<Option<U>> for Option<T>
where
    T: Known<U>,
{
    fn know(self) -> Option<U> {
        self.map(Known::know)
    }
}

pub fn event(work: impl FnOnce(Event) -> Answer) {
    on_event(|event| work(event).into());
}

pub fn message_event(work: impl FnOnce(Event) -> Option<String>) {
    on_event(|event| work(event).map_or(Verdict::Allow, Verdict::Say));
}

fn on_event(work: impl FnOnce(Event) -> Verdict) {
    match happening() {
        Happening::Event(event) => {
            if let Event::Leave { player, .. } = &event {
                menu::forget(*player);
            }
            decide(work(event));
        }
        Happening::Due(due) => timer::run(due),
        Happening::Menu {
            menu,
            player,
            button,
        } => menu::answer(menu, player, button),
        Happening::Data { request, answer } => saved::answer(request, answer),
        Happening::Form {
            menu,
            player,
            values,
        } => menu::submit(menu, player, values),
        Happening::Command { .. } | Happening::Describe => {}
    }
}

pub struct Call {
    caller: Option<PlayerNumber>,
    arguments: IntoIter<Value>,
}

impl Call {
    pub fn caller(&self) -> Result<Player, String> {
        let caller = self.caller.map(Player);
        caller.ok_or_else(|| "Only a player can use this command".to_owned())
    }

    pub fn argument<T: Argument>(&mut self) -> Result<T, String> {
        T::read(self.arguments.next()).ok_or_else(|| "That value does not fit".to_owned())
    }
}

pub fn command(
    description: &str,
    for_operators: bool,
    parameters: impl FnOnce() -> Vec<Parameter>,
    work: impl FnOnce(Call) -> Result<Verdict, String>,
) {
    match happening() {
        Happening::Command { caller, arguments } => {
            let arguments = arguments.into_iter();
            let done = work(Call { caller, arguments });
            decide(done.unwrap_or_else(Verdict::Fail));
        }
        Happening::Describe => decide(Verdict::Blueprint(Blueprint {
            description: description.to_owned(),
            for_operators,
            parameters: parameters(),
        })),
        Happening::Due(due) => timer::run(due),
        Happening::Menu {
            menu,
            player,
            button,
        } => menu::answer(menu, player, button),
        Happening::Data { request, answer } => saved::answer(request, answer),
        Happening::Form {
            menu,
            player,
            values,
        } => menu::submit(menu, player, values),
        Happening::Event(_) => {}
    }
}

#[must_use]
pub fn parameter<T: Argument>(name: &str) -> Parameter {
    Parameter {
        name: name.to_owned(),
        kind: T::kind(),
        is_optional: T::IS_OPTIONAL,
    }
}

#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be the argument of a command",
    note = "use a number, `bool`, `Player`, `String`, or an enum with `#[derive(Choice)]`"
)]
pub trait Argument: Sized {
    const IS_OPTIONAL: bool = false;
    fn kind() -> Kind;
    fn read(value: Option<Value>) -> Option<Self>;
}

impl<T: Argument> Argument for Option<T> {
    const IS_OPTIONAL: bool = true;

    fn kind() -> Kind {
        T::kind()
    }

    fn read(value: Option<Value>) -> Option<Self> {
        match value {
            Some(value) => T::read(Some(value)).map(Some),
            None => Some(None),
        }
    }
}

macro_rules! whole_numbers {
    ($($number:ty: $min:expr, $max:expr;)*) => {$(
        impl Argument for $number {
            fn kind() -> Kind {
                Kind::Integer { min: $min, max: $max }
            }

            fn read(value: Option<Value>) -> Option<Self> {
                match value? {
                    Value::Integer(number) => number.try_into().ok(),
                    _ => None,
                }
            }
        }
    )*};
}

whole_numbers! {
    u8: 0, 255;
    u16: 0, 65_535;
    u32: 0, i32::MAX;
    i32: i32::MIN, i32::MAX;
}

impl Argument for f32 {
    fn kind() -> Kind {
        Kind::Decimal
    }

    fn read(value: Option<Value>) -> Option<Self> {
        match value? {
            Value::Decimal(number) => Some(number),
            _ => None,
        }
    }
}

impl Argument for bool {
    fn kind() -> Kind {
        Kind::Bool
    }

    fn read(value: Option<Value>) -> Option<Self> {
        match value? {
            Value::Bool(value) => Some(value),
            _ => None,
        }
    }
}

impl Argument for Player {
    fn kind() -> Kind {
        Kind::Player
    }

    fn read(value: Option<Value>) -> Option<Self> {
        match value? {
            Value::Player(player) => Some(Self(player)),
            _ => None,
        }
    }
}

impl Argument for String {
    fn kind() -> Kind {
        Kind::Word
    }

    fn read(value: Option<Value>) -> Option<Self> {
        match value? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }
}

#[must_use]
pub fn choices(names: &[&str]) -> Kind {
    Kind::Choice(names.iter().map(|name| (*name).to_owned()).collect())
}

pub trait Outcome {
    fn verdict(self) -> Verdict;
}

impl Outcome for () {
    fn verdict(self) -> Verdict {
        Verdict::Allow
    }
}

impl Outcome for String {
    fn verdict(self) -> Verdict {
        Verdict::Say(self)
    }
}

impl Outcome for &str {
    fn verdict(self) -> Verdict {
        Verdict::Say(self.to_owned())
    }
}

impl<T: Outcome> Outcome for Option<T> {
    fn verdict(self) -> Verdict {
        match self {
            Some(done) => done.verdict(),
            None => Verdict::Allow,
        }
    }
}

impl<T: Outcome, E: ToString> Outcome for Result<T, E> {
    fn verdict(self) -> Verdict {
        match self {
            Ok(done) => done.verdict(),
            Err(error) => Verdict::Fail(error.to_string()),
        }
    }
}
