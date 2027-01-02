use meow_protocol::{GameMode, ItemStack};

use crate::attempt::{BlockBreak, BlockPlacement, ChatLine};
use crate::combat::{Damage, Death};
use crate::display::Touch;
use crate::effect::{ActiveEffect, Effect};
use crate::level::{PlayerId, PlayerProfile};
use crate::note::Note;
use crate::projectile::Impact;
use crate::station::{Craftwork, Station};
use crate::zone::Zone;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Click {
    pub block: Option<[i32; 3]>,
    pub face: u8,
    pub is_answered: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Fact {
    Joined,
    Left(Box<PlayerProfile>),
    Said(ChatLine),
    Moved([f32; 3]),
    Jumped,
    Landed(f32),
    Sneaked(bool),
    Sprinted(bool),
    Swam(bool),
    Glided(bool),
    Flew(bool),
    Slept([i32; 3]),
    Woke,
    Affected(ActiveEffect),
    Recovered(Effect),
    Healed(f32),
    Levelled { before: u16, level: u16 },
    Held(u8),
    ChangedMode(GameMode),
    Clicked(Click),
    ClickedPlayer(PlayerId),
    Touched(u64, Touch),
    Swung,
    Emoted(String),
    Broke(BlockBreak),
    Placed(BlockPlacement),
    Dropped(ItemStack),
    Consumed(ItemStack),
    Released(ItemStack, u8),
    PickedUp(ItemStack),
    Collected([i32; 3], ItemStack),
    Laid(Station),
    Crafted(Craftwork),
    Opened([i32; 3]),
    Closed([i32; 3]),
    Used([i32; 3]),
    Applied(Click),
    WroteSign([i32; 3]),
    Answered(u32, Option<String>),
    MenuClicked(u32, usize),
    MenuClosed(u32),
    Hurt(Damage),
    Died(Box<Death>, [f32; 3]),
    Respawned,
    CameraReturned,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum News {
    Of(PlayerId, Fact),
    Edited(Zone),
    CopyFailed { name: String, reason: String },
    Heard(Note),
    Landed(Impact),
}
