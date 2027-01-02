use meow_binary::Writer;

use crate::error::ProtocolError;
use crate::item::write_len;

pub const TRIM_TEMPLATE: &str = "_armor_trim_smithing_template";

pub const TRIM_PATTERNS: [&str; 18] = [
    "bolt",
    "coast",
    "dune",
    "eye",
    "flow",
    "host",
    "raiser",
    "rib",
    "sentry",
    "shaper",
    "silence",
    "snout",
    "spire",
    "tide",
    "vex",
    "ward",
    "wayfinder",
    "wild",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrimMaterial {
    pub name: &'static str,
    pub colour: &'static str,
    pub item: &'static str,
}

const fn material(name: &'static str, colour: &'static str, item: &'static str) -> TrimMaterial {
    TrimMaterial { name, colour, item }
}

pub const TRIM_MATERIALS: [TrimMaterial; 11] = [
    material("amethyst", "\u{a7}u", "minecraft:amethyst_shard"),
    material("copper", "\u{a7}n", "minecraft:copper_ingot"),
    material("diamond", "\u{a7}s", "minecraft:diamond"),
    material("emerald", "\u{a7}q", "minecraft:emerald"),
    material("gold", "\u{a7}p", "minecraft:gold_ingot"),
    material("iron", "\u{a7}i", "minecraft:iron_ingot"),
    material("lapis", "\u{a7}t", "minecraft:lapis_lazuli"),
    material("netherite", "\u{a7}j", "minecraft:netherite_ingot"),
    material("quartz", "\u{a7}h", "minecraft:quartz"),
    material("redstone", "\u{a7}m", "minecraft:redstone"),
    material("resin", "\u{a7}v", "minecraft:resin_brick"),
];

pub(crate) fn write_trim_data(writer: &mut Writer<'_>) -> Result<(), ProtocolError> {
    write_len(writer, TRIM_PATTERNS.len())?;
    for pattern in TRIM_PATTERNS {
        writer.write_str(&format!("minecraft:{pattern}{TRIM_TEMPLATE}"))?;
        writer.write_str(pattern)?;
    }
    write_len(writer, TRIM_MATERIALS.len())?;
    for material in TRIM_MATERIALS {
        writer.write_str(material.name)?;
        writer.write_str(material.colour)?;
        writer.write_str(material.item)?;
    }
    Ok(())
}
