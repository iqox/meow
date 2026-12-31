#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod access;
mod error;
mod options;
mod server;
mod world_name;

pub use access::{
    AccessList, BAN_REASON_CHARACTERS, BannedPlayer, ListedPlayer, MAX_LISTED_PLAYERS,
    PLAYER_NAME_CHARACTERS,
};
pub use error::ConfigError;
pub use server::{
    BACKUP_MINUTES, BACKUPS_KEPT, CHUNK_RADIUS, CONNECTIONS_PER_ADDRESS, COPIES, DEFAULT_FILE,
    DEFAULT_WORLD_FOLDER, DESCRIPTION_CHARACTERS, Difficulty, GENERATOR_CHARACTERS, GameplayConfig,
    LandConfig, MAX_COPIES, MAX_PEER_PORTS, NAME_CHARACTERS, OLD_DEFAULT_WORLD_FOLDER,
    OLD_WORLD_EXTENSION, PLAYERS, PORTS, PacksConfig, ServerConfig, WORLDS_FOLDER, WorldConfig,
};
pub use world_name::{WORLD_NAME_CHARACTERS, WorldName};
