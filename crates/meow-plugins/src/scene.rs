use meow_contract::WeatherKind;
use meow_player::{Control, MAX_PARTICLE_NAME_BYTES, Particle, Weather};

use crate::check::{Ledger, is_valid_world_pos};
use crate::shelf::Shelf;

pub(crate) const MAX_PARTICLES: u32 = 256;

pub(crate) fn set_weather(level: &mut Control<'_, Shelf>, weather: WeatherKind) {
    let weather = match weather {
        WeatherKind::Clear => Weather::Clear,
        WeatherKind::Rain => Weather::Rain,
        WeatherKind::Thunder => Weather::Thunder,
    };
    level.set_weather(weather);
}

pub(crate) fn show_particle(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    name: String,
    position: [f32; 3],
) {
    if is_valid_world_pos(position) && is_valid_particle(&name) && take_particle(ledger, plugin) {
        level.show_particle(&name, position);
    }
}

pub(crate) fn show_dust(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    colour: [u8; 3],
    position: [f32; 3],
) {
    if is_valid_world_pos(position) && take_particle(ledger, plugin) {
        level.show_effect(&Particle::dust(colour), position);
    }
}

pub(crate) fn show_lightning(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    position: [f32; 3],
) {
    if is_valid_world_pos(position) && take_particle(ledger, plugin) {
        level.show_lightning(position);
    }
}

fn take_particle(ledger: &mut Ledger, plugin: &str) -> bool {
    let Some(left) = ledger.particles_left.checked_sub(1) else {
        ledger
            .unknowns
            .note_limit(plugin, "particles", MAX_PARTICLES);
        return false;
    };
    ledger.particles_left = left;
    true
}

fn is_valid_particle(name: &str) -> bool {
    let is_part = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|byte| {
                matches!(
                    byte,
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b'-'
                )
            })
    };
    if name.len() > MAX_PARTICLE_NAME_BYTES {
        return false;
    }
    match name.split_once(':') {
        Some((space, short)) => is_part(space) && is_part(short),
        None => is_part(name),
    }
}
