use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use meow_binary::Reader;
use meow_nbt::{NbtEncoding, NbtTag};
use meow_protocol::BlockPalette;
use meow_storage::{LevelData, Storage};
use meow_world::BlockUpgrades;

static PALETTE: LazyLock<Arc<BlockPalette>> = LazyLock::new(|| {
    Arc::new(meow_vanilla::block_palette(meow_vanilla::BLOCK_STATES_NBT).unwrap_or_default())
});

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("meow-new-world-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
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
    for (name, layers) in [("flat", Some(layers.as_slice())), ("other", None)] {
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
