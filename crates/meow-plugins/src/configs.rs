use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use meow_contract::{ConfigPlace, ConfigValue, MAX_CONFIG_DEPTH};
use thiserror::Error;
use tokio::sync::watch;

pub const MAX_CONFIG_FILE_BYTES: usize = 1024 * 1024;
pub const MAX_CONFIG_FILES: usize = 64;
const MAX_CONFIG_NAME_BYTES: usize = 64;
const MAX_CONFIG_PATH_BYTES: usize = 512;
const MAX_REPEATED_VALUES: usize = 16_384;
const NODE_BYTES: usize = 16;
const OPTIONS_NAME: &str = "config";
const NO_PATH: &str = "";

#[derive(Debug, Error)]
pub enum ConfigFileError {
    #[error(
        "the name of a file has 1 to 64 letters a-z, digits, `-`, or `_`, and ends in .toml, .json, .yml, or .yaml"
    )]
    InvalidName,
    #[error("`config` is the name of the file of the options, choose another one")]
    ReservedName,
    #[error("the place of a value is not valid, write it like `arena.red.size`")]
    InvalidPath,
    #[error("the value is not valid or is too deep")]
    InvalidValue,
    #[error("the file would be larger than {MAX_CONFIG_FILE_BYTES} bytes")]
    TooLarge,
    #[error("the value is too large to read at once, read its parts")]
    TooLargeToRead,
    #[error("a plugin has at most {MAX_CONFIG_FILES} files")]
    TooManyFiles,
    #[error("everything in the file needs a name, a list alone is not enough")]
    NotATable,
    #[error("{0}")]
    Syntax(String),
    #[error("it cannot be written: {0}")]
    Unwritable(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Format {
    Toml,
    Json,
    Yaml,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ConfigFile {
    pub plugin: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct ReadConfig {
    file: ConfigFile,
    value: ConfigValue,
}

#[derive(Clone, Debug)]
pub struct UnsavedConfig {
    pub file: ConfigFile,
    content: Content,
    revision: u64,
}

#[derive(Clone, Debug)]
enum Content {
    Written(Arc<str>),
    Value(Arc<ConfigValue>),
}

struct KeptConfig {
    value: Arc<ConfigValue>,
    source: Option<Arc<str>>,
    size: usize,
    revision: u64,
    is_saved: bool,
}

#[derive(Default)]
struct Kept {
    files: BTreeMap<ConfigFile, KeptConfig>,
    revision: u64,
    warned: BTreeSet<(String, String)>,
}

#[derive(Clone)]
pub struct PluginConfigs(Arc<watch::Sender<Kept>>);

pub struct ConfigChanges(watch::Receiver<Kept>);

impl Default for PluginConfigs {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(Kept::default())))
    }
}

impl ConfigChanges {
    pub async fn wait(&mut self) {
        if self.0.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl ReadConfig {
    pub fn parse(plugin: &str, name: &str, source: &str) -> Result<Self, ConfigFileError> {
        let (name, format) = checked_name(name)?;
        let value = parse(format, source)?;
        let plugin = plugin.to_owned();
        Ok(Self {
            file: ConfigFile { plugin, name },
            value,
        })
    }
}

impl UnsavedConfig {
    pub fn text(&self) -> Result<String, ConfigFileError> {
        match &self.content {
            Content::Written(source) => Ok(source.to_string()),
            Content::Value(value) => write(checked_name(&self.file.name)?.1, value),
        }
    }
}

impl PluginConfigs {
    #[must_use]
    pub fn is_config_name(name: &str) -> bool {
        name.contains('.') && checked_name(name).is_ok()
    }

    #[must_use]
    pub fn changes(&self) -> ConfigChanges {
        ConfigChanges(self.0.subscribe())
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.0.borrow().revision
    }

    pub fn replace(&self, read: Vec<ReadConfig>, since: u64) {
        self.0.send_if_modified(|kept| {
            kept.warned.clear();
            kept.files
                .retain(|_, config| !config.is_saved || config.revision > since);
            for ReadConfig { file, value } in read {
                if kept.files.contains_key(&file) {
                    continue;
                }
                kept.revision += 1;
                let config = KeptConfig {
                    size: size(&value),
                    value: Arc::new(value),
                    source: None,
                    revision: kept.revision,
                    is_saved: true,
                };
                kept.files.insert(file, config);
            }
            false
        });
    }

    #[must_use]
    pub fn has_unsaved(&self) -> bool {
        let kept = self.0.borrow();
        kept.files.values().any(|config| !config.is_saved)
    }

    #[must_use]
    pub fn unsaved(&self) -> Vec<UnsavedConfig> {
        let kept = self.0.borrow();
        let unsaved = kept.files.iter().filter(|(_, config)| !config.is_saved);
        let unsaved = unsaved.map(|(file, config)| UnsavedConfig {
            file: file.clone(),
            content: config.source.as_ref().map_or_else(
                || Content::Value(Arc::clone(&config.value)),
                |source| Content::Written(Arc::clone(source)),
            ),
            revision: config.revision,
        });
        unsaved.collect()
    }

    pub fn mark_saved(&self, saved: &UnsavedConfig) {
        self.0.send_if_modified(|kept| {
            if let Some(config) = kept.files.get_mut(&saved.file)
                && config.revision == saved.revision
            {
                config.is_saved = true;
            }
            false
        });
    }

    #[must_use]
    pub fn value(&self, plugin: &str, name: &str, path: &str) -> Option<ConfigValue> {
        let place = ConfigPlace {
            file: name.to_owned(),
            path: path.to_owned(),
        };
        self.look(plugin, &place, ConfigValue::clone)
    }

    pub(crate) fn names(&self, plugin: &str, place: &ConfigPlace) -> Vec<String> {
        let names = |value: &ConfigValue| match value {
            ConfigValue::Table(entries) => entries.iter().map(|(name, _)| name.clone()).collect(),
            _ => Vec::new(),
        };
        self.look(plugin, place, names).unwrap_or_default()
    }

    pub(crate) fn look<T>(
        &self,
        plugin: &str,
        place: &ConfigPlace,
        see: impl FnOnce(&ConfigValue) -> T,
    ) -> Option<T> {
        let looked = || {
            let (name, _) = checked_name(&place.file)?;
            let steps = steps(&place.path)?;
            let plugin = plugin.to_owned();
            let file = ConfigFile { plugin, name };
            let value = self
                .0
                .borrow()
                .files
                .get(&file)
                .map(|it| Arc::clone(&it.value));
            let value = value.as_deref();
            let found = value.and_then(|value| steps.into_iter().try_fold(value, child));
            Ok::<_, ConfigFileError>(found.map(see))
        };
        match looked() {
            Ok(found) => found,
            Err(err) => {
                self.warn(plugin, &place.file, &err);
                None
            }
        }
    }

    pub fn start(&self, plugin: &str, name: &str, source: &str) {
        let started = checked_name(name).and_then(|(name, format)| {
            let plugin = plugin.to_owned();
            let file = ConfigFile { plugin, name };
            if self.0.borrow().files.contains_key(&file) {
                return Ok(());
            }
            let value = parse(format, source)?;
            let size = size(&value);
            self.edit(file, |config| {
                if config.revision == 0 {
                    config.value = Arc::new(value);
                    config.source = Some(source.into());
                    config.size = size;
                }
                Ok(())
            })
        });
        if let Err(err) = started {
            self.warn(plugin, name, &err);
        }
    }

    pub fn change(&self, plugin: &str, place: &ConfigPlace, value: Option<ConfigValue>) {
        let changed = checked_name(&place.file).and_then(|(name, _)| {
            let steps = steps(&place.path)?;
            let plugin = plugin.to_owned();
            let file = ConfigFile { plugin, name };
            if value.is_none() && !self.0.borrow().files.contains_key(&file) {
                return Ok(());
            }
            self.edit(file, |config| {
                let mut parts = steps.iter();
                let old = parts.try_fold(&*config.value, |value, step| child(value, step));
                let kept = config.size.saturating_sub(old.map_or(0, size));
                let Some(value) = value else {
                    take(Arc::make_mut(&mut config.value), &steps);
                    config.size = kept.max(NODE_BYTES);
                    config.source = None;
                    return Ok(());
                };
                let size = kept + size(&value) + place.path.len() + NODE_BYTES;
                if size > MAX_CONFIG_FILE_BYTES {
                    return Err(ConfigFileError::TooLarge);
                }
                check_place(&config.value, &steps, &value)?;
                put(Arc::make_mut(&mut config.value), &steps, value);
                config.size = size;
                config.source = None;
                Ok(())
            })
        });
        if let Err(err) = changed {
            self.warn(plugin, &place.file, &err);
        }
    }

    fn edit(
        &self,
        file: ConfigFile,
        edit: impl FnOnce(&mut KeptConfig) -> Result<(), ConfigFileError>,
    ) -> Result<(), ConfigFileError> {
        let mut result = Ok(());
        self.0.send_if_modified(|kept| {
            let is_new = !kept.files.contains_key(&file);
            let owned = kept.files.keys().filter(|kept| kept.plugin == file.plugin);
            if is_new && owned.count() >= MAX_CONFIG_FILES {
                result = Err(ConfigFileError::TooManyFiles);
                return false;
            }
            let config = kept
                .files
                .entry(file.clone())
                .or_insert_with(|| KeptConfig {
                    value: Arc::new(ConfigValue::Table(Vec::new())),
                    source: None,
                    size: NODE_BYTES,
                    revision: 0,
                    is_saved: false,
                });
            result = edit(config);
            if result.is_err() {
                if is_new {
                    kept.files.remove(&file);
                }
                return false;
            }
            kept.revision += 1;
            config.revision = kept.revision;
            config.is_saved = false;
            true
        });
        result
    }

    pub(crate) fn warn(&self, plugin: &str, name: &str, err: &ConfigFileError) {
        let told = err.to_string();
        self.0.send_if_modified(|kept| {
            if kept.warned.insert((plugin.to_owned(), told.clone())) {
                let name: String = name.chars().take(MAX_CONFIG_NAME_BYTES).collect();
                tracing::warn!(plugin, file = ?name, "a config file was not used: {told}");
            }
            false
        });
    }
}

fn checked_name(name: &str) -> Result<(String, Format), ConfigFileError> {
    let (stem, end) = name.split_once('.').unwrap_or((name, "toml"));
    let format = match end {
        "toml" => Format::Toml,
        "json" => Format::Json,
        "yml" | "yaml" => Format::Yaml,
        _ => return Err(ConfigFileError::InvalidName),
    };
    let is_plain = |byte: u8| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
    };
    if !(1..=MAX_CONFIG_NAME_BYTES).contains(&stem.len()) || !stem.bytes().all(is_plain) {
        return Err(ConfigFileError::InvalidName);
    }
    if stem == OPTIONS_NAME {
        return Err(ConfigFileError::ReservedName);
    }
    Ok((format!("{stem}.{end}"), format))
}

fn steps(path: &str) -> Result<Vec<&str>, ConfigFileError> {
    if path == NO_PATH {
        return Ok(Vec::new());
    }
    let steps: Vec<&str> = path.split('.').collect();
    let is_valid = path.len() <= MAX_CONFIG_PATH_BYTES
        && steps.len() <= MAX_CONFIG_DEPTH
        && steps.iter().all(|step| !step.is_empty());
    is_valid
        .then_some(steps)
        .ok_or(ConfigFileError::InvalidPath)
}

fn child<'a>(value: &'a ConfigValue, step: &str) -> Option<&'a ConfigValue> {
    match value {
        ConfigValue::Table(entries) => {
            let mut entries = entries.iter();
            entries
                .find(|(name, _)| name == step)
                .map(|(_, value)| value)
        }
        ConfigValue::List(values) => values.get(step.parse::<usize>().ok()?),
        _ => None,
    }
}

fn check_place(
    root: &ConfigValue,
    steps: &[&str],
    value: &ConfigValue,
) -> Result<(), ConfigFileError> {
    if steps.is_empty() && !matches!(value, ConfigValue::Table(_)) {
        return Err(ConfigFileError::NotATable);
    }
    if depth(value) + steps.len() > MAX_CONFIG_DEPTH {
        return Err(ConfigFileError::InvalidValue);
    }
    let mut place = root;
    for step in steps {
        match child(place, step) {
            Some(found) => place = found,
            None if matches!(place, ConfigValue::List(_)) => {
                return Err(ConfigFileError::InvalidPath);
            }
            None => break,
        }
    }
    Ok(())
}

fn put(place: &mut ConfigValue, steps: &[&str], value: ConfigValue) {
    let Some((step, rest)) = steps.split_first() else {
        *place = value;
        return;
    };
    if let ConfigValue::List(values) = place {
        let index = step.parse::<usize>().ok();
        if let Some(found) = index.and_then(|index| values.get_mut(index)) {
            put(found, rest, value);
        }
        return;
    }
    let mut entries = match std::mem::take(place) {
        ConfigValue::Table(entries) => entries,
        _ => Vec::new(),
    };
    match entries.iter_mut().find(|(name, _)| name == step) {
        Some((_, found)) => put(found, rest, value),
        None => {
            let mut added = ConfigValue::Empty;
            put(&mut added, rest, value);
            entries.push(((*step).to_owned(), added));
        }
    }
    *place = ConfigValue::Table(entries);
}

fn take(place: &mut ConfigValue, steps: &[&str]) {
    let Some((step, rest)) = steps.split_first() else {
        *place = ConfigValue::Table(Vec::new());
        return;
    };
    match place {
        ConfigValue::Table(entries) => {
            let index = entries.iter().position(|(name, _)| name == step);
            match index {
                Some(index) if rest.is_empty() => drop(entries.remove(index)),
                Some(index) => take(&mut entries[index].1, rest),
                None => {}
            }
        }
        ConfigValue::List(values) => match step.parse::<usize>() {
            Ok(index) if index < values.len() && rest.is_empty() => drop(values.remove(index)),
            Ok(index) if index < values.len() => take(&mut values[index], rest),
            _ => {}
        },
        _ => {}
    }
}

fn size(value: &ConfigValue) -> usize {
    let content = match value {
        ConfigValue::Text(text) => text.len(),
        ConfigValue::List(values) => values.iter().map(size).sum(),
        ConfigValue::Table(entries) => {
            let sizes = entries.iter().map(|(name, value)| name.len() + size(value));
            sizes.sum()
        }
        _ => 0,
    };
    NODE_BYTES + content
}

fn depth(value: &ConfigValue) -> usize {
    match value {
        ConfigValue::List(values) => 1 + values.iter().map(depth).max().unwrap_or(0),
        ConfigValue::Table(entries) => {
            let depths = entries.iter().map(|(_, value)| depth(value));
            1 + depths.max().unwrap_or(0)
        }
        _ => 0,
    }
}

fn parse(format: Format, source: &str) -> Result<ConfigValue, ConfigFileError> {
    if source.len() > MAX_CONFIG_FILE_BYTES {
        return Err(ConfigFileError::TooLarge);
    }
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if source.trim().is_empty() {
        return Ok(ConfigValue::Table(Vec::new()));
    }
    let wrong = |err: &dyn std::fmt::Display| ConfigFileError::Syntax(err.to_string());
    let value: ConfigValue = match format {
        Format::Toml => toml::from_str(source).map_err(|err| wrong(&err))?,
        Format::Json => serde_json::from_str(source).map_err(|err| wrong(&err))?,
        Format::Yaml => {
            let options = serde_saphyr::options! {
                alias_limits: serde_saphyr::alias_limits! {
                    max_total_replayed_events: MAX_REPEATED_VALUES,
                },
            };
            serde_saphyr::from_str_with_options(source, options).map_err(|err| wrong(&err))?
        }
    };
    match value {
        ConfigValue::Empty => Ok(ConfigValue::Table(Vec::new())),
        ConfigValue::Table(_) if depth(&value) > MAX_CONFIG_DEPTH => {
            Err(ConfigFileError::InvalidValue)
        }
        ConfigValue::Table(_) => Ok(value),
        _ => Err(ConfigFileError::NotATable),
    }
}

fn write(format: Format, value: &ConfigValue) -> Result<String, ConfigFileError> {
    let wrong = |err: &dyn std::fmt::Display| ConfigFileError::Unwritable(err.to_string());
    match format {
        Format::Toml => toml::to_string(&without_empty(value)).map_err(|err| wrong(&err)),
        Format::Json => serde_json::to_string_pretty(value)
            .map(|text| text + "\n")
            .map_err(|err| wrong(&err)),
        Format::Yaml => serde_saphyr::to_string(value).map_err(|err| wrong(&err)),
    }
}

fn without_empty(value: &ConfigValue) -> ConfigValue {
    let is_present = |value: &&ConfigValue| **value != ConfigValue::Empty;
    match value {
        ConfigValue::List(values) => {
            let values = values.iter().filter(is_present).map(without_empty);
            ConfigValue::List(values.collect())
        }
        ConfigValue::Table(entries) => {
            let entries = entries.iter().filter(|(_, value)| is_present(&value));
            let entries = entries.map(|(name, value)| (name.clone(), without_empty(value)));
            ConfigValue::Table(entries.collect())
        }
        _ => value.clone(),
    }
}
