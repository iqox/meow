use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use meow_command::{Access, Command, Parameter, ParameterKind};
use meow_contract::{
    Blueprint, COMMAND, EVENT, EXPORT_PREFIX, Happening, Kind, OPTIONS, OptionEntry, OptionValue,
    Order, Question, Reply, Verdict,
};
use meow_player::MAX_PACK_BYTES;
use thiserror::Error;
use wasmi::{Config, Engine, Module};

use crate::configs::PluginConfigs;
use crate::options::{OptionError, format_toml, hash_fingerprint, parse_options, validate_entries};
use crate::sandbox::{Sandbox, Server};
use crate::setup::{PluginSetup, extract_pack, run_prepare};

pub const MAX_PLUGIN_BYTES: usize = 16 * 1_024 * 1_024;
const MAX_PACK_SECTION_OVERHEAD: usize = 1_024;
pub const MAX_PLUGIN_FILE_BYTES: usize =
    MAX_PLUGIN_BYTES + MAX_PACK_BYTES + MAX_PACK_SECTION_OVERHEAD;
const PREPARE_EVENT: &str = "prepare";
const EVENTS: [&str; 58] = [
    "start",
    "join",
    "leave",
    "chat",
    "break_block",
    "place_block",
    "click_block",
    "drop_item",
    "hurt",
    "moved",
    "death",
    "respawn",
    "use_item",
    "release_item",
    "consume",
    "click_player",
    "projectile_hit",
    PREPARE_EVENT,
    "tick",
    "swing",
    "was_hurt",
    "dying",
    "jump",
    "land",
    "sneak",
    "hold_slot",
    "broke_block",
    "placed_block",
    "pick_up_item",
    "picked_up",
    "craft",
    "move_items",
    "told",
    "copy_failed",
    "scene_ended",
    "wrote_sign",
    "touched",
    "join_message",
    "leave_message",
    "chat_format",
    "death_message",
    "sprint",
    "swim",
    "glide",
    "fly",
    "change_mode",
    "open_container",
    "close_container",
    "run_command",
    "throw_projectile",
    "explosion",
    "teleport",
    "sleep",
    "wake",
    "effect_added",
    "effect_ended",
    "healed",
    "level_changed",
];

pub const MAX_COMMANDS: usize = 256;
const MAX_COMMAND_PARAMETERS: usize = 32;
const MAX_COMMAND_TEXT_BYTES: usize = 256;
const MAX_CHOICES: usize = 256;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("it is larger than {MAX_PLUGIN_BYTES} bytes")]
    TooLarge,
    #[error("it has no events nor commands")]
    Empty,
    #[error("it needs another version of meow: `{0}` is not known here")]
    OtherVersion(String),
    #[error("it worked too much in one tick")]
    Stuck,
    #[error("it stopped: {0}")]
    Stopped(String),
    #[error(
        "it sent a message that this meow does not know, so it may need a newer version of meow"
    )]
    UnknownMessage,
    #[error("it has more than {MAX_COMMANDS} commands")]
    TooManyCommands,
    #[error("its command `{0}` has texts that are too long or too many parameters")]
    InvalidCommand(String),
    #[error("its options are not valid: {0}")]
    InvalidOptions(String),
    #[error("`{plugin}` could not add `{item}`: {reason}")]
    InvalidContent {
        plugin: String,
        item: String,
        reason: String,
    },
    #[error("the resource pack of `{plugin}` cannot be used: {reason}")]
    InvalidPack { plugin: String, reason: String },
    #[error("the server has to be opened again for `{0}`")]
    NeedsRestart(String),
    #[error(transparent)]
    Sandbox(#[from] wasmi::Error),
}

#[derive(Clone)]
pub struct Plugin(pub(crate) Arc<Loaded>);

pub(crate) struct Compiled {
    pub(crate) name: String,
    pub(crate) code_fingerprint: u64,
    pub(crate) engine: Engine,
    pub(crate) code: Module,
    pub(crate) events: BTreeSet<&'static str>,
    pub(crate) commands: Vec<Command>,
    pub(crate) options: Vec<OptionEntry>,
    pub(crate) setup: PluginSetup,
}

pub(crate) struct Loaded {
    pub(crate) compiled: Arc<Compiled>,
    pub(crate) fingerprint: u64,
    pub(crate) option_values: Option<Vec<(String, OptionValue)>>,
    pub(crate) configs: PluginConfigs,
}

struct Nobody;

impl Server for Nobody {
    fn obey(&mut self, _: Order) {}

    fn answer(&mut self, _: Question) -> Reply {
        Reply::Nothing
    }
}

impl Plugin {
    pub fn load(name: &str, code: &[u8]) -> Result<Self, PluginError> {
        if code.len() > MAX_PLUGIN_FILE_BYTES {
            return Err(PluginError::TooLarge);
        }
        let (pack, pack_len) = extract_pack(name, code)?;
        if code.len() - pack_len > MAX_PLUGIN_BYTES {
            return Err(PluginError::TooLarge);
        }
        let mut hasher = DefaultHasher::new();
        code.hash(&mut hasher);
        let code_fingerprint = hasher.finish();
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let code = Module::new(&engine, code)?;
        let mut events = BTreeSet::new();
        let mut named = Vec::new();
        let mut has_options = false;
        for export in code.exports() {
            let export = export.name();
            let Some(own) = export.strip_prefix(EXPORT_PREFIX) else {
                if export.starts_with("xo") {
                    return Err(PluginError::OtherVersion(export.to_owned()));
                }
                continue;
            };
            if own == OPTIONS {
                has_options = true;
                continue;
            }
            if let Some(command) = own.strip_prefix(COMMAND) {
                named.push((export.to_owned(), command.to_owned()));
                continue;
            }
            let event = own.strip_prefix(EVENT);
            let known = event.and_then(|event| EVENTS.into_iter().find(|known| *known == event));
            events.insert(known.ok_or_else(|| PluginError::OtherVersion(export.to_owned()))?);
        }
        if events.is_empty() && named.is_empty() && pack.is_none() {
            return Err(PluginError::Empty);
        }
        if named.len() > MAX_COMMANDS {
            return Err(PluginError::TooManyCommands);
        }
        let mut sandbox = Sandbox::open(&engine, &code, name)?;
        let mut commands = Vec::new();
        for (export, command) in named {
            let entry = sandbox.entry(&export)?;
            match sandbox.call(entry, &Happening::Describe, &mut Nobody)? {
                Verdict::Blueprint(blueprint) if is_short(&command, &blueprint) => {
                    commands.push(build(&command, blueprint));
                }
                Verdict::Blueprint(_) => {
                    let shown = command.chars().take(MAX_COMMAND_TEXT_BYTES).collect();
                    return Err(PluginError::InvalidCommand(shown));
                }
                _ => return Err(PluginError::UnknownMessage),
            }
        }
        let options = if has_options {
            let entry = sandbox.entry(&format!("{EXPORT_PREFIX}{OPTIONS}"))?;
            match sandbox.call(entry, &Happening::Describe, &mut Nobody)? {
                Verdict::Options(entries) => {
                    validate_entries(entries).map_err(PluginError::InvalidOptions)?
                }
                _ => return Err(PluginError::UnknownMessage),
            }
        } else {
            Vec::new()
        };
        let setup = if events.contains(PREPARE_EVENT) {
            let export = format!("{EXPORT_PREFIX}{EVENT}{PREPARE_EVENT}");
            run_prepare(&mut sandbox, name, &export, pack)?
        } else {
            PluginSetup::with_pack(pack)
        };
        let default_pairs: Vec<(&str, &OptionValue)> = options
            .iter()
            .map(|entry| (entry.name.as_str(), &entry.default))
            .collect();
        let fingerprint = hash_fingerprint(code_fingerprint, &default_pairs);
        let compiled = Arc::new(Compiled {
            name: name.to_owned(),
            code_fingerprint,
            engine,
            code,
            events,
            commands,
            options,
            setup,
        });
        Ok(Self(Arc::new(Loaded {
            compiled,
            fingerprint,
            option_values: None,
            configs: PluginConfigs::default(),
        })))
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.0.compiled.name
    }

    #[must_use]
    pub fn commands(&self) -> &[Command] {
        &self.0.compiled.commands
    }

    #[must_use]
    pub fn has_options(&self) -> bool {
        !self.0.compiled.options.is_empty()
    }

    #[must_use]
    pub fn has_setup(&self) -> bool {
        !self.0.compiled.setup.is_empty()
    }

    #[must_use]
    pub fn same_setup(&self, other: &Self) -> bool {
        self.0.compiled.setup.same(&other.0.compiled.setup)
    }

    pub(crate) fn setup(&self) -> &PluginSetup {
        &self.0.compiled.setup
    }

    #[must_use]
    pub fn default_options(&self) -> Option<String> {
        self.has_options()
            .then(|| format_toml(&self.0.compiled.options))
    }

    pub fn with_options(&self, written: &str) -> Result<Self, OptionError> {
        let compiled = &self.0.compiled;
        let values = parse_options(&compiled.name, &compiled.options, written)?;
        let pairs: Vec<(&str, &OptionValue)> = values
            .iter()
            .map(|(name, value)| (name.as_str(), value))
            .collect();
        let fingerprint = hash_fingerprint(compiled.code_fingerprint, &pairs);
        Ok(Self(Arc::new(Loaded {
            compiled: Arc::clone(compiled),
            fingerprint,
            option_values: Some(values),
            configs: self.0.configs.clone(),
        })))
    }

    #[must_use]
    pub fn with_configs(&self, configs: PluginConfigs) -> Self {
        Self(Arc::new(Loaded {
            compiled: Arc::clone(&self.0.compiled),
            fingerprint: self.0.fingerprint,
            option_values: self.0.option_values.clone(),
            configs,
        }))
    }
}

fn is_short(name: &str, blueprint: &Blueprint) -> bool {
    let names = blueprint
        .parameters
        .iter()
        .map(|parameter| &*parameter.name);
    let mut texts = names.chain([name, &blueprint.description]);
    blueprint.parameters.len() <= MAX_COMMAND_PARAMETERS
        && texts.all(|text| text.len() <= MAX_COMMAND_TEXT_BYTES)
        && blueprint.parameters.iter().all(has_valid_choices)
}

fn has_valid_choices(parameter: &meow_contract::Parameter) -> bool {
    let Kind::Choice(choices) = &parameter.kind else {
        return true;
    };
    let is_valid = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_');
    let is_name = |choice: &String| {
        (1..=MAX_COMMAND_TEXT_BYTES).contains(&choice.len()) && choice.bytes().all(is_valid)
    };
    let different: BTreeSet<&String> = choices.iter().collect();
    (1..=MAX_CHOICES).contains(&choices.len())
        && different.len() == choices.len()
        && choices.iter().all(is_name)
}

fn lasting(text: &str) -> &'static str {
    String::leak(text.to_owned())
}

fn build(name: &str, blueprint: Blueprint) -> Command {
    let name = name.replace('_', "-");
    let kind = |parameter: &str, kind| match kind {
        Kind::Integer { min, max } => ParameterKind::Integer(min..=max),
        Kind::Decimal => ParameterKind::Decimal,
        Kind::Player => ParameterKind::Player,
        Kind::Word => ParameterKind::Word,
        Kind::Bool => ParameterKind::Choice {
            name: "Boolean",
            values: &["true", "false"],
        },
        Kind::Choice(choices) => {
            let choices: Vec<&str> = choices.iter().map(|choice| lasting(choice)).collect();
            ParameterKind::Choice {
                name: lasting(&format!("{name}-{parameter}")),
                values: Vec::leak(choices),
            }
        }
    };
    let parameters = blueprint.parameters.into_iter().map(|parameter| Parameter {
        name: lasting(&parameter.name),
        kind: kind(&parameter.name, parameter.kind),
        is_optional: parameter.is_optional,
    });
    Command {
        name: lasting(&name),
        aliases: &[],
        description: lasting(&blueprint.description),
        access: if blueprint.for_operators {
            Access::Operator
        } else {
            Access::Player
        },
        overloads: vec![parameters.collect()],
    }
}
