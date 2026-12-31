use std::path::Path;
use std::{fs, io};

use meow_player::{MAX_OPTIONS_NAME_BYTES, vanilla_commands};
use meow_plugins::{
    ConfigFileError, MAX_CONFIG_FILE_BYTES, MAX_CONFIG_FILES, MAX_PLUGIN_FILE_BYTES, Plugin,
    PluginConfigs, PluginError, Plugins, ReadConfig,
};
use meow_storage::plugin_folder;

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
            let folder = data_folder.join(plugin_folder(name));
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
    configure_plugins(loaded, data_folder, &PluginConfigs::default())
}

pub fn reload_plugins(folder: &Path, data_folder: &Path, opened: &Plugins) -> io::Result<Plugins> {
    let loaded = load_plugins(folder)?;
    let next: Plugins = loaded.iter().cloned().collect();
    opened.check_reload(&next).map_err(io::Error::other)?;
    configure_plugins(loaded, data_folder, opened.configs())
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
                return Err(wrong(
                    &"it is not a plugin: the file was not made with meow",
                ));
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

fn read_configs(plugin: &str, data_folder: &Path) -> io::Result<Vec<ReadConfig>> {
    let entries = match fs::read_dir(data_folder.join(plugin_folder(plugin))) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut configs = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        let Some(name) = name.filter(|name| PluginConfigs::is_config_name(name)) else {
            continue;
        };
        let wrong =
            |err: &dyn std::fmt::Display| io::Error::other(format!("{}: {err}", path.display()));
        if configs.len() == MAX_CONFIG_FILES {
            return Err(wrong(&ConfigFileError::TooManyFiles));
        }
        let source = read_settings(&path, MAX_CONFIG_FILE_BYTES as u64)?;
        configs.push(ReadConfig::parse(plugin, name, &source).map_err(|err| wrong(&err))?);
    }
    Ok(configs)
}

fn configure_plugins(
    loaded: Vec<Plugin>,
    data_folder: &Path,
    configs: &PluginConfigs,
) -> io::Result<Plugins> {
    let since = configs.revision();
    let mut read = Vec::new();
    for plugin in &loaded {
        read.extend(read_configs(plugin.name(), data_folder)?);
    }
    let mut pending = Vec::new();
    let mut plugins = Vec::with_capacity(loaded.len());
    for plugin in loaded {
        let Some(defaults) = plugin.default_options() else {
            plugins.push(plugin);
            continue;
        };
        let path = data_folder
            .join(plugin_folder(plugin.name()))
            .join(OPTIONS_FILE);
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
    configs.replace(read, since);
    let plugins: Plugins = plugins.into_iter().collect();
    Ok(plugins.with_configs(configs))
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
