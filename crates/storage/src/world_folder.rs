use std::path::Path;
use std::{fs, io};

use crate::level_data::{LEVEL_FILE, NAME_FILE, NEW_LEVEL_FILE, NEW_NAME_FILE, OLD_LEVEL_FILE};

pub(crate) const DATABASE_FOLDER: &str = "db";
const LEVEL_FILES: [&str; 5] = [
    LEVEL_FILE,
    OLD_LEVEL_FILE,
    NAME_FILE,
    NEW_LEVEL_FILE,
    NEW_NAME_FILE,
];

#[must_use]
pub fn is_world(folder: &Path) -> bool {
    let has_level = [LEVEL_FILE, OLD_LEVEL_FILE].map(|file| folder.join(file).is_file());
    has_level.contains(&true) || folder.join(DATABASE_FOLDER).join("CURRENT").is_file()
}

pub fn remove_world(folder: &Path) -> Result<(), io::Error> {
    let database = folder.join(DATABASE_FOLDER);
    remove_files(&database, is_database_file)?;
    remove_empty(&database)?;
    remove_files(folder, |name| LEVEL_FILES.contains(&name))?;
    remove_empty(folder)
}

pub(crate) fn create_world_folder(folder: &Path) -> Result<(), io::Error> {
    #[cfg(unix)]
    let created =
        std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(folder);
    #[cfg(not(unix))]
    let created = fs::create_dir(folder);
    match created {
        Err(_) if folder.is_dir() => Ok(()),
        created => created,
    }
}

fn is_database_file(name: &str) -> bool {
    let is_numbered = |digits: &str| digits.bytes().all(|digit| digit.is_ascii_digit());
    let is_table = name
        .rsplit_once('.')
        .is_some_and(|(number, end)| is_numbered(number) && ["ldb", "log", "dbtmp"].contains(&end));
    let is_manifest = name.strip_prefix("MANIFEST-").is_some_and(is_numbered);
    is_table || is_manifest || ["CURRENT", "LOCK"].contains(&name)
}

fn remove_files(folder: &Path, is_removed: impl Fn(&str) -> bool) -> Result<(), io::Error> {
    let entries = match fs::read_dir(folder) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        if !entry.file_type()?.is_dir() && name.to_str().is_some_and(&is_removed) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn remove_empty(folder: &Path) -> Result<(), io::Error> {
    match fs::remove_dir(folder) {
        Err(err)
            if err.kind() != io::ErrorKind::NotFound
                && err.kind() != io::ErrorKind::DirectoryNotEmpty =>
        {
            Err(err)
        }
        _ => Ok(()),
    }
}
