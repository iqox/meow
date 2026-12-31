#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod bot;
mod building;
mod camera;
mod chest_menu;
mod combat;
mod config;
mod custom;
mod display;
mod firework;
pub mod inner;
mod item;
mod map;
mod menu;
mod options;
mod player;
mod replay;
mod saved;
mod scene;
mod screen;
mod show;
mod state;
mod timer;
mod wire;
mod world;
mod worlds;

pub use bot::{Bot, Steering};
pub use building::Building;
pub use camera::{Scene, View};
pub use chest_menu::ChestMenu;
pub use combat::{Armour, Combat, Effect, Projectile};
pub use config::{Config, ConfigValue, FromConfig, IntoConfig, config, config_from};
pub use custom::{
    BlockValue, CustomBlock, CustomItem, Feature, Look, add_block, add_item, turn_off,
};
pub use display::{Display, Shown};
pub use firework::{Burst, BurstShape, Dye, Firework};
pub use item::{Item, ItemLock};
pub use map::{Picture, draw_map, erase_map};
pub use menu::{Form, FormValue, Menu};
pub use meow_plugin_macros::{Choice, command, event};
pub use player::{Aim, Player, players};
pub use replay::{Playback, Recording, Replay};
pub use saved::{Pending, Place, SERVER, Saved, Server, ranked, saved};
pub use scene::{
    Explosion, Weather, play_sound, set_time, set_weather, show_dust, show_lightning,
    show_particle, time,
};
pub use screen::{BarColour, BarStyle, BossBar, Fade, HudElement, InputLock, ShakeKind};
pub use show::{GameMode, Title};
pub use timer::{Timer, after, every, minutes, seconds};
pub use world::{
    Answer, Block, Position, allow, allow_if, block_at, broadcast, clear_dropped_items, deny,
    drop_item, drop_item_with_motion, explode, fill, hide_health_below_names, hide_scores_in_list,
    is_loaded, is_main_world, keep_loaded, set_block, set_chest_item, set_combat,
    show_health_below_names, show_scores_in_list, spawn_mob, world_name, write_sign,
};
pub use worlds::{close_copy, is_copy, open_copy, tell_world};
