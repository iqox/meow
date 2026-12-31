use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use meow_plugins::Plugin;
use serde::Deserialize;

use crate::error::WorkshopError;

const PLUGINS_FOLDER: &str = "plugins";
const TARGET: &str = "wasm32-wasip1";
const LOCAL_KIT: &str = "crates/meow-plugin/Cargo.toml";
const OUTER_PACKAGE: [&str; 2] = ["CARGO_MANIFEST_", "CARGO_PKG_"];
const MAX_NAME_BYTES: usize = 64;

pub fn create_plugin(place: &Path, name: &str) -> Result<PathBuf, WorkshopError> {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    let starts_well = name.starts_with(|first: char| first.is_ascii_lowercase());
    if !starts_well || name.len() > MAX_NAME_BYTES || !name.bytes().all(is_plain) {
        return Err(WorkshopError::InvalidPluginName(name.to_owned()));
    }
    let kit = if place.join(LOCAL_KIT).is_file() {
        r#"path = "../crates/meow-plugin""#
    } else {
        concat!(
            "git = \"https:\x2f\x2fgithub.com/iqox/meow\", tag = \"v",
            env!("CARGO_PKG_VERSION"),
            "\""
        )
    };
    let folder = place.join(name);
    fs::create_dir(&folder).map_err(|err| file_error(&folder, err))?;
    let manifest = include_str!("../starter/Cargo.toml.in")
        .replace("{name}", name)
        .replace("{kit}", kit);
    let snippets = crate::editors::snippets();
    let sublime = crate::editors::sublime();
    let rustrover = crate::editors::rustrover();
    let files = [
        ("Cargo.toml", manifest.as_str()),
        (".gitignore", include_str!("../starter/.gitignore")),
        ("src/lib.rs", include_str!("../starter/src/lib.rs")),
        ("README.md", include_str!("../starter/README.md")),
        (".vscode/meow.code-snippets", snippets.as_str()),
        (
            ".vscode/extensions.json",
            include_str!("../starter/extensions.json"),
        ),
        (
            "editors/README.md",
            include_str!("../starter/editors/README.md"),
        ),
        ("editors/meow.sublime-completions", sublime.as_str()),
        ("editors/meow.xml", rustrover.as_str()),
    ];
    for directory in ["src", ".vscode", "editors"] {
        let path = folder.join(directory);
        fs::create_dir(&path).map_err(|err| file_error(&path, err))?;
    }
    for (path, content) in files {
        let path = folder.join(path);
        fs::write(&path, content).map_err(|err| file_error(&path, err))?;
    }
    Ok(folder)
}

pub fn build_plugin(place: &Path, folder: &Path) -> Result<PathBuf, WorkshopError> {
    let manifest = place.join(folder).join("Cargo.toml");
    if !manifest.is_file() {
        return Err(WorkshopError::NoPlugin(folder.to_owned()));
    }
    let mut build = cargo();
    build
        .arg("build")
        .args(["--release", "--target", TARGET])
        .arg("--message-format=json-render-diagnostics")
        .arg("--manifest-path")
        .arg(&manifest)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit());
    let output = build.output().map_err(|source| WorkshopError::NoCargo {
        cargo: build.get_program().to_string_lossy().into_owned(),
        source,
    })?;
    let messages = String::from_utf8_lossy(&output.stdout);
    let mut files = messages.lines().filter_map(|line| {
        let message: Artifact = serde_json::from_str(line).ok()?;
        let is_plugin = |file: &PathBuf| file.extension().is_some_and(|kind| kind == "wasm");
        message.filenames.into_iter().find(is_plugin)
    });
    let built = files.next_back().filter(|_| output.status.success());
    let built = built.ok_or(WorkshopError::PluginNotBuilt)?;
    let name = built.file_stem().unwrap_or_default().to_string_lossy();
    let name = name.replace('_', "-");
    let code = fs::read(&built).map_err(|err| file_error(&built, err))?;
    Plugin::load(&name, &code)?;
    let plugins = place.join(PLUGINS_FOLDER);
    fs::create_dir_all(&plugins).map_err(|err| file_error(&plugins, err))?;
    let file = plugins.join(format!("{name}.wasm"));
    let unfinished = plugins.join(format!("{name}.wasm.new"));
    let written = fs::write(&unfinished, code).and_then(|()| fs::rename(&unfinished, &file));
    written.map_err(|err: io::Error| file_error(&file, err))?;
    Ok(file)
}

fn cargo() -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    for (name, _) in env::vars_os() {
        let text = name.to_string_lossy();
        if OUTER_PACKAGE.iter().any(|prefix| text.starts_with(prefix)) {
            command.env_remove(&name);
        }
    }
    command
}

fn file_error(path: &Path, source: io::Error) -> WorkshopError {
    WorkshopError::File {
        path: path.to_owned(),
        source,
    }
}

#[derive(Deserialize)]
struct Artifact {
    filenames: Vec<PathBuf>,
}
