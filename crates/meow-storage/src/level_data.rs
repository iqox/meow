use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use bytes::BytesMut;
use meow_binary::{DecodeError, Reader, Writer};
use meow_nbt::{NbtEncoding, NbtError, NbtTag};
use meow_world::{MAX_Y, MIN_Y};
use serde_json::{Value, json};

use crate::database_file::{sync_folder, write_synced};

pub const MAX_LEVEL_DATA_BYTES: u64 = 4 * 1024 * 1024;
pub(crate) const DEFAULT_FLAT_LAYERS: [&str; 4] = [
    "minecraft:bedrock",
    "minecraft:dirt",
    "minecraft:dirt",
    "minecraft:grass_block",
];

const STORAGE_VERSION: i32 = 10;
const NETWORK_VERSION: i32 = 2259;
const INVENTORY_VERSION: &str = "1.26.70";
const CLIENT_VERSION: [i32; 5] = [1, 26, 70, 0, 0];
const INFINITE_GENERATOR: i32 = 1;
const FLAT_GENERATOR: i32 = 2;
const CURRENT_HEIGHTS: &str = "version.post_1_18";
pub(crate) const LEVEL_FILE: &str = "level.dat";
pub(crate) const OLD_LEVEL_FILE: &str = "level.dat_old";
pub(crate) const NEW_LEVEL_FILE: &str = "level.dat.new";
pub(crate) const NAME_FILE: &str = "levelname.txt";
pub(crate) const NEW_NAME_FILE: &str = "levelname.txt.new";

#[derive(Debug, thiserror::Error)]
pub enum LevelDataError {
    #[error("cannot read level.dat: {0}")]
    File(#[from] io::Error),
    #[error("level.dat is larger than the limit")]
    TooLarge,
    #[error("level.dat is damaged: {0}")]
    Truncated(#[from] DecodeError),
    #[error("level.dat is damaged: {0}")]
    Nbt(#[from] NbtError),
    #[error("level.dat has no field `{0}` of the expected type")]
    MissingField(&'static str),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LevelData {
    pub name: String,
    pub spawn: [i32; 3],
    pub layers: Vec<String>,
    pub time: i64,
    pub daylight_cycle: bool,
}

impl LevelData {
    pub fn decode(bytes: &[u8]) -> Result<Self, LevelDataError> {
        let root = decode_root(bytes)?;
        decode_from_root(&root)
    }
}

pub(crate) struct KeptLevel {
    pub(crate) data: LevelData,
    pub(crate) compound: BTreeMap<String, NbtTag>,
    pub(crate) bytes: Vec<u8>,
}

impl KeptLevel {
    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Result<Self, LevelDataError> {
        let root = decode_root(&bytes)?;
        let data = decode_from_root(&root)?;
        let NbtTag::Compound(compound) = root else {
            return Err(LevelDataError::Nbt(NbtError::RootNotCompound(
                root.tag_id(),
            )));
        };
        Ok(Self {
            data,
            compound,
            bytes,
        })
    }

    pub(crate) fn create(
        level: &LevelData,
        seed: u64,
        flat_layers: Option<&[String]>,
    ) -> Result<Self, LevelDataError> {
        let version_list = || NbtTag::List(CLIENT_VERSION.map(NbtTag::Int).to_vec());
        let generator = if flat_layers.is_some() {
            FLAT_GENERATOR
        } else {
            INFINITE_GENERATOR
        };
        let mut compound = BTreeMap::from([
            ("StorageVersion".to_owned(), NbtTag::Int(STORAGE_VERSION)),
            ("NetworkVersion".to_owned(), NbtTag::Int(NETWORK_VERSION)),
            ("LevelName".to_owned(), NbtTag::String(level.name.clone())),
            ("SpawnX".to_owned(), NbtTag::Int(level.spawn[0])),
            ("SpawnY".to_owned(), NbtTag::Int(level.spawn[1])),
            ("SpawnZ".to_owned(), NbtTag::Int(level.spawn[2])),
            ("Time".to_owned(), NbtTag::Long(level.time)),
            ("RandomSeed".to_owned(), NbtTag::Long(seed.cast_signed())),
            ("Generator".to_owned(), NbtTag::Int(generator)),
            ("GameType".to_owned(), NbtTag::Int(0)),
            ("Difficulty".to_owned(), NbtTag::Int(1)),
            ("LastPlayed".to_owned(), NbtTag::Long(0)),
            ("lastOpenedWithVersion".to_owned(), version_list()),
            ("MinimumCompatibleClientVersion".to_owned(), version_list()),
            (
                "InventoryVersion".to_owned(),
                NbtTag::String(INVENTORY_VERSION.to_owned()),
            ),
            (
                "dodaylightcycle".to_owned(),
                NbtTag::Byte(i8::from(level.daylight_cycle)),
            ),
        ]);
        if let Some(layers) = flat_layers {
            compound.insert(
                "FlatWorldLayers".to_owned(),
                NbtTag::String(encode_flat_layers(layers)),
            );
        }
        let (compound, bytes) = encode_compound(compound)?;
        let data = LevelData::decode(&bytes)?;
        Ok(Self {
            data,
            compound,
            bytes,
        })
    }

    pub(crate) fn updated(
        &self,
        time: i64,
        spawn: Option<[i32; 3]>,
        daylight_cycle: bool,
    ) -> Result<Self, LevelDataError> {
        let mut compound = self.compound.clone();
        compound.insert("Time".to_owned(), NbtTag::Long(time));
        compound.insert(
            "dodaylightcycle".to_owned(),
            NbtTag::Byte(i8::from(daylight_cycle)),
        );
        if let Some([x, y, z]) = spawn {
            compound.insert("SpawnX".to_owned(), NbtTag::Int(x));
            compound.insert("SpawnY".to_owned(), NbtTag::Int(y));
            compound.insert("SpawnZ".to_owned(), NbtTag::Int(z));
        }
        let (compound, bytes) = encode_compound(compound)?;
        let data = LevelData {
            time,
            daylight_cycle,
            spawn: spawn.unwrap_or(self.data.spawn),
            ..self.data.clone()
        };
        Ok(Self {
            data,
            compound,
            bytes,
        })
    }
}

pub(crate) fn open_kept_level(folder: &Path) -> Result<(Option<KeptLevel>, bool), LevelDataError> {
    match read_optional_level(&folder.join(LEVEL_FILE)) {
        Ok(Some(bytes)) => match KeptLevel::from_bytes(bytes) {
            Ok(kept) => Ok((Some(kept), false)),
            Err(first_err) => fallback_old(folder, first_err),
        },
        Ok(None) => match read_optional_level(&folder.join(OLD_LEVEL_FILE))? {
            Some(old_bytes) => KeptLevel::from_bytes(old_bytes).map(|kept| (Some(kept), true)),
            None => Ok((None, false)),
        },
        Err(first_err) => fallback_old(folder, first_err),
    }
}

fn fallback_old(
    folder: &Path,
    first_err: LevelDataError,
) -> Result<(Option<KeptLevel>, bool), LevelDataError> {
    match read_optional_level(&folder.join(OLD_LEVEL_FILE)) {
        Ok(Some(old_bytes)) => KeptLevel::from_bytes(old_bytes)
            .map(|kept| (Some(kept), true))
            .map_err(|_| first_err),
        Ok(None) | Err(_) => Err(first_err),
    }
}

pub(crate) fn read_level_data(world: &Path) -> Result<Vec<u8>, LevelDataError> {
    read_optional_level(&world.join(LEVEL_FILE))?
        .ok_or_else(|| LevelDataError::File(io::Error::from(io::ErrorKind::NotFound)))
}

fn read_optional_level(path: &Path) -> Result<Option<Vec<u8>>, LevelDataError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(LevelDataError::File(err)),
    };
    let len = file.metadata()?.len();
    if len > MAX_LEVEL_DATA_BYTES {
        return Err(LevelDataError::TooLarge);
    }
    let cap = usize::try_from(len).map_err(|_| LevelDataError::TooLarge)?;
    let mut bytes = Vec::with_capacity(cap);
    file.take(MAX_LEVEL_DATA_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_LEVEL_DATA_BYTES {
        return Err(LevelDataError::TooLarge);
    }
    Ok(Some(bytes))
}

pub(crate) fn write_level_files(
    folder: &Path,
    bytes: &[u8],
    name: Option<&str>,
    keeps_present: bool,
) -> Result<(), io::Error> {
    let new_level = folder.join(NEW_LEVEL_FILE);
    if let Err(err) = write_synced(&new_level, bytes) {
        let _ = fs::remove_file(&new_level);
        return Err(err);
    }
    let new_name = folder.join(NEW_NAME_FILE);
    if let Some(name) = name
        && let Err(err) = write_synced(&new_name, name.as_bytes())
    {
        let _ = fs::remove_file(&new_level);
        let _ = fs::remove_file(&new_name);
        return Err(err);
    }
    let current = folder.join(LEVEL_FILE);
    if keeps_present
        && let Err(err) = fs::rename(&current, folder.join(OLD_LEVEL_FILE))
        && err.kind() != io::ErrorKind::NotFound
    {
        let _ = fs::remove_file(&new_level);
        let _ = fs::remove_file(&new_name);
        return Err(err);
    }
    fs::rename(&new_level, &current)?;
    if name.is_some() {
        fs::rename(&new_name, folder.join(NAME_FILE))?;
    }
    sync_folder(folder)
}

pub(crate) fn write_fresh_level_files(
    folder: &Path,
    bytes: &[u8],
    name: &str,
) -> Result<(), io::Error> {
    write_synced(&folder.join(LEVEL_FILE), bytes)?;
    write_synced(&folder.join(NAME_FILE), name.as_bytes())?;
    sync_folder(folder)
}

pub(crate) fn cleanup_unfinished_level_files(folder: &Path) {
    let _ = fs::remove_file(folder.join(NEW_LEVEL_FILE));
    let _ = fs::remove_file(folder.join(NEW_NAME_FILE));
}

fn decode_root(bytes: &[u8]) -> Result<NbtTag, LevelDataError> {
    if bytes.len() as u64 > MAX_LEVEL_DATA_BYTES {
        return Err(LevelDataError::TooLarge);
    }
    let mut reader = Reader::new(bytes);
    let _storage_version = reader.read_i32_le()?;
    let _length = reader.read_i32_le()?;
    let (_, root) = meow_nbt::decode(&mut reader, NbtEncoding::LittleEndian)?;
    Ok(root)
}

fn decode_from_root(root: &NbtTag) -> Result<LevelData, LevelDataError> {
    let int = |field| {
        root.get(field)
            .and_then(NbtTag::as_i32)
            .ok_or(LevelDataError::MissingField(field))
    };
    let text = |field| root.get(field).and_then(NbtTag::as_str);
    let layers = text("FlatWorldLayers")
        .filter(|_| int("Generator").is_ok_and(|generator| generator == FLAT_GENERATOR))
        .and_then(flat_layers);
    Ok(LevelData {
        name: text("LevelName")
            .ok_or(LevelDataError::MissingField("LevelName"))?
            .to_owned(),
        spawn: [int("SpawnX")?, int("SpawnY")?, int("SpawnZ")?],
        layers: layers.unwrap_or_default(),
        time: root.get("Time").and_then(NbtTag::as_i64).unwrap_or(0),
        daylight_cycle: root.get("dodaylightcycle").and_then(NbtTag::as_i8) != Some(0),
    })
}

fn encode_compound(
    compound: BTreeMap<String, NbtTag>,
) -> Result<(BTreeMap<String, NbtTag>, Vec<u8>), LevelDataError> {
    let root = NbtTag::Compound(compound);
    let mut nbt = BytesMut::new();
    let mut writer = Writer::new(&mut nbt);
    meow_nbt::encode(&mut writer, NbtEncoding::LittleEndian, "", &root)?;
    let len = i32::try_from(nbt.len()).map_err(|_| LevelDataError::TooLarge)?;
    let total = 8_usize.saturating_add(nbt.len());
    if total as u64 > MAX_LEVEL_DATA_BYTES {
        return Err(LevelDataError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(&STORAGE_VERSION.to_le_bytes());
    bytes.extend_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(&nbt);
    let NbtTag::Compound(compound) = root else {
        return Err(LevelDataError::TooLarge);
    };
    Ok((compound, bytes))
}

fn encode_flat_layers(layers: &[String]) -> String {
    let height = usize::try_from(MAX_Y - MIN_Y + 1).unwrap_or(384);
    let mut block_layers: Vec<Value> = Vec::new();
    let mut iter = layers.iter().take(height);
    if let Some(first) = iter.next() {
        let mut current = first.as_str();
        let mut count = 1_usize;
        for name in iter {
            if name == current {
                count += 1;
            } else {
                block_layers.push(json!({ "block_name": current, "count": count }));
                current = name.as_str();
                count = 1;
            }
        }
        block_layers.push(json!({ "block_name": current, "count": count }));
    }
    json!({
        "biome_id": 1,
        "block_layers": block_layers,
        "world_version": CURRENT_HEIGHTS,
    })
    .to_string()
}

fn flat_layers(json: &str) -> Option<Vec<String>> {
    let settings: Value = serde_json::from_str(json).ok()?;
    if settings.get("world_version")?.as_str()? != CURRENT_HEIGHTS {
        return None;
    }
    let height = usize::try_from(MAX_Y - MIN_Y + 1).ok()?;
    let mut layers = Vec::new();
    for layer in settings.get("block_layers")?.as_array()? {
        let name = layer.get("block_name")?.as_str()?;
        let count = usize::try_from(layer.get("count")?.as_u64()?).ok()?;
        if count > height - layers.len() {
            return None;
        }
        layers.extend(std::iter::repeat_n(name.to_owned(), count));
    }
    Some(layers)
}
