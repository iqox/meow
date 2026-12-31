use meow_contract::{ExplosionData, Order, PlayerNumber, Question, Reply, WeatherKind};

use crate::player::Player;
use crate::wire::{ask, order};
use crate::world::Position;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Weather {
    #[default]
    Clear,
    Rain,
    Thunder,
}

impl From<Weather> for WeatherKind {
    fn from(weather: Weather) -> Self {
        match weather {
            Weather::Clear => Self::Clear,
            Weather::Rain => Self::Rain,
            Weather::Thunder => Self::Thunder,
        }
    }
}

pub fn set_weather(weather: Weather) {
    order(Order::SetWeather(weather.into()));
}

pub fn set_time(ticks: i64) {
    order(Order::SetTime(ticks));
}

#[must_use]
pub fn time() -> i64 {
    match ask(Question::Time) {
        Reply::Time(ticks) => ticks,
        _ => 0,
    }
}

pub fn show_particle(name: impl Into<String>, position: impl Into<Position>) {
    let Position { x, y, z } = position.into();
    order(Order::ShowParticle(name.into(), [x, y, z]));
}

pub fn show_dust(colour: [u8; 3], position: impl Into<Position>) {
    let Position { x, y, z } = position.into();
    order(Order::ShowDust(colour, [x, y, z]));
}

pub fn show_lightning(position: impl Into<Position>) {
    let Position { x, y, z } = position.into();
    order(Order::ShowLightning([x, y, z]));
}

pub fn play_sound(name: impl Into<String>, position: impl Into<Position>) {
    let Position { x, y, z } = position.into();
    order(Order::PlaySound(name.into(), [x, y, z]));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Explosion {
    power: f32,
    position: [f32; 3],
    by: Option<PlayerNumber>,
    breaks_blocks: bool,
    deals_damage: bool,
}

impl Explosion {
    #[must_use]
    pub fn new(power: impl Into<f64>) -> Self {
        Self {
            power: power.into() as f32,
            position: [0.0; 3],
            by: None,
            breaks_blocks: true,
            deals_damage: true,
        }
    }

    #[must_use]
    pub fn at(mut self, position: impl Into<Position>) -> Self {
        let Position { x, y, z } = position.into();
        self.position = [x, y, z];
        self
    }

    #[must_use]
    pub fn by(mut self, player: Player) -> Self {
        self.by = Some(player.0);
        self
    }

    #[must_use]
    pub fn without_blocks(mut self) -> Self {
        self.breaks_blocks = false;
        self
    }

    #[must_use]
    pub fn without_damage(mut self) -> Self {
        self.deals_damage = false;
        self
    }

    pub fn explode(self) {
        order(Order::Explosion(ExplosionData {
            position: self.position,
            power: self.power,
            by: self.by,
            breaks_blocks: self.breaks_blocks,
            deals_damage: self.deals_damage,
        }));
    }
}
