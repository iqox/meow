use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use meow_protocol::BlockPalette;
use meow_storage::{MAX_SNAPSHOT_BYTES, Snapshot, Storage, StorageError, StoredPlayer};
use meow_world::{BlockUpgrades, Column, DiskError, MIN_Y, SavedColumn, UnsavedColumn};

static PALETTE: LazyLock<Arc<BlockPalette>> =
    LazyLock::new(|| Arc::new(meow_vanilla::block_palette().unwrap_or_default()));

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("meow-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn world(&self) -> PathBuf {
        self.0.join("world")
    }

    fn open(&self) -> Storage {
        self.open_with(Arc::clone(&PALETTE))
    }

    fn open_with(&self, palette: Arc<BlockPalette>) -> Storage {
        Storage::open(
            &self.world(),
            block("minecraft:air"),
            palette,
            BlockUpgrades::default(),
        )
        .unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn block(name: &str) -> u32 {
    PALETTE.default_state(name).unwrap_or_default()
}

fn column(blocks: &[([i32; 3], u32)]) -> Column {
    let mut column = Column::empty(block("minecraft:air"));
    for (position, block) in blocks {
        column.set(*position, *block);
    }
    column
}

fn snapshot(storage: &mut Storage) -> Arc<Snapshot> {
    storage.snapshot(MAX_SNAPSHOT_BYTES).unwrap()
}

fn save(storage: &mut Storage, position: [i32; 2], column: Column) {
    let unsaved = UnsavedColumn {
        position,
        revision: 7,
        column,
    };
    let report = storage.save(&[unsaved], &[], 0, None).unwrap();
    let saved = SavedColumn {
        position,
        revision: 7,
    };
    assert_eq!(report.saved, [saved]);
    assert!(report.refused.is_empty());
}

fn loaded(storage: &mut Storage, position: [i32; 2]) -> Column {
    storage.load(position).unwrap().unwrap()
}

fn folder_bytes(path: &Path) -> u64 {
    let mut total = 0;
    for entry in fs::read_dir(path).unwrap() {
        let entry_path = entry.unwrap().path();
        if entry_path.is_dir() {
            total += folder_bytes(&entry_path);
        } else {
            total += fs::metadata(&entry_path).unwrap().len();
        }
    }
    total
}

#[test]
fn columns_survive_closing_the_world() {
    let folder = Folder::new("reopen");
    let stone = block("minecraft:stone");
    let mut storage = folder.open();
    assert!(matches!(storage.load([0, 0]), Ok(None)));
    for position in [[0, 0], [-1, 0], [0, -1], [i32::MIN, i32::MAX]] {
        save(&mut storage, position, column(&[([1, 100, 2], stone)]));
    }
    drop(storage);
    let mut storage = folder.open();
    for position in [[0, 0], [-1, 0], [0, -1], [i32::MIN, i32::MAX]] {
        assert_eq!(loaded(&mut storage, position).block([1, 100, 2]), stone);
    }
    assert!(matches!(storage.load([1, 0]), Ok(None)));
    assert!(matches!(storage.load([-1, -1]), Ok(None)));
}

#[test]
fn saving_again_replaces_the_whole_column() {
    let folder = Folder::new("replace");
    let (stone, dirt) = (block("minecraft:stone"), block("minecraft:dirt"));
    let mut storage = folder.open();
    save(
        &mut storage,
        [3, 4],
        column(&[([0, MIN_Y, 0], stone), ([0, 200, 0], stone)]),
    );
    save(&mut storage, [3, 4], column(&[([0, MIN_Y, 0], dirt)]));
    let column = loaded(&mut storage, [3, 4]);
    assert_eq!(column.block([0, MIN_Y, 0]), dirt);
    assert_eq!(column.block([0, 200, 0]), block("minecraft:air"));
}

#[test]
fn a_column_that_cannot_be_stored_does_not_stop_the_others() {
    let folder = Folder::new("refused");
    let mut storage = folder.open();
    let unsaved = [12_345, block("minecraft:stone")].map(|block| UnsavedColumn {
        position: [i32::from(block != 12_345), 0],
        revision: 1,
        column: column(&[([0, 0, 0], block)]),
    });
    let report = storage.save(&unsaved, &[], 0, None).unwrap();
    assert_eq!(report.saved, [unsaved[1].saved()]);
    assert_eq!(report.refused, [([0, 0], DiskError::UnknownBlock(12_345))]);
    assert!(matches!(storage.load([0, 0]), Ok(None)));
    assert!(matches!(storage.load([1, 0]), Ok(Some(_))));
}

#[test]
fn a_column_with_unknown_blocks_is_an_error_and_stays_intact() {
    let folder = Folder::new("unknown");
    let stone = block("minecraft:stone");
    save(&mut folder.open(), [0, 0], column(&[([0, 0, 0], stone)]));
    let mut storage = folder.open_with(Arc::new(BlockPalette::default()));
    assert!(matches!(
        storage.load([0, 0]),
        Err(StorageError::Column(DiskError::UnknownState(_)))
    ));
    drop(storage);
    assert_eq!(loaded(&mut folder.open(), [0, 0]).block([0, 0, 0]), stone);
}

#[test]
fn an_unfinished_creation_is_started_again() {
    let folder = Folder::new("unfinished");
    let db = folder.world().join("db");
    fs::create_dir_all(&db).unwrap();
    let unfinished_level = folder.world().join("level.dat.new");
    fs::write(&unfinished_level, vec![0; 9_000]).unwrap();
    fs::write(db.join("000001.dbtmp"), b"MANIFEST-000001\n").unwrap();
    fs::write(db.join("000002.log"), []).unwrap();
    let mut storage = folder.open();
    assert!(matches!(storage.load([0, 0]), Ok(None)));
    assert!(!unfinished_level.exists());
}

#[test]
fn a_file_that_is_not_a_world_is_refused_and_kept() {
    let folder = Folder::new("foreign");
    fs::write(folder.world(), b"not a world").unwrap();
    let Err(err) = Storage::open(
        &folder.world(),
        0,
        Arc::clone(&PALETTE),
        BlockUpgrades::default(),
    ) else {
        unreachable!("existing file must be refused");
    };
    assert!(matches!(err, StorageError::File(_)));
    assert!(err.to_string().contains("file"));
    assert_eq!(fs::read(folder.world()).unwrap(), b"not a world");
}

fn player(key: &[u8], value: &[u8]) -> StoredPlayer {
    StoredPlayer {
        key: key.to_vec(),
        value: value.to_vec(),
    }
}

fn load_player(storage: &mut Storage, key: &[u8]) -> Option<Vec<u8>> {
    storage.load_player(key).unwrap()
}

#[test]
fn players_and_columns_of_a_save_survive_closing_the_world() {
    let folder = Folder::new("players");
    let mut storage = folder.open();
    assert_eq!(load_player(&mut storage, b"xuid:1"), None);
    let unsaved = UnsavedColumn {
        position: [0, 0],
        revision: 1,
        column: column(&[([0, 0, 0], block("minecraft:stone"))]),
    };
    let players = [player(b"xuid:1", b"first"), player(b"xuid:12", b"other")];
    storage.save(&[unsaved], &players, 0, None).unwrap();
    storage
        .save(&[], &[player(b"xuid:1", b"second")], 0, None)
        .unwrap();
    drop(storage);

    let mut raw_keys = Vec::new();
    meow_leveldb::Snapshot::open(&folder.world().join("db"))
        .unwrap()
        .visit(|key, _| {
            if key.starts_with(b"xo:player:") {
                raw_keys.push(key.to_vec());
            }
            Ok::<(), meow_leveldb::LevelDbError>(())
        })
        .unwrap();
    raw_keys.sort();
    assert_eq!(
        raw_keys,
        [b"xo:player:xuid:1".to_vec(), b"xo:player:xuid:12".to_vec()]
    );

    let mut storage = folder.open();
    let mut read = |key| load_player(&mut storage, key);
    assert_eq!(read(b"xuid:1").as_deref(), Some(b"second".as_slice()));
    assert_eq!(read(b"xuid:12").as_deref(), Some(b"other".as_slice()));
    assert_eq!(read(b"xuid:"), None);
    assert!(matches!(storage.load([0, 0]), Ok(Some(_))));
}

#[test]
fn saving_works_again_once_the_disk_recovers() {
    let folder = Folder::new("disk-recover");
    let mut storage = folder.open();
    let stone = block("minecraft:stone");
    save(&mut storage, [0, 0], column(&[([0, 0, 0], stone)]));
    storage
        .save(&[], &[player(b"xuid:1", b"first")], 0, None)
        .unwrap();

    let blocked_table = folder.world().join("db").join("000003.ldb");
    fs::create_dir(&blocked_table).unwrap();
    let big = vec![7_u8; 4 * 1024 * 1024];
    let failed = storage.save(&[], &[player(b"scratch", &big)], 0, None);
    assert!(matches!(failed, Err(StorageError::LevelDb(_))));
    fs::remove_dir(&blocked_table).unwrap();

    let lock_path = folder.world().join("db").join("LOCK");
    fs::remove_file(&lock_path).unwrap();
    fs::create_dir(&lock_path).unwrap();
    for _ in 0..3 {
        let refused = storage.save(&[], &[player(b"xuid:1", b"second")], 0, None);
        assert!(matches!(refused, Err(StorageError::LevelDb(_))));
    }
    fs::remove_dir(&lock_path).unwrap();

    assert_eq!(loaded(&mut storage, [0, 0]).block([0, 0, 0]), stone);
    assert_eq!(
        load_player(&mut storage, b"xuid:1").as_deref(),
        Some(b"first".as_slice())
    );
    storage
        .save(&[], &[player(b"xuid:1", b"second")], 0, None)
        .unwrap();
    drop(storage);
    let mut storage = folder.open();
    assert_eq!(
        load_player(&mut storage, b"xuid:1").as_deref(),
        Some(b"second".as_slice())
    );
    assert_eq!(loaded(&mut storage, [0, 0]).block([0, 0, 0]), stone);
}

#[test]
fn the_time_is_kept_with_the_world() {
    let folder = Folder::new("time");
    let mut storage = folder.open();
    assert!(matches!(storage.time(), Ok(None)));
    for time in [i64::MIN, 13_000] {
        storage.save(&[], &[], time, None).unwrap();
        drop(storage);
        storage = folder.open();
        assert!(matches!(storage.time(), Ok(Some(stored)) if stored == time));
    }
}

#[test]
fn a_moved_spawn_is_kept_until_it_moves_again() {
    let folder = Folder::new("spawn");
    let mut storage = folder.open();
    assert!(matches!(storage.spawn(), Ok(None)));
    let place = [-7, i32::MIN, i32::MAX];
    for (saved, kept) in [
        (Some([1, 2, 3]), [1, 2, 3]),
        (Some(place), place),
        (None, place),
    ] {
        storage.save(&[], &[], 0, saved).unwrap();
        drop(storage);
        storage = folder.open();
        assert!(matches!(storage.spawn(), Ok(Some(stored)) if stored == kept));
    }
}

#[test]
fn a_snapshot_does_not_change_and_does_not_need_the_file() {
    let folder = Folder::new("snapshot");
    let (stone, dirt) = (block("minecraft:stone"), block("minecraft:dirt"));
    let mut storage = folder.open();
    save(&mut storage, [0, 0], column(&[([0, 70, 0], stone)]));
    let snapshot = snapshot(&mut storage);
    save(&mut storage, [0, 0], column(&[([0, 70, 0], dirt)]));
    save(&mut storage, [1, 0], column(&[([0, 70, 0], dirt)]));
    let seen = snapshot.load([0, 0]).ok().flatten();
    assert_eq!(seen.map(|column| column.block([0, 70, 0])), Some(stone));
    assert!(matches!(snapshot.load([1, 0]), Ok(None)));
    assert_eq!(loaded(&mut storage, [0, 0]).block([0, 70, 0]), dirt);
    drop(storage);
    let mut storage = folder.open();
    save(&mut storage, [0, 0], column(&[]));
    let seen = snapshot.load([0, 0]).ok().flatten();
    assert_eq!(seen.map(|column| column.block([0, 70, 0])), Some(stone));
}

#[test]
fn the_file_stays_small_while_a_snapshot_is_kept() {
    let folder = Folder::new("small");
    let blocks = [block("minecraft:stone"), block("minecraft:dirt")];
    let mut storage = folder.open();
    save(&mut storage, [0, 0], column(&[([0, 70, 0], blocks[0])]));
    let snapshot = snapshot(&mut storage);
    for number in 0..200 {
        let changed = column(&[([0, 70, 0], blocks[number % 2])]);
        save(&mut storage, [0, 0], changed);
    }
    let bytes = folder_bytes(&folder.world());
    assert!(bytes <= 1_000_000, "{bytes}");
    assert!(matches!(snapshot.load([0, 0]), Ok(Some(_))));
}

#[test]
fn a_world_with_too_many_bytes_has_no_snapshot() {
    const LIMIT: usize = 10_000;
    let folder = Folder::new("limit");
    let stone = block("minecraft:stone");
    let mut storage = folder.open();
    save(&mut storage, [0, 0], column(&[([0, 70, 0], stone)]));
    assert!(storage.snapshot(LIMIT).is_ok());
    for x in 1..30 {
        save(&mut storage, [x, 0], column(&[([0, 70, 0], stone)]));
    }
    let error = storage.snapshot(LIMIT).err().unwrap();
    assert!(matches!(error, StorageError::TooLarge(LIMIT)));
    assert_eq!(
        error.to_string(),
        "the world has more than 10000 bytes of saved blocks and is too large to copy"
    );
    assert!(storage.snapshot(MAX_SNAPSHOT_BYTES).is_ok());
}

#[test]
fn snapshots_of_an_unchanged_world_are_shared_and_freed() {
    let folder = Folder::new("shared");
    let stone = block("minecraft:stone");
    let mut storage = folder.open();
    save(&mut storage, [0, 0], column(&[([0, 70, 0], stone)]));
    let first = snapshot(&mut storage);
    storage
        .save(&[], &[player(b"xuid:1", b"a")], 5, None)
        .unwrap();
    let second = snapshot(&mut storage);
    assert!(Arc::ptr_eq(&first, &second));
    save(&mut storage, [1, 0], column(&[([0, 70, 0], stone)]));
    let third = snapshot(&mut storage);
    assert!(!Arc::ptr_eq(&first, &third));
    assert!(matches!(third.load([1, 0]), Ok(Some(_))));
    let old = Arc::downgrade(&first);
    drop(first);
    assert!(old.upgrade().is_some());
    drop(second);
    assert!(old.upgrade().is_none());
}

#[test]
fn a_damaged_file_never_stops_the_storage() {
    let folder = Folder::new("damaged");
    let mut storage = folder.open();
    let stone = block("minecraft:stone");
    for x in 0..40 {
        let blocks: Vec<_> = (0..200)
            .map(|n| ([n % 16, n / 16 * 5, x % 16], stone))
            .collect();
        save(&mut storage, [x, 0], column(&blocks));
    }
    drop(storage);
    drop(folder.open());

    let db = folder.world().join("db");
    let ldb_name = fs::read_dir(&db)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .find(|name| name.ends_with(".ldb"))
        .unwrap();
    let healthy = fs::read(db.join(&ldb_name)).unwrap();
    let mut dice = 7_u64;
    let mut roll = move |sides: usize| {
        dice = dice
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (dice >> 33) as usize % sides
    };
    let mut unreadable = 0;
    for round in 0..30 {
        let trial = folder.0.join(format!("round-{round}"));
        fs::create_dir_all(trial.join("db")).unwrap();
        fs::copy(folder.world().join("level.dat"), trial.join("level.dat")).unwrap();
        for entry in fs::read_dir(&db).unwrap() {
            let name = entry.unwrap().file_name();
            if name != "LOCK" {
                fs::copy(db.join(&name), trial.join("db").join(&name)).unwrap();
            }
        }
        let mut damaged = healthy.clone();
        for _ in 0..8 {
            let at = roll(damaged.len());
            damaged[at] ^= 0x5a;
        }
        fs::write(trial.join("db").join(&ldb_name), &damaged).unwrap();
        match Storage::open(
            &trial,
            block("minecraft:air"),
            Arc::clone(&PALETTE),
            BlockUpgrades::default(),
        ) {
            Ok(mut storage) => {
                unreadable += (0..40).filter(|x| storage.load([*x, 0]).is_err()).count();
            }
            Err(_) => unreadable += 1,
        }
        let _ = fs::remove_dir_all(&trial);
    }
    assert!(unreadable > 0);
}

#[test]
fn saving_only_the_daylight_cycle_updates_the_world_on_disk() {
    let folder = Folder::new("daylight-cycle");
    let mut storage = folder.open();
    storage.save(&[], &[], 6000, None).unwrap();
    storage
        .save_with_daylight_cycle(&[], &[], 6000, None, false)
        .unwrap();
    drop(storage);
    let mut storage = folder.open();
    let level = storage.level().unwrap().unwrap();
    assert_eq!(level.time, 6000);
    assert!(!level.daylight_cycle);
    storage
        .save_with_daylight_cycle(&[], &[], 6000, None, true)
        .unwrap();
    drop(storage);
    assert!(folder.open().level().unwrap().unwrap().daylight_cycle);
}
