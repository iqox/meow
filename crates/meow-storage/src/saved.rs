use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{fs, io};

use meow_config::WorldName;
use meow_player::{
    AccountKey, Change, ChangeAnswer, DataValue, KeptValue, Ledger, LedgerError, MemoryLedger,
    Owner, ReadAnswer, Standing,
};
use serde::Deserialize;
use toml::Value;

use crate::old_data::read_old_data;
use crate::{StorageError, private_file};

const SAVED_FOLDER: &str = "saved";
const EXTENSION: &str = "toml";
const HEADER: &str = "# The server writes this file. Stop it before you edit the values.\n";
const RESERVED_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];
const RESERVED_PORTS: [&str; 2] = ["com", "lpt"];

pub struct SavedData {
    folder: PathBuf,
    ledger: MemoryLedger,
    changed: BTreeSet<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct StoredKey {
    server: Option<StoredEntry>,
    players: BTreeMap<String, StoredEntry>,
    offline_players: BTreeMap<String, StoredEntry>,
    worlds: BTreeMap<String, StoredEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredEntry {
    value: Option<Value>,
    json: Option<String>,
    name: Option<String>,
}

impl SavedData {
    pub fn open(folder: &Path) -> Result<Self, StorageError> {
        let mut data = Self {
            folder: folder.to_owned(),
            ledger: MemoryLedger::new(),
            changed: BTreeSet::new(),
        };
        for plugin in entries(folder)? {
            let Some(name) = plugin.file_name().and_then(|name| decoded(name.to_str()?)) else {
                continue;
            };
            for file in entries(&plugin.join(SAVED_FOLDER))? {
                if file.extension().is_none_or(|end| end != EXTENSION) {
                    continue;
                }
                let Some(key) = file.file_stem().and_then(|key| decoded(key.to_str()?)) else {
                    continue;
                };
                data.read_key(&file, &format!("{name}:{key}"))
                    .map_err(|err| {
                        io::Error::other(format!("{} cannot be read: {err}", file.display()))
                    })?;
            }
        }
        Ok(data)
    }

    pub fn import(&mut self, old_file: &Path) -> Result<usize, StorageError> {
        let old = read_old_data(old_file)?;
        for value in old.values {
            self.changed.insert(value.key.clone());
            self.ledger
                .put(value.owner, &value.key, value.value, value.ranked_name);
        }
        self.save()?;
        Ok(old.unreadable)
    }

    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    #[must_use]
    pub fn has_changes(&self) -> bool {
        !self.changed.is_empty()
    }

    pub fn save(&mut self) -> Result<(), StorageError> {
        while let Some(key) = self.changed.first().cloned() {
            self.write_key(&key)?;
            self.changed.remove(&key);
        }
        Ok(())
    }

    fn read_key(&mut self, file: &Path, key: &str) -> Result<(), LedgerError> {
        let stored: StoredKey = toml::from_str(&fs::read_to_string(file)?)?;
        let mut owners = Vec::new();
        owners.extend(stored.server.map(|entry| (Owner::Server, entry)));
        for (xuid, entry) in stored.players {
            owners.push((Owner::Player(AccountKey::Xuid(xuid)), entry));
        }
        for (uuid, entry) in stored.offline_players {
            let id = parse_uuid(&uuid).ok_or_else(|| format!("`{uuid}` is not a player"))?;
            owners.push((Owner::Player(AccountKey::Uuid(id)), entry));
        }
        for (world, entry) in stored.worlds {
            owners.push((Owner::World(WorldName::parse(&world)?), entry));
        }
        for (owner, entry) in owners {
            let value = match (entry.value, entry.json) {
                (Some(Value::Integer(number)), None) => DataValue::Number(number),
                (Some(Value::String(words)), None) => DataValue::Words(words),
                (Some(Value::Boolean(is_true)), None) => DataValue::Record(is_true.to_string()),
                (None, Some(json)) => DataValue::Record(json),
                _ => return Err("a value must be a whole number, a text, true, or false".into()),
            };
            self.ledger.put(owner, key, value, entry.name);
        }
        Ok(())
    }

    fn write_key(&self, key: &str) -> Result<(), io::Error> {
        let (plugin, name) = key.split_once(':').unwrap_or((key, key));
        let folder = self.folder.join(plugin_folder(plugin)).join(SAVED_FOLDER);
        let file = folder.join(format!("{}.{EXTENSION}", encoded(name)));
        let mut values = self.ledger.values_of(key).peekable();
        if values.peek().is_none() {
            return match fs::remove_file(&file) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
                _ => Ok(()),
            };
        }
        fs::create_dir_all(&folder)?;
        private_file::write(&file, written(values).as_bytes())
    }
}

impl Drop for SavedData {
    fn drop(&mut self) {
        let _ = self.save();
    }
}

impl Ledger for SavedData {
    fn read(&mut self, wanted: &[(Owner, String)]) -> Result<Vec<ReadAnswer>, LedgerError> {
        self.ledger.read(wanted)
    }

    fn change(&mut self, changes: &[Change]) -> Result<Vec<ChangeAnswer>, LedgerError> {
        let answers = self.ledger.change(changes)?;
        for (change, answer) in changes.iter().zip(&answers) {
            if answer.is_ok() {
                let steps = change.steps().unwrap_or_default();
                self.changed
                    .extend(steps.iter().map(|step| step.key.clone()));
            }
        }
        Ok(answers)
    }

    fn top(&mut self, key: &str, count: u8) -> Result<Vec<Standing>, LedgerError> {
        self.ledger.top(key, count)
    }
}

fn written<'a>(values: impl Iterator<Item = (&'a Owner, &'a KeptValue)>) -> String {
    let mut tables: BTreeMap<&str, String> = BTreeMap::new();
    for (owner, kept) in values {
        let (table, name) = match owner {
            Owner::Server => ("server", None),
            Owner::Player(AccountKey::Xuid(xuid)) => ("players", Some(xuid.clone())),
            Owner::Player(AccountKey::Uuid(uuid)) => {
                let id = format!("{:032x}", u128::from_be_bytes(*uuid));
                ("offline_players", Some(id))
            }
            Owner::World(world) => ("worlds", Some(world.as_str().to_owned())),
        };
        let value = match &kept.stored.value {
            DataValue::Number(number) => format!("value = {number}"),
            DataValue::Words(words) => format!("value = {}", quoted(words)),
            DataValue::Record(json) if matches!(json.as_str(), "true" | "false") => {
                format!("value = {json}")
            }
            DataValue::Record(json) => format!("json = {}", quoted(json)),
        };
        let ranked = kept.ranked_name.as_ref();
        let ranked = ranked.map(|name| format!("name = {}", quoted(name)));
        let lines = tables.entry(table).or_default();
        let _ = match (name, ranked) {
            (None, None) => writeln!(lines, "{value}"),
            (None, Some(ranked)) => writeln!(lines, "{value}\n{ranked}"),
            (Some(name), None) => writeln!(lines, "{} = {{ {value} }}", quoted(&name)),
            (Some(name), Some(ranked)) => {
                writeln!(lines, "{} = {{ {value}, {ranked} }}", quoted(&name))
            }
        };
    }
    let mut source = HEADER.to_owned();
    for (table, lines) in tables {
        let _ = write!(source, "\n[{table}]\n{lines}");
    }
    source
}

fn quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for letter in text.chars() {
        match letter {
            '"' | '\\' => quoted.extend(['\\', letter]),
            _ if letter.is_control() => {
                let _ = write!(quoted, "\\u{:04X}", u32::from(letter));
            }
            _ => quoted.push(letter),
        }
    }
    quoted.push('"');
    quoted
}

fn parse_uuid(text: &str) -> Option<[u8; 16]> {
    let is_hex = text.len() == 32 && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    let id = u128::from_str_radix(text, 16).ok().filter(|_| is_hex)?;
    Some(id.to_be_bytes())
}

#[must_use]
pub fn plugin_folder(name: &str) -> String {
    encoded(name)
}

fn encoded(name: &str) -> String {
    let is_reserved = RESERVED_NAMES.contains(&name)
        || RESERVED_PORTS
            .iter()
            .any(|port| name.strip_prefix(port).is_some_and(|rest| rest.len() == 1));
    let mut encoded = String::with_capacity(name.len());
    for (position, byte) in name.bytes().enumerate() {
        let is_plain =
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_');
        if is_plain && !(is_reserved && position == 0) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02x}");
        }
    }
    encoded
}

fn decoded(name: &str) -> Option<String> {
    let mut parts = name.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        bytes.push(u8::from_str_radix(part.get(..2)?, 16).ok()?);
        bytes.extend_from_slice(part.get(2..)?.as_bytes());
    }
    let decoded = String::from_utf8(bytes).ok()?;
    (encoded(&decoded) == name).then_some(decoded)
}

fn entries(folder: &Path) -> Result<Vec<PathBuf>, io::Error> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(Vec::new());
        }
        Err(err) => return Err(err),
    };
    let paths: Result<Vec<PathBuf>, io::Error> = entries.map(|entry| Ok(entry?.path())).collect();
    let mut paths = paths?;
    paths.sort_unstable();
    Ok(paths)
}
