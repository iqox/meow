use meow_contract::PictureData;
use meow_player::{Control, MAP_SIDE, MapPicture};

use crate::check::{Ledger, MAX_NAME_BYTES};
use crate::shelf::Shelf;

const MAX_PLUGIN_MAPS: usize = 32;
const MAX_MAP_COLOURS: usize = 256;

pub(crate) fn draw(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    name: String,
    data: PictureData,
) {
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return;
    }
    let width = usize::from(data.width);
    let height = usize::from(data.height);
    if !(1..=MAP_SIDE).contains(&width)
        || !(1..=MAP_SIDE).contains(&height)
        || data.palette.is_empty()
        || data.palette.len() > MAX_MAP_COLOURS
        || data.pixels.len() != width * height
    {
        return;
    }
    let full = format!("{plugin}:{name}");
    if ledger.traces.maps.len() >= MAX_PLUGIN_MAPS && !ledger.traces.maps.contains(&full) {
        return;
    }
    let mut rgba = Vec::with_capacity(data.pixels.len() * 4);
    for index in data.pixels {
        let Some(&[red, green, blue]) = data.palette.get(usize::from(index)) else {
            return;
        };
        rgba.extend_from_slice(&[red, green, blue, u8::MAX]);
    }
    if let Some(picture) = MapPicture::from_rgba(width, height, &rgba)
        && level.draw_map(&full, picture)
    {
        ledger.traces.maps.insert(full);
    }
}

pub(crate) fn erase(
    level: &mut Control<'_, Shelf>,
    ledger: &mut Ledger,
    plugin: &str,
    name: String,
) {
    if name.is_empty() || name.len() > MAX_NAME_BYTES {
        return;
    }
    let full = format!("{plugin}:{name}");
    if ledger.traces.maps.remove(&full) {
        level.erase_map(&full);
    }
}
