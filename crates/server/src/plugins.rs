use std::path::Path;
use std::{fs, io};

use xo_player::{MAX_OPTIONS_NAME_BYTES, vanilla_commands};
use xo_plugins::{MAX_PLUGIN_FILE_BYTES, Plugin, PluginError, Plugins};

use crate::{MAX_CONFIG_BYTES, move_old_file, read_settings, write_defaults};

pub const PLUGINS_FOLDER: &str = "plugins";
const OPTIONS_FILE: &str = "config.toml";
const EXTENSION: &str = "wasm";
const WASM_MAGIC: &[u8] = b"\0asm";

pub fn move_old_options(
    old_folder: &Path,
    data_folder: &Path,
    server_options: &[&str],
) -> io::Result<()> {
    let entries = match fs::read_dir(old_folder) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let old = entry?.path();
        let name = old.file_stem().and_then(|name| name.to_str());
        let Some(name) =
            name.filter(|name| !server_options.contains(name) && check_options_name(name).is_ok())
        else {
            continue;
        };
        if old.extension().is_some_and(|end| end == "toml") && old.is_file() {
            let folder = data_folder.join(name);
            fs::create_dir_all(&folder)?;
            move_old_file(&old, &folder.join(OPTIONS_FILE))?;
        }
    }
    Ok(())
}

pub fn read_plugins(folder: &Path, data_folder: &Path) -> io::Result<Plugins> {
    fs::create_dir_all(folder)?;
    let loaded = load_plugins(folder)?;
    if loaded.is_empty() {
        tracing::info!(
            "no plugins yet: put their .wasm files in the folder {} and type reload",
            folder.display()
        );
    }
    configure_plugins(loaded, data_folder)
}

pub fn reload_plugins(folder: &Path, data_folder: &Path, opened: &Plugins) -> io::Result<Plugins> {
    let loaded = load_plugins(folder)?;
    let next: Plugins = loaded.iter().cloned().collect();
    opened.check_reload(&next).map_err(io::Error::other)?;
    configure_plugins(loaded, data_folder)
}

fn load_plugins(folder: &Path) -> io::Result<Vec<Plugin>> {
    let entries = match fs::read_dir(folder) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|found| found == EXTENSION) {
            files.push(path);
        }
    }
    files.sort_unstable();
    let mut loaded = Vec::new();
    let mut commands = vanilla_commands().map_err(io::Error::other)?;
    for path in files {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let wrong = |err: &dyn std::fmt::Display| {
            io::Error::other(format!("the plugin {} did not load: {err}", path.display()))
        };
        let size = fs::metadata(&path).map_err(|err| wrong(&err))?.len();
        if size > MAX_PLUGIN_FILE_BYTES as u64 {
            return Err(wrong(&PluginError::TooLarge));
        }
        let code = fs::read(&path).map_err(|err| wrong(&err))?;
        let plugin = match Plugin::load(&name, &code) {
            Ok(plugin) => plugin,
            Err(PluginError::Sandbox(_)) if code.is_empty() => {
                return Err(wrong(&"it is not a plugin: the file is empty"));
            }
            Err(PluginError::Sandbox(_)) if !code.starts_with(WASM_MAGIC) => {
                return Err(wrong(&"it is not a plugin: the file is not WebAssembly"));
            }
            Err(PluginError::Empty) => {
                return Err(wrong(&"it is not a plugin: the file was not made with xo"));
            }
            Err(err) => return Err(wrong(&err)),
        };
        if plugin.has_options() {
            check_options_name(plugin.name()).map_err(|err| wrong(&err))?;
        }
        let more = plugin.commands().to_vec();
        commands = commands.with(more).map_err(|err| wrong(&err))?;
        loaded.push(plugin);
    }
    Ok(loaded)
}

fn configure_plugins(loaded: Vec<Plugin>, data_folder: &Path) -> io::Result<Plugins> {
    let mut pending = Vec::new();
    let mut plugins = Vec::with_capacity(loaded.len());
    for plugin in loaded {
        let Some(defaults) = plugin.default_options() else {
            plugins.push(plugin);
            continue;
        };
        let path = data_folder.join(plugin.name()).join(OPTIONS_FILE);
        if path.try_exists()? {
            let written = read_settings(&path, MAX_CONFIG_BYTES)?;
            let configured = plugin.with_options(&written).map_err(io::Error::other)?;
            plugins.push(configured);
        } else {
            let configured = plugin.with_options(&defaults).map_err(io::Error::other)?;
            pending.push((path, defaults));
            plugins.push(configured);
        }
    }
    for (path, defaults) in pending {
        fs::create_dir_all(path.parent().unwrap_or(data_folder))?;
        write_defaults(&path, &defaults)?;
    }
    if !plugins.is_empty() {
        let names: Vec<&str> = plugins.iter().map(Plugin::name).collect();
        tracing::info!("plugins: {}", names.join(", "));
    }
    Ok(plugins.into_iter().collect())
}

fn check_options_name(name: &str) -> Result<(), String> {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let is_allowed = (1..=MAX_OPTIONS_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| is_plain(byte) || matches!(byte, b'-' | b'_'));
    if !is_allowed {
        return Err(format!(
            "`{name}` cannot be the name of a plugin with options"
        ));
    }
    Ok(())
}
