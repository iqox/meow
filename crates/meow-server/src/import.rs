use std::io;
use std::path::{Path, PathBuf};

use meow_config::{ServerConfig, WorldName};
use meow_world::BlockUpgrades;

use crate::world_folder;

const USAGE: &str = "usage: meow [import <world folder> [world name]]";

pub(crate) struct WorldToImport {
    folder: PathBuf,
    name: WorldName,
}

impl WorldToImport {
    pub(crate) fn from_arguments() -> Result<Option<Self>, io::Error> {
        let mut arguments = std::env::args_os().skip(1);
        let Some(command) = arguments.next() else {
            return Ok(None);
        };
        let usage = || io::Error::new(io::ErrorKind::InvalidInput, USAGE);
        let (Some("import"), Some(folder), name, None) = (
            command.to_str(),
            arguments.next(),
            arguments.next(),
            arguments.next(),
        ) else {
            return Err(usage());
        };
        let parse = |name: &str| WorldName::parse(name).map_err(io::Error::other);
        let name = name.map_or(Ok(WorldName::default_world()), |name| {
            parse(name.to_str().unwrap_or_default())
        })?;
        Ok(Some(Self {
            folder: folder.into(),
            name,
        }))
    }

    pub(crate) fn import(&self, config: &ServerConfig) -> Result<(), io::Error> {
        let destination = config.folder_of(&self.name);
        if world_folder::exists(&destination) {
            let reason = format!(
                "{} already exists and is not replaced",
                destination.display()
            );
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, reason));
        }
        import_world(&self.folder, &destination)
    }
}

fn import_world(world: &Path, destination: &Path) -> Result<(), io::Error> {
    let blocks =
        meow_vanilla::block_palette(meow_vanilla::BLOCK_STATES_NBT).map_err(io::Error::other)?;
    let upgrades =
        BlockUpgrades::decode(meow_vanilla::BLOCK_UPGRADES_NBT).map_err(io::Error::other)?;
    tracing::info!(world = %world.display(), "importing, the original is only read");
    let report = meow_storage::import(world, destination, &blocks, &upgrades)
        .map_err(|err| io::Error::other(err.to_string()))?;
    tracing::info!(
        name = report.level.name,
        columns = report.columns,
        other_records = report.other_records,
        path = %destination.display(),
        "world imported"
    );
    if report.outdated > 0 {
        tracing::warn!(
            columns = report.outdated,
            "columns older than Minecraft 1.18 are kept but shown empty"
        );
    }
    for (block, columns) in &report.unknown_blocks {
        tracing::warn!(
            columns,
            block,
            "blocks this version does not know are kept but shown as unknown"
        );
    }
    for (reason, columns) in &report.unreadable {
        tracing::warn!(
            columns,
            reason,
            "unreadable columns are kept but shown empty"
        );
    }
    Ok(())
}
