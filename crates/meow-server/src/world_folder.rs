use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use meow_config::{WORLDS_FOLDER, WorldName};
use meow_storage::is_world;

pub(crate) fn names() -> Result<BTreeSet<WorldName>, io::Error> {
    let entries = match std::fs::read_dir(WORLDS_FOLDER) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(err) => return Err(err),
    };
    let mut names = BTreeSet::new();
    for entry in entries {
        let path = entry?.path();
        if !is_world(&path) || is_unfinished(&path) {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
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

fn is_unfinished(folder: &Path) -> bool {
    folder.extension().is_some_and(|end| end == "new")
}
