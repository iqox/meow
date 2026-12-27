use std::fs;
use std::path::PathBuf;

use xo_plugins::Plugin;
use xo_workshop::{WorkshopError, build_plugin, create_plugin};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("xo-workshop-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_new_plugin_compiles_and_loads() {
    let folder = Folder::new("workshop");
    let made = create_plugin(&folder.0, "my-greeter").unwrap();
    assert!(create_plugin(&folder.0, "my-greeter").is_err());

    let manifest = made.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    let kit = concat!(env!("CARGO_MANIFEST_DIR"), "/crates/plugin").replace('\\', "/");
    let text: Vec<String> = text
        .lines()
        .map(|line| match line.starts_with("xo = ") {
            true => format!("xo = {{ package = \"xo-plugin\", path = \"{kit}\" }}"),
            false => line.to_owned(),
        })
        .collect();
    fs::write(&manifest, text.join("\n")).unwrap();

    let file = build_plugin(&folder.0, "my-greeter".as_ref()).unwrap();
    assert_eq!(file, folder.0.join("plugins/my-greeter.wasm"));
    let plugin = Plugin::load("my-greeter", &fs::read(file).unwrap()).unwrap();
    assert_eq!(plugin.commands()[0].name, "heal");
    assert_eq!(fs::read_dir(folder.0.join("plugins")).unwrap().count(), 1);
}

#[test]
fn a_plugin_needs_a_plain_name() {
    let folder = Folder::new("names");
    for name in [
        "",
        "../out",
        "My",
        "1up",
        "a b",
        "a/b",
        "-a",
        &"a".repeat(65),
    ] {
        let made = create_plugin(&folder.0, name);
        assert!(
            matches!(made, Err(WorkshopError::InvalidPluginName(_))),
            "{name}"
        );
    }
    let missing = build_plugin(&folder.0, "missing".as_ref());
    assert!(matches!(missing, Err(WorkshopError::NoPlugin(_))));
}
