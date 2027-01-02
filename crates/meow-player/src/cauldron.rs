use meow_nbt::NbtTag;
use meow_protocol::BlockPalette;

use crate::placement::integer;

pub(crate) const NAME: &str = "minecraft:cauldron";
const LIQUID: &str = "cauldron_liquid";
const LEVEL: &str = "fill_level";
const FULL: i32 = 6;
const BOTTLE: i32 = 2;
const BUCKET: &str = "minecraft:bucket";
const GLASS: &str = "minecraft:glass_bottle";
const POTION: &str = "minecraft:potion";

#[derive(Clone, Copy, Eq, PartialEq)]
enum Liquid {
    Water,
    Lava,
    Snow,
}

impl Liquid {
    const fn state(self) -> &'static str {
        match self {
            Self::Water => "water",
            Self::Lava => "lava",
            Self::Snow => "powder_snow",
        }
    }

    const fn bucket(self) -> &'static str {
        match self {
            Self::Water => "minecraft:water_bucket",
            Self::Lava => "minecraft:lava_bucket",
            Self::Snow => "minecraft:powder_snow_bucket",
        }
    }

    const fn events(self) -> [i32; 2] {
        match self {
            Self::Water => [3506, 3507],
            Self::Lava => [3512, 3513],
            Self::Snow => [3514, 3515],
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Use {
    FillWater,
    FillLava,
    FillSnow,
    FillBottle,
    TakeBucket,
    TakeBottle,
}

impl Use {
    pub(crate) fn with_item(name: &str, data: u32) -> Option<Self> {
        if data != 0 {
            return None;
        }
        Some(match name {
            "minecraft:water_bucket" => Self::FillWater,
            "minecraft:lava_bucket" => Self::FillLava,
            "minecraft:powder_snow_bucket" => Self::FillSnow,
            POTION => Self::FillBottle,
            BUCKET => Self::TakeBucket,
            GLASS => Self::TakeBottle,
            _ => return None,
        })
    }

    pub(crate) fn change(
        self,
        palette: &BlockPalette,
        block: u32,
    ) -> Option<(u32, &'static str, i32)> {
        let state = palette.state(block)?;
        let mut states = (*state.states).clone();
        let old = match states.get(LIQUID)?.as_str()? {
            "water" => Liquid::Water,
            "lava" => Liquid::Lava,
            "powder_snow" => Liquid::Snow,
            _ => return None,
        };
        let level = integer(states.get(LEVEL)?)?;
        let [_, take] = old.events();
        let fill = match self {
            Self::FillWater => Some(Liquid::Water),
            Self::FillLava => Some(Liquid::Lava),
            Self::FillSnow => Some(Liquid::Snow),
            _ => None,
        };
        let (liquid, amount, result, sound) = if let Some(liquid) = fill {
            if level == FULL && old == liquid {
                return None;
            }
            if level > 0 && old != liquid {
                (Liquid::Water, 0, BUCKET, 3501)
            } else {
                let [sound, _] = liquid.events();
                (liquid, FULL, BUCKET, sound)
            }
        } else {
            match self {
                Self::FillBottle if level < FULL && (level == 0 || old == Liquid::Water) => {
                    (Liquid::Water, (level + BOTTLE).min(FULL), GLASS, 3504)
                }
                Self::TakeBucket if level == FULL => (Liquid::Water, 0, old.bucket(), take),
                Self::TakeBottle if old == Liquid::Water && level >= BOTTLE => {
                    (Liquid::Water, level - BOTTLE, POTION, 3505)
                }
                _ => return None,
            }
        };
        states.insert(LIQUID.to_owned(), NbtTag::String(liquid.state().to_owned()));
        states.insert(LEVEL.to_owned(), NbtTag::Int(amount));
        Some((palette.hash(NAME, &states)?, result, sound))
    }
}

pub(crate) fn is_plain(data: &NbtTag) -> bool {
    data.get("PotionId")
        .is_none_or(|id| integer(id) == Some(-1))
        && data.get("CustomColor").is_none()
        && data.get("customColor").is_none()
}
