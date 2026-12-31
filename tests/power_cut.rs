use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use meow_protocol::BlockPalette;
use meow_storage::{Storage, StoredPlayer};
use meow_world::{BlockUpgrades, Column, UnsavedColumn};

const COLUMNS: i32 = 24;
const PLAYERS: u8 = 12;
const CUTS: usize = 60;

type Files<'a> = &'a [(&'a str, &'a [u8])];

static PALETTE: LazyLock<Arc<BlockPalette>> = LazyLock::new(|| {
    Arc::new(meow_vanilla::block_palette(meow_vanilla::BLOCK_STATES_NBT).unwrap_or_default())
});

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("meow-power-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn holding(&self, files: &[(PathBuf, Vec<u8>)]) -> PathBuf {
        let world = self.0.join("cut");
        let _ = fs::remove_dir_all(&world);
        fs::create_dir_all(world.join("db")).unwrap();
        for (file, bytes) in files {
            fs::write(world.join(file), bytes).unwrap();
        }
        world
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open(world: &Path) -> Storage {
    let palette = Arc::clone(&PALETTE);
    let air = block("minecraft:air");
    match Storage::open(world, air, palette, BlockUpgrades::default()) {
        Ok(storage) => storage,
        Err(err) => unreachable!("the world is broken: {err}"),
    }
}

fn files_of(world: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    for folder in ["", "db"] {
        for entry in fs::read_dir(world.join(folder)).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() && entry.file_name() != "LOCK" {
                let bytes = fs::read(entry.path()).unwrap();
                files.push((Path::new(folder).join(entry.file_name()), bytes));
            }
        }
    }
    files.sort_unstable();
    files
}

fn is_log(file: &Path) -> bool {
    file.extension().is_some_and(|end| end == "log")
}

fn block(name: &str) -> u32 {
    PALETTE.default_state(name).unwrap()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Moment {
    block: &'static str,
    item: u8,
    time: i64,
}

const OLD: Moment = Moment {
    block: "minecraft:stone",
    item: 1,
    time: 1_000,
};
const NEW: Moment = Moment {
    block: "minecraft:dirt",
    item: 2,
    time: 2_000,
};

fn save(storage: &mut Storage, moment: Moment) {
    let columns: Vec<UnsavedColumn> = (0..COLUMNS)
        .map(|x| {
            let mut column = Column::empty(block("minecraft:air"));
            for y in 0..16 {
                column.set([1, y, 1], block(moment.block));
            }
            UnsavedColumn {
                position: [x, 0],
                revision: 1,
                column,
            }
        })
        .collect();
    let players: Vec<StoredPlayer> = (0..PLAYERS)
        .map(|number| StoredPlayer {
            key: vec![number],
            value: vec![moment.item; 700],
        })
        .collect();
    let report = storage.save(&columns, &players, moment.time, None).unwrap();
    assert!(report.refused.is_empty());
}

fn is_whole(storage: &mut Storage, moment: Moment) -> bool {
    let columns = (0..COLUMNS).all(|x| {
        let column = storage.load([x, 0]).unwrap().unwrap();
        column.block([1, 5, 1]) == block(moment.block)
    });
    let players = (0..PLAYERS).all(|number| {
        let player = storage.load_player(&[number]).unwrap();
        player == Some(vec![moment.item; 700])
    });
    columns && players
}

#[test]
fn a_power_cut_at_any_point_of_a_save_leaves_the_old_world_or_the_new_one() {
    let folder = Folder::new("save");
    let world = folder.0.join("world");
    let mut storage = open(&world);
    save(&mut storage, OLD);
    let before = files_of(&world);
    save(&mut storage, NEW);
    let after = files_of(&world);
    drop(storage);
    let log_of = |files: &[(PathBuf, Vec<u8>)]| {
        let log = files.iter().find(|(file, _)| is_log(file));
        log.cloned().unwrap()
    };
    let ((name, old_log), (new_name, new_log)) = (log_of(&before), log_of(&after));
    assert_eq!(name, new_name);
    assert!(new_log.starts_with(&old_log), "a save only adds to the log");

    let (mut old, mut new) = (0, 0);
    for cut in 0..=CUTS {
        let len = old_log.len() + (new_log.len() - old_log.len()) * cut / CUTS;
        let zeros = vec![0; new_log.len() - len];
        for torn in [new_log[..len].to_vec(), [&new_log[..len], &zeros].concat()] {
            let mut files = before.clone();
            for (file, bytes) in &mut files {
                if is_log(file) {
                    bytes.clone_from(&torn);
                }
            }
            let mut storage = open(&folder.holding(&files));
            if is_whole(&mut storage, NEW) {
                new += 1;
            } else {
                assert!(is_whole(&mut storage, OLD), "mixed at {cut}");
                assert!(cut < CUTS, "a finished save was lost");
                old += 1;
            }
            assert_eq!(storage.time().unwrap(), Some(OLD.time));
            save(&mut storage, NEW);
            assert!(is_whole(&mut storage, NEW), "not saved again at {cut}");
            assert_eq!(storage.time().unwrap(), Some(NEW.time));
        }
    }
    assert!(old > 0 && new > 0, "{old} old and {new} new worlds");
}

#[test]
fn a_power_cut_while_the_level_file_is_replaced_keeps_one_of_the_two() {
    let folder = Folder::new("level");
    let world = folder.0.join("world");
    let mut storage = open(&world);
    save(&mut storage, OLD);
    let old_level = fs::read(world.join("level.dat")).unwrap();
    save(&mut storage, NEW);
    drop(storage);
    let new_level = fs::read(world.join("level.dat")).unwrap();
    let is_level = |file: &Path| file.to_string_lossy().starts_with("level");
    let mut others = files_of(&world);
    others.retain(|(file, _)| !is_level(file));

    let half = new_level[..new_level.len() / 2].to_vec();
    let steps: [(Files, i64); 5] = [
        (
            &[("level.dat", &old_level), ("level.dat.new", &half)],
            OLD.time,
        ),
        (
            &[("level.dat", &old_level), ("level.dat.new", &new_level)],
            OLD.time,
        ),
        (
            &[("level.dat_old", &old_level), ("level.dat.new", &new_level)],
            OLD.time,
        ),
        (
            &[("level.dat_old", &old_level), ("level.dat", &new_level)],
            NEW.time,
        ),
        (
            &[("level.dat_old", &old_level), ("level.dat", &half)],
            OLD.time,
        ),
    ];
    for (level_files, time) in steps {
        let mut files = others.clone();
        let level_files = level_files.iter().copied();
        files.extend(level_files.map(|(file, bytes)| (file.into(), bytes.to_vec())));
        let place = folder.holding(&files);
        let mut storage = open(&place);
        assert_eq!(storage.time().unwrap(), Some(time));
        assert!(is_whole(&mut storage, NEW));
        save(&mut storage, NEW);
        drop(storage);
        assert_eq!(open(&place).time().unwrap(), Some(NEW.time));
        let kept = fs::read(place.join("level.dat_old")).unwrap();
        assert!(
            kept == old_level || kept == new_level,
            "a damaged file replaced a good one"
        );
    }
}

#[test]
fn a_world_whose_level_files_are_all_damaged_is_never_started_again() {
    let folder = Folder::new("damaged");
    let world = folder.0.join("world");
    save(&mut open(&world), OLD);
    let level = fs::read(world.join("level.dat")).unwrap();
    let reopened = || {
        let blocks = Arc::clone(&PALETTE);
        Storage::open(
            &world,
            block("minecraft:air"),
            blocks,
            BlockUpgrades::default(),
        )
    };
    for damaged in [Some("half"), None] {
        for file in ["level.dat", "level.dat_old"] {
            match damaged {
                Some(bytes) => fs::write(world.join(file), bytes).unwrap(),
                None => fs::remove_file(world.join(file)).unwrap(),
            }
        }
        assert!(reopened().is_err());
    }
    fs::write(world.join("level.dat"), level).unwrap();
    assert!(is_whole(&mut open(&world), OLD));
}
