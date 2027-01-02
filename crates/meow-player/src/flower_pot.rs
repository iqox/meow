use meow_nbt::NbtTag;
use meow_protocol::{BlockPalette, ItemStack, SpawnCatalog};
use meow_world::BLOCK_STATE_VERSION;

use crate::block_drops::picked_item;
use crate::level::with_block_property;
use crate::record::stored_block;
use crate::stored_item::item_named;

pub(crate) const FLOWER_POT: &str = "minecraft:flower_pot";
pub(crate) const PLANT: &str = "PlantBlock";

pub(crate) fn plant_in(data: &NbtTag, catalog: &SpawnCatalog) -> Option<Option<ItemStack>> {
    let Some(plant) = data.get(PLANT) else {
        return data
            .get("item")
            .is_none_or(|item| item.as_i16() == Some(0))
            .then_some(None);
    };
    let (name, states) = stored_block(plant).ok()?;
    let item = catalog
        .blocks
        .hash(name, states)
        .and_then(|block| picked_item(&catalog.blocks, &catalog.mining, &catalog.creative, block));
    Some(Some(item.or_else(|| item_named(name, catalog))?))
}

pub(crate) fn plant_block(blocks: &BlockPalette, item: &ItemStack) -> Option<NbtTag> {
    let state = blocks.state(item.block_runtime_id.cast_unsigned())?;
    let name = state.name.strip_prefix("minecraft:")?;
    let pottable = (name.ends_with("_sapling") && name != "bamboo_sapling")
        || matches!(
            name,
            "sapling"
                | "mangrove_propagule"
                | "bamboo"
                | "azalea"
                | "flowering_azalea"
                | "brown_mushroom"
                | "red_mushroom"
                | "cactus"
                | "deadbush"
                | "dead_bush"
                | "fern"
                | "dandelion"
                | "golden_dandelion"
                | "yellow_flower"
                | "red_flower"
                | "poppy"
                | "blue_orchid"
                | "allium"
                | "azure_bluet"
                | "red_tulip"
                | "orange_tulip"
                | "white_tulip"
                | "pink_tulip"
                | "oxeye_daisy"
                | "cornflower"
                | "lily_of_the_valley"
                | "wither_rose"
                | "crimson_roots"
                | "warped_roots"
                | "crimson_fungus"
                | "warped_fungus"
                | "torchflower"
                | "open_eyeblossom"
                | "closed_eyeblossom"
        );
    if !pottable || item.nbt.is_some() {
        return None;
    }
    Some(NbtTag::Compound(
        [
            ("name".to_owned(), NbtTag::String(state.name.clone())),
            (
                "states".to_owned(),
                NbtTag::Compound((*state.states).clone()),
            ),
            ("version".to_owned(), NbtTag::Int(BLOCK_STATE_VERSION)),
        ]
        .into(),
    ))
}

pub(crate) fn showing_plant(blocks: &BlockPalette, block: u32, filled: bool) -> Option<u32> {
    with_block_property(blocks, block, "update_bit", i32::from(filled))
}
