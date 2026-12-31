use std::collections::BTreeMap;

use meow_nbt::NbtTag;
use meow_protocol::ItemStack;

pub const MAX_FIREWORK_BURSTS: usize = 7;
pub const MAX_BURST_COLOURS: usize = 8;
pub const MAX_FIREWORK_FLIGHT: u32 = 100;

const USUAL_FLIGHT: u32 = 30;
const TICKS_PER_POWDER: u32 = 10;
const BASE_FLIGHT_POWDER: i8 = 1;
const MAX_FLIGHT_POWDER: i8 = 3;
const BLAST: &str = "firework.blast";
const LARGE_BLAST: &str = "firework.large_blast";
const TWINKLE: &str = "firework.twinkle";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BurstShape {
    SmallBall = 0,
    LargeBall = 1,
    Star = 2,
    Creeper = 3,
    Spray = 4,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dye {
    Black = 0,
    Red = 1,
    Green = 2,
    Brown = 3,
    Blue = 4,
    Purple = 5,
    Cyan = 6,
    LightGray = 7,
    Gray = 8,
    Pink = 9,
    Lime = 10,
    Yellow = 11,
    LightBlue = 12,
    Magenta = 13,
    Orange = 14,
    White = 15,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Burst {
    shape: BurstShape,
    colours: Vec<Dye>,
    fades: Vec<Dye>,
    twinkles: bool,
    has_trail: bool,
}

impl Burst {
    #[must_use]
    pub fn new(shape: BurstShape, colours: &[Dye]) -> Self {
        Self {
            shape,
            colours: bounded(colours),
            fades: Vec::new(),
            twinkles: false,
            has_trail: false,
        }
    }

    #[must_use]
    pub fn fading_to(self, colours: &[Dye]) -> Self {
        Self {
            fades: bounded(colours),
            ..self
        }
    }

    #[must_use]
    pub fn twinkling(self) -> Self {
        Self {
            twinkles: true,
            ..self
        }
    }

    #[must_use]
    pub fn with_trail(self) -> Self {
        Self {
            has_trail: true,
            ..self
        }
    }

    fn from_nbt(tag: &NbtTag) -> Option<Self> {
        let shape = tag
            .get("FireworkType")
            .and_then(NbtTag::as_i8)
            .and_then(burst_shape)?;
        let read_dyes = |key| {
            tag.get(key)
                .and_then(NbtTag::as_byte_array)
                .into_iter()
                .flatten()
                .filter_map(|byte| dye(*byte))
                .take(MAX_BURST_COLOURS)
                .collect()
        };
        Some(Self {
            shape,
            colours: read_dyes("FireworkColor"),
            fades: read_dyes("FireworkFade"),
            twinkles: flag(tag, "FireworkFlicker"),
            has_trail: flag(tag, "FireworkTrail"),
        })
    }

    fn to_nbt(&self) -> NbtTag {
        let dyes = |dyes: &[Dye]| NbtTag::ByteArray(dyes.iter().map(|dye| *dye as u8).collect());
        let colours: &[Dye] = if self.colours.is_empty() {
            &[Dye::White]
        } else {
            self.colours.as_slice()
        };
        compound([
            ("FireworkType", NbtTag::Byte(self.shape as i8)),
            ("FireworkColor", dyes(colours)),
            ("FireworkFade", dyes(&self.fades)),
            ("FireworkFlicker", NbtTag::Byte(self.twinkles.into())),
            ("FireworkTrail", NbtTag::Byte(self.has_trail.into())),
        ])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Firework {
    bursts: Vec<Burst>,
    flight: u32,
}

impl Default for Firework {
    fn default() -> Self {
        Self {
            bursts: Vec::new(),
            flight: USUAL_FLIGHT,
        }
    }
}

impl Firework {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn from_item(item: &ItemStack) -> Self {
        Self::from_item_tag(item.nbt.as_deref())
    }

    #[must_use]
    pub fn from_item_tag(tag: Option<&NbtTag>) -> Self {
        let fireworks = tag.and_then(|nbt| nbt.get("Fireworks"));
        let powder = fireworks
            .and_then(|tag| tag.get("Flight"))
            .and_then(NbtTag::as_i8)
            .unwrap_or(BASE_FLIGHT_POWDER)
            .clamp(0, MAX_FLIGHT_POWDER);
        let flight = u32::from(powder.cast_unsigned() + 1) * TICKS_PER_POWDER;
        let bursts = fireworks
            .and_then(|tag| tag.get("Explosions"))
            .and_then(NbtTag::as_list)
            .into_iter()
            .flatten()
            .filter_map(Burst::from_nbt)
            .take(MAX_FIREWORK_BURSTS)
            .collect();
        Self { bursts, flight }
    }

    #[must_use]
    pub fn burst(mut self, burst: Burst) -> Self {
        if self.bursts.len() < MAX_FIREWORK_BURSTS {
            self.bursts.push(burst);
        }
        self
    }

    #[must_use]
    pub fn flying_for(self, ticks: u32) -> Self {
        Self {
            flight: ticks.clamp(1, MAX_FIREWORK_FLIGHT),
            ..self
        }
    }

    #[must_use]
    pub fn flight(&self) -> u32 {
        self.flight
    }

    #[must_use]
    pub fn bursts(&self) -> &[Burst] {
        &self.bursts
    }

    pub(crate) fn to_nbt(&self) -> NbtTag {
        let powder = i8::try_from(self.flight / TICKS_PER_POWDER).unwrap_or(i8::MAX);
        let bursts = self.bursts.iter().map(Burst::to_nbt).collect();
        compound([(
            "Fireworks",
            compound([
                ("Explosions", NbtTag::List(bursts)),
                ("Flight", NbtTag::Byte(powder)),
            ]),
        )])
    }

    pub(crate) fn sounds(&self) -> impl Iterator<Item = &'static str> {
        let is_large = |burst: &Burst| burst.shape == BurstShape::LargeBall;
        let has_large = self.bursts.iter().any(is_large);
        let blast = if has_large { LARGE_BLAST } else { BLAST };
        let twinkles = self.bursts.iter().any(|burst| burst.twinkles);
        let blast = (!self.bursts.is_empty()).then_some(blast);
        blast.into_iter().chain(twinkles.then_some(TWINKLE))
    }
}

const fn burst_shape(byte: i8) -> Option<BurstShape> {
    match byte {
        0 => Some(BurstShape::SmallBall),
        1 => Some(BurstShape::LargeBall),
        2 => Some(BurstShape::Star),
        3 => Some(BurstShape::Creeper),
        4 => Some(BurstShape::Spray),
        _ => None,
    }
}

const fn dye(byte: u8) -> Option<Dye> {
    match byte {
        0 => Some(Dye::Black),
        1 => Some(Dye::Red),
        2 => Some(Dye::Green),
        3 => Some(Dye::Brown),
        4 => Some(Dye::Blue),
        5 => Some(Dye::Purple),
        6 => Some(Dye::Cyan),
        7 => Some(Dye::LightGray),
        8 => Some(Dye::Gray),
        9 => Some(Dye::Pink),
        10 => Some(Dye::Lime),
        11 => Some(Dye::Yellow),
        12 => Some(Dye::LightBlue),
        13 => Some(Dye::Magenta),
        14 => Some(Dye::Orange),
        15 => Some(Dye::White),
        _ => None,
    }
}

fn flag(tag: &NbtTag, key: &str) -> bool {
    tag.get(key).and_then(NbtTag::as_i8).is_some_and(|v| v != 0)
}

fn bounded(dyes: &[Dye]) -> Vec<Dye> {
    dyes.iter().copied().take(MAX_BURST_COLOURS).collect()
}

fn compound<const N: usize>(fields: [(&str, NbtTag); N]) -> NbtTag {
    let fields = fields.map(|(name, value)| (name.to_owned(), value));
    NbtTag::Compound(BTreeMap::from(fields))
}
