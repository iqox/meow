use meow_player::{Control, Level, Particle, PlayerId};
use meow_protocol::GameMode;

use crate::plants::{Plants, center};

pub(crate) const WAX: &str = "minecraft:honeycomb";
const WAXED: &str = "waxed_";
const AGES: [&str; 4] = ["", "exposed_", "weathered_", "oxidized_"];
const DOOR: &str = "copper_door";
const UPPER: &str = "upper_block_bit";
const WITH_CONTENTS: [&str; 2] = ["copper_chest", "copper_golem_statue"];

type Changes = Vec<([i32; 3], u32)>;

pub(crate) fn treat(
    level: &mut Control<'_, Plants>,
    id: PlayerId,
    position: [i32; 3],
    is_axe: bool,
) {
    let Some((changes, particle)) = treated(level, position, is_axe) else {
        return;
    };
    let Some(mut player) = level.player(id) else {
        return;
    };
    let is_allowed = changes
        .iter()
        .all(|(place, block)| player.may_break(*place) && player.may_place(*place, *block));
    if !is_allowed || level.set_blocks(&changes).is_err() {
        return;
    }
    level.show_effect(&particle, center(position));
    if let Some(mut player) = level.player(id) {
        if is_axe {
            player.damage_held(1);
        } else if player
            .session()
            .is_some_and(|session| session.game_mode() != GameMode::Creative)
        {
            player.take_item(WAX, 1);
        }
    }
}

fn treated(level: &Level, position: [i32; 3], is_axe: bool) -> Option<(Changes, Particle)> {
    let block = level.world().block(position)?;
    let name = level.terrain().name_of(block)?.strip_prefix("minecraft:")?;
    if WITH_CONTENTS.iter().any(|kind| name.ends_with(kind)) {
        return None;
    }
    let (next, particle) = match (is_axe, name.strip_prefix(WAXED)) {
        (true, Some(bare)) => (bare.to_owned(), Particle::wax_off()),
        (true, None) => (scraped(name)?, Particle::scrape()),
        (false, None) if name == "copper_block" => ("waxed_copper".to_owned(), Particle::wax_on()),
        (false, None) => (format!("{WAXED}{name}"), Particle::wax_on()),
        (false, Some(_)) => return None,
    };
    let next = match next.as_str() {
        "copper" => "copper_block",
        next => next,
    };
    let mut changes = vec![(position, level.with_name(block, next)?)];
    if name.ends_with(DOOR) {
        let [x, y, z] = position;
        let is_upper = level.block_property(block, UPPER) == Some(1);
        let other = [x, if is_upper { y - 1 } else { y + 1 }, z];
        let half = level.world().block(other)?;
        if level.terrain().name_of(half)?.strip_prefix("minecraft:") == Some(name) {
            changes.push((other, level.with_name(half, next)?));
        }
    }
    Some((changes, particle))
}

fn scraped(name: &str) -> Option<String> {
    AGES.windows(2).find_map(|ages| {
        let bare = name.strip_prefix(ages[1]).filter(|_| !ages[1].is_empty())?;
        Some(format!("{}{bare}", ages[0]))
    })
}
