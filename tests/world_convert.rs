use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use bytes::BytesMut;
use meow_binary::{Reader, Writer};
use meow_nbt::{NbtEncoding, NbtTag};
use meow_protocol::BlockPalette;
use meow_storage::{LevelData, Storage, StoredLand, convert};
use meow_world::{BlockUpgrades, Column};
use redb::{Database, DatabaseError, TableDefinition};

type Table = TableDefinition<'static, &'static [u8], &'static [u8]>;
type Records<'a> = &'a [(&'a [u8], &'a [u8])];

const COLUMNS: Table = TableDefinition::new("columns");
const PLAYERS: Table = TableDefinition::new("players");
const OTHERS: Table = TableDefinition::new("other_records");

const STATE_BYTE: usize = 9;
const NEEDS_REPAIR: u8 = 2;

static PALETTE: LazyLock<Arc<BlockPalette>> = LazyLock::new(|| {
    Arc::new(meow_vanilla::block_palette(meow_vanilla::BLOCK_STATES_NBT).unwrap_or_default())
});

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("meow-convert-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn names(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn block(name: &str) -> u32 {
    PALETTE.default_state(name).unwrap()
}

fn open(world: &Path) -> Storage {
    let air = block("minecraft:air");
    Storage::open(world, air, Arc::clone(&PALETTE), BlockUpgrades::default()).unwrap()
}

fn write_old(path: &Path, others: Records) -> Database {
    let mut column = Column::empty(block("minecraft:air"));
    column.set([1, 70, 2], block("minecraft:oak_log"));
    let database = Database::create(path).unwrap();
    let transaction = database.begin_write().unwrap();
    for (table, records) in [(PLAYERS, [(b"xuid:1", b"sword")].as_slice())] {
        let mut table = transaction.open_table(table).unwrap();
        for (key, value) in records {
            table.insert(key.as_slice(), value.as_slice()).unwrap();
        }
    }
    let mut table = transaction.open_table(COLUMNS).unwrap();
    for record in column.to_disk([-2, 2], &PALETTE).unwrap() {
        if let Some(value) = record.value {
            table.insert(record.key.as_slice(), &*value).unwrap();
        }
    }
    drop(table);
    let mut table = transaction.open_table(OTHERS).unwrap();
    for (key, value) in others {
        table.insert(*key, *value).unwrap();
    }
    drop(table);
    transaction.commit().unwrap();
    database
}

fn spawn_bytes(spawn: [i32; 3]) -> Vec<u8> {
    spawn.map(i32::to_le_bytes).concat()
}

fn holds_the_world(storage: &mut Storage) -> bool {
    let column = storage.load([-2, 2]).unwrap().unwrap();
    column.block([1, 70, 2]) == block("minecraft:oak_log")
        && storage.load_player(b"xuid:1").unwrap().as_deref() == Some(b"sword")
}

fn root_of(world: &Path) -> NbtTag {
    let bytes = fs::read(world.join("level.dat")).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(reader.read_i32_le().unwrap(), 10);
    let length = usize::try_from(reader.read_i32_le().unwrap()).unwrap();
    assert_eq!(length, bytes.len() - 8);
    let (name, root) = meow_nbt::decode(&mut reader, NbtEncoding::LittleEndian).unwrap();
    assert_eq!(name, "");
    root
}

#[test]
fn a_world_of_before_keeps_everything() {
    let folder = Folder::new("whole");
    let old = folder.file("arena.redb");
    let land = [&9_u64.to_le_bytes()[..], &3_u32.to_le_bytes(), b"terrain"].concat();
    let others: Records = &[
        (b"xo:time", &12_345_i64.to_le_bytes()),
        (b"xo:spawn", &spawn_bytes([4, 80, -6])),
        (b"xo:land", &land),
        (b"~local_player", b"unknown"),
    ];
    drop(write_old(&old, others));
    let before = fs::read(&old).unwrap();
    let world = folder.file("arena");
    convert(&old, &world).unwrap();
    assert!(fs::read(&old).unwrap() == before);
    assert_eq!(folder.names(), 2);

    let mut storage = open(&world);
    assert!(holds_the_world(&mut storage));
    assert_eq!(storage.time().unwrap(), Some(12_345));
    assert_eq!(storage.spawn().unwrap(), Some([4, 80, -6]));
    let land = StoredLand {
        generator: "terrain".to_owned(),
        seed: 9,
        version: 3,
    };
    assert_eq!(storage.land().unwrap(), Some(land));
    drop(storage);
    let database = meow_leveldb::Snapshot::open(&world.join("db")).unwrap();
    let mut others = BTreeMap::new();
    database
        .visit(|key, value| {
            if key.starts_with(b"xo:") || key.starts_with(b"~") {
                others.insert(key.to_vec(), value.to_vec());
            }
            Ok::<(), meow_leveldb::LevelDbError>(())
        })
        .unwrap();
    let keys: Vec<&[u8]> = others.keys().map(Vec::as_slice).collect();
    let expected: [&[u8]; 3] = [b"xo:land", b"xo:player:xuid:1", b"~local_player"];
    assert_eq!(keys, expected);
    assert!(convert(&old, &world).is_err());
}

#[test]
fn the_level_of_an_imported_world_keeps_its_unknown_fields() {
    let folder = Folder::new("imported");
    let old = folder.file("home.redb");
    let fields = [
        ("LevelName", NbtTag::String("Home".to_owned())),
        ("SpawnX", NbtTag::Int(1)),
        ("SpawnY", NbtTag::Int(2)),
        ("SpawnZ", NbtTag::Int(3)),
        ("Time", NbtTag::Long(50)),
        ("experiments", NbtTag::String("kept".to_owned())),
    ];
    let fields = fields.map(|(name, value)| (name.to_owned(), value));
    let mut level = BytesMut::new();
    let mut writer = Writer::new(&mut level);
    writer.write_i32_le(10);
    writer.write_i32_le(0);
    let root = NbtTag::Compound(fields.into());
    meow_nbt::encode(&mut writer, NbtEncoding::LittleEndian, "", &root).unwrap();
    let time = 70_i64.to_le_bytes();
    drop(write_old(
        &old,
        &[(b"level.dat", &level), (b"xo:time", &time)],
    ));
    let world = folder.file("home");
    convert(&old, &world).unwrap();

    let mut storage = open(&world);
    assert!(holds_the_world(&mut storage));
    let level = storage.level().unwrap().unwrap();
    assert_eq!((level.name.as_str(), level.time), ("Home", 70));
    assert_eq!(level.spawn, [1, 2, 3]);
    storage.save(&[], &[], 90, Some([7, 8, 9])).unwrap();
    let root = root_of(&world);
    let field = |name: &str| root.get(name).cloned();
    assert_eq!(
        field("experiments"),
        Some(NbtTag::String("kept".to_owned()))
    );
    assert_eq!(field("Time"), Some(NbtTag::Long(90)));
    assert_eq!(field("SpawnZ"), Some(NbtTag::Int(9)));
    let name = fs::read_to_string(world.join("levelname.txt")).unwrap();
    assert_eq!(name, "Home");
}

#[test]
fn a_world_that_was_not_closed_is_converted_from_a_repaired_copy() {
    let folder = Folder::new("killed");
    let old = folder.file("arena.redb");
    drop(write_old(&old, &[(b"xo:time", &8_i64.to_le_bytes())]));
    let mut bytes = fs::read(&old).unwrap();
    bytes[STATE_BYTE] |= NEEDS_REPAIR;
    fs::write(&old, &bytes).unwrap();
    let refused = Database::builder().open_read_only(&old);
    assert!(matches!(refused, Err(DatabaseError::RepairAborted)));
    let world = folder.file("arena");
    convert(&old, &world).unwrap();
    assert!(fs::read(&old).unwrap() == bytes);
    let mut files: Vec<_> = fs::read_dir(&world)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort_unstable();
    assert_eq!(files, ["db", "level.dat", "levelname.txt"]);
    let mut storage = open(&world);
    assert!(holds_the_world(&mut storage));
    assert_eq!(storage.time().unwrap(), Some(8));
}

#[test]
fn a_damaged_world_is_refused_and_leaves_nothing() {
    let folder = Folder::new("damaged");
    let old = folder.file("arena.redb");
    drop(write_old(&old, &[(b"xo:spawn", b"short")]));
    assert!(convert(&old, &folder.file("arena")).is_err());
    drop(write_old(&old, &[(b"xo:spawn", &spawn_bytes([0; 3]))]));
    let whole = fs::read(&old).unwrap();
    for (number, page) in (0..whole.len()).step_by(4096).enumerate() {
        let mut bytes = whole.clone();
        let end = whole.len().min(page + 4096);
        bytes[page..end].fill(0xa5);
        fs::write(&old, &bytes).unwrap();
        let world = folder.file("arena");
        if convert(&old, &world).is_ok() {
            assert!(holds_the_world(&mut open(&world)), "page {number}");
            fs::remove_dir_all(&world).unwrap();
        }
        assert_eq!(folder.names(), 1, "page {number}");
    }
}

#[test]
fn a_new_world_has_what_minecraft_needs_to_open_it() {
    let folder = Folder::new("new");
    let level = LevelData {
        name: "meow".to_owned(),
        spawn: [0, -60, 0],
        layers: Vec::new(),
        time: 6_000,
        daylight_cycle: true,
    };
    let layers = ["bedrock", "dirt", "dirt", "grass_block"].map(|name| format!("minecraft:{name}"));
    for (name, layers) in [("flat", Some(layers.as_slice())), ("terrain", None)] {
        let world = folder.file(name);
        open(&world).create_level(&level, 5, layers).unwrap();
        let root = root_of(&world);
        for field in [
            "StorageVersion",
            "NetworkVersion",
            "RandomSeed",
            "GameType",
            "Difficulty",
            "LastPlayed",
            "lastOpenedWithVersion",
            "MinimumCompatibleClientVersion",
            "InventoryVersion",
        ] {
            assert!(root.get(field).is_some(), "{field}");
        }
        let generator = if layers.is_some() { 2 } else { 1 };
        assert_eq!(root.get("Generator"), Some(&NbtTag::Int(generator)));
        let kept = open(&world).level().unwrap().unwrap();
        assert_eq!(kept.layers, layers.unwrap_or_default());
        assert_eq!((kept.spawn, kept.time), (level.spawn, level.time));
    }
}
