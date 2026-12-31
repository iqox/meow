use std::net::{TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use meow_storage::{Storage, StoredLand};
use meow_world::BlockUpgrades;

#[test]
fn a_port_in_use_is_explained() {
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = udp.local_addr().unwrap().port();
    let _tcp = TcpListener::bind(("127.0.0.1", port));
    let folder = std::env::temp_dir().join(format!("meow-port-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let settings = format!(
        "[server]\nport = {port}\nlisten_address = \"127.0.0.1\"\nlan = false\nxbox_auth = false\n"
    );
    std::fs::write(folder.join("config.toml"), settings).unwrap();
    let ended = Command::new(env!("CARGO_BIN_EXE_meow"))
        .current_dir(&folder)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&folder);
    let told = String::from_utf8_lossy(&ended.stdout);
    let reason = format!("port {port} is used by another program");
    assert!(told.contains(&reason), "{told}");
    assert!(!ended.status.success());
}

fn start_with_old_files(name: &str, old: &str, settings: &str) -> (PathBuf, String) {
    let folder = std::env::temp_dir().join(format!("meow-old-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(old), settings).unwrap();
    std::fs::write(folder.join("world.redb"), "not a world").unwrap();
    let ended = Command::new(env!("CARGO_BIN_EXE_meow"))
        .current_dir(&folder)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!ended.status.success());
    let told = String::from_utf8_lossy(&ended.stdout).into_owned();
    (folder, told)
}

#[test]
fn a_world_that_cannot_be_converted_stays_as_it_was() {
    let default = "[server]\nxbox_auth = false\n";
    let named = |line: &str| format!("{default}[world]\n{line}\n");
    for (old, settings, folder_name) in [
        ("xo.toml", default.to_owned(), "worlds/world"),
        (
            "configuration.toml",
            named("file = \"world.redb\""),
            "world",
        ),
    ] {
        let (folder, told) = start_with_old_files("broken", old, &settings);
        let reason = format!("cannot open {folder_name}: world.redb was not converted");
        assert!(told.contains(&reason), "{told}");
        let read = |file: &str| std::fs::read_to_string(folder.join(file)).ok();
        assert_eq!(read("config.toml"), Some(settings));
        assert_eq!(read("world.redb").as_deref(), Some("not a world"));
        assert_eq!(read(old), None);
        assert!(!folder.join(folder_name).exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}

fn start_with_world(name: &str, settings: &str, stored: Option<&str>) -> (PathBuf, String) {
    let folder = std::env::temp_dir().join(format!("meow-land-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("worlds")).unwrap();
    let settings = format!("[server]\nxbox_auth = false\n{settings}");
    std::fs::write(folder.join("config.toml"), settings).unwrap();
    if let Some(generator) = stored {
        let palette = meow_vanilla::block_palette(meow_vanilla::BLOCK_STATES_NBT).unwrap();
        let air = palette.default_state("minecraft:air").unwrap();
        let path = folder.join("worlds/main");
        let upgrades = BlockUpgrades::default();
        let mut storage = Storage::open(&path, air, Arc::new(palette), upgrades).unwrap();
        let land = StoredLand {
            generator: generator.to_owned(),
            seed: 5,
            version: 1,
        };
        storage.keep_land(&land).unwrap();
    }
    let ended = Command::new(env!("CARGO_BIN_EXE_meow"))
        .current_dir(&folder)
        .env("RUST_LOG", "info")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!ended.status.success());
    let told = [ended.stdout, ended.stderr].concat();
    (folder, String::from_utf8_lossy(&told).into_owned())
}

#[test]
fn a_generator_that_nobody_brings_stops_the_start() {
    let settings = "[world]\ngenerator = \"mountans\"\n";
    let (folder, told) = start_with_world("unknown", settings, None);
    let _ = std::fs::remove_dir_all(folder);
    let reason = "cannot open worlds/world: no module brings the generator \"mountans\", there are only: flat";
    assert!(told.contains(reason), "{told}");
}

#[test]
fn the_old_default_world_gets_its_new_name_and_never_opens_as_flat() {
    for (name, settings) in [
        ("default", ""),
        ("written", "[world]\nfolder = \"worlds/main\"\n"),
        ("file", "[world]\nfile = \"worlds/main.redb\"\n"),
    ] {
        let (folder, told) = start_with_world(name, settings, Some("terrain"));
        let is_there = |path: &str| folder.join(path).exists();
        let moved = (is_there("worlds/main"), is_there("worlds/world/db"));
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(moved, (false, true), "{told}");
        let reason = "cannot open worlds/world: no module brings the generator \"terrain\"";
        assert!(told.contains(reason), "{told}");
    }
}

#[test]
fn a_default_world_in_another_folder_leaves_worlds_main_alone() {
    let settings = "[world]\nfolder = \"lobby\"\ngenerator = \"nothing\"\n";
    let (folder, told) = start_with_world("lobby", settings, Some("terrain"));
    let is_there = Path::new(&folder).join("worlds/main").exists();
    let _ = std::fs::remove_dir_all(&folder);
    assert!(is_there, "{told}");
}
