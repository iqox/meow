#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod act;
mod blocks;
mod bots;
mod buildings;
mod camera;
mod check;
mod combat;
mod configs;
mod displays;
mod events;
mod files;
mod fireworks;
mod maps;
mod menu;
mod options;
mod players;
mod plugin;
mod replays;
mod running;
mod sandbox;
mod saved;
mod scene;
mod setup;
mod shelf;
mod traces;
mod world;
mod worlds;

pub use configs::{
    ConfigChanges, ConfigFile, ConfigFileError, MAX_CONFIG_FILE_BYTES, MAX_CONFIG_FILES,
    PluginConfigs, ReadConfig, UnsavedConfig,
};
pub use options::{
    MAX_OPTION_COMMENT_BYTES, MAX_OPTION_NAME_BYTES, MAX_OPTION_TEXT_BYTES, MAX_OPTIONS,
    MAX_OPTIONS_FILE_BYTES, OptionError,
};
pub use plugin::{MAX_PLUGIN_BYTES, MAX_PLUGIN_FILE_BYTES, Plugin, PluginError};
pub use running::MAX_FAILURES;
pub use sandbox::{FUEL_PER_TICK, MAX_ASKS_PER_TICK, MAX_PLUGIN_MEMORY};
pub use shelf::{Plugins, Shelf};
