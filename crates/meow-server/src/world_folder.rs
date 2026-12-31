use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use meow_config::{
    DEFAULT_WORLD_FOLDER, OLD_DEFAULT_WORLD_FOLDER, OLD_WORLD_EXTENSION, WORLDS_FOLDER, WorldName,
};
use meow_storage::is_world;

const FIRST_WORLD: &str = "world.redb";

pub(crate) fn exists(folder: &Path) -> bool {
    is_world(folder) || old_file_of(folder).is_some()
}

pub(crate) fn rename_old_default(default: &Path) -> Result<(), io::Error> {
    let old = Path::new(OLD_DEFAULT_WORLD_FOLDER);
    if default != Path::new(DEFAULT_WORLD_FOLDER)
        || default.try_exists()?
        || old_file_of(default).is_some()
    {
        return Ok(());
    }
    let from = if is_world(old) {
        old.to_owned()
    } else if let Some(file) = old_file_of(old) {
        file
    } else {
        return Ok(());
    };
    let to = from.extension().map_or_else(
        || default.to_owned(),
        |extension| default.with_extension(extension),
    );
    std::fs::rename(&from, &to).map_err(|err| {
        let (from, to) = (from.display(), to.display());
        io::Error::other(format!("cannot rename {from} to {to}: {err}"))
    })?;
    tracing::info!(before = %from.display(), now = %to.display(), "the default world has a new name");
    Ok(())
}

pub(crate) fn names() -> Result<BTreeSet<WorldName>, io::Error> {
    let entries = match std::fs::read_dir(WORLDS_FOLDER) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(err) => return Err(err),
    };
    let mut names = BTreeSet::new();
    for entry in entries {
        let path = entry?.path();
        let is_old_file = path
            .extension()
            .is_some_and(|end| end == OLD_WORLD_EXTENSION);
        let name = if is_old_file && path.is_file() {
            path.file_stem()
        } else if is_world(&path) && !is_unfinished(&path) {
            path.file_name()
        } else {
            continue;
        };
        let name = name.and_then(|name| name.to_str()).unwrap_or_default();
        match WorldName::parse(name) {
            Ok(name) if name.is_default() => {}
            Ok(name) => {
                names.insert(name);
            }
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "world not opened, give it another name");
            }
        }
    }
    Ok(names)
}

pub(crate) fn convert_old(folder: &Path) -> Result<(), io::Error> {
    if is_world(folder) {
        return Ok(());
    }
    let Some(old) = old_file_of(folder) else {
        return Ok(());
    };
    tracing::info!(old = %old.display(), new = %folder.display(), "turning the world into a Minecraft folder");
    meow_storage::convert(&old, folder)
        .map_err(|err| io::Error::other(format!("{} was not converted: {err}", old.display())))?;
    let mut kept = old.clone().into_os_string();
    kept.push(".old");
    let kept = PathBuf::from(kept);
    if kept.try_exists()? {
        return Ok(());
    }
    match std::fs::rename(&old, &kept) {
        Ok(()) => tracing::info!(
            kept = %kept.display(),
            "world converted, the file it had is kept and is not used any more"
        ),
        Err(err) => {
            tracing::warn!(old = %old.display(), %err, "the converted file was not renamed")
        }
    }
    Ok(())
}

fn old_file_of(folder: &Path) -> Option<PathBuf> {
    let mut file = folder.as_os_str().to_owned();
    file.push(".");
    file.push(OLD_WORLD_EXTENSION);
    let first = (folder == Path::new(DEFAULT_WORLD_FOLDER)).then(|| PathBuf::from(FIRST_WORLD));
    let files = [Some(file.into()), first];
    files.into_iter().flatten().find(|file| file.is_file())
}

fn is_unfinished(folder: &Path) -> bool {
    folder.extension().is_some_and(|end| end == "new")
}
