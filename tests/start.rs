use std::net::{TcpListener, UdpSocket};
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[test]
fn a_port_in_use_is_explained() {
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = udp.local_addr().unwrap().port();
    let _tcp = TcpListener::bind(("127.0.0.1", port));
    let folder = std::env::temp_dir().join(format!("xo-port-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let settings = format!(
        "[server]\nport = {port}\nlisten_address = \"127.0.0.1\"\nlan = false\nxbox_auth = false\n"
    );
    std::fs::write(folder.join("configuration.toml"), settings).unwrap();
    let ended = Command::new(env!("CARGO_BIN_EXE_xo"))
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

fn start_with_old_files(name: &str, settings: &str) -> (PathBuf, String) {
    let folder = std::env::temp_dir().join(format!("xo-old-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("xo.toml"), settings).unwrap();
    std::fs::write(folder.join("world.redb"), "not a world").unwrap();
    let ended = Command::new(env!("CARGO_BIN_EXE_xo"))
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
    for (settings, folder_name) in [
        (default.to_owned(), "worlds/main"),
        (named("file = \"world.redb\""), "world"),
    ] {
        let (folder, told) = start_with_old_files("broken", &settings);
        let reason = format!("cannot open {folder_name}: world.redb was not converted");
        assert!(told.contains(&reason), "{told}");
        let read = |file: &str| std::fs::read_to_string(folder.join(file)).ok();
        assert_eq!(read("configuration.toml"), Some(settings));
        assert_eq!(read("world.redb").as_deref(), Some("not a world"));
        assert_eq!(read("xo.toml"), None);
        assert!(!folder.join(folder_name).exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
