use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use meow_plugins::Plugin;
use meow_workshop::{WorkshopError, build_plugin, create_plugin};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("meow-workshop-{name}-{}", std::process::id()));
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
    use_local_kit(&manifest);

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

fn use_local_kit(manifest: &Path) {
    let text = fs::read_to_string(manifest).unwrap();
    let kit = concat!(env!("CARGO_MANIFEST_DIR"), "/crates/meow-plugin").replace('\\', "/");
    let text: Vec<String> = text
        .lines()
        .map(|line| match line.starts_with("meow = ") {
            true => format!("meow = {{ package = \"meow-plugin\", path = \"{kit}\" }}"),
            false => line.to_owned(),
        })
        .collect();
    fs::write(manifest, text.join("\n")).unwrap();
}

#[test]
fn every_event_snippet_matches_the_guide_and_builds() {
    let folder = Folder::new("event-snippets");
    let made = create_plugin(&folder.0, "event-snippets").unwrap();
    use_local_kit(&made.join("Cargo.toml"));

    let snippets: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(made.join(".vscode/meow.code-snippets")).unwrap())
            .unwrap();
    let sublime: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(made.join("editors/meow.sublime-completions")).unwrap(),
    )
    .unwrap();
    let mut source = String::from("#![allow(unused_variables)]\nuse meow::*;\n");
    let host = include_str!("../crates/meow-plugins/src/plugin.rs");
    let (_, events) = host.split_once("const EVENTS:").unwrap();
    let (events, _) = events.split_once("];").unwrap();
    let names = std::iter::once("prepare").chain(events.split('"').skip(1).step_by(2));
    let guide = include_str!("../docs/plugins.md");

    let entries = snippets.as_object().unwrap();
    assert_eq!(entries.len(), names.clone().count() * 2 + 2);
    assert_eq!(
        sublime["completions"].as_array().unwrap().len(),
        entries.len()
    );
    let body = |key: &str| {
        entries[key]["body"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    };
    for name in names {
        let line = guide
            .lines()
            .find(|line| line.starts_with(&format!("| `{name}` |")))
            .unwrap();
        let columns: Vec<_> = line.split('|').collect();
        let fields = columns[2]
            .split('`')
            .skip(1)
            .step_by(2)
            .collect::<Vec<_>>()
            .join(", ");
        let (result, tail) = match columns[3].trim() {
            "yes" => (" -> Answer", "\n\tallow()\n}"),
            "text" => (" -> Option<String>", "\n\tNone\n}"),
            "no" => ("", "\n}"),
            other => panic!("unexpected answer: {other}"),
        };
        let key = format!("event_{name}");
        assert_eq!(
            entries[&key]["prefix"],
            serde_json::json!([format!("event {name}"), "event"])
        );
        assert!(!entries[&key]["description"].as_str().unwrap().is_empty());
        let full = body(&key);
        assert!(
            full.starts_with(&format!("#[event]\nfn {name}({fields}){result} {{\n")),
            "{full}"
        );
        assert!(full.ends_with(tail), "{full}");
        assert_eq!(full, format!("#[event]\n{}", body(name)));
        source.push_str(&full.replace("$0", ""));
        source.push('\n');
    }
    for (key, item) in entries {
        let trigger = &item["prefix"][0];
        let completion = sublime["completions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|completion| completion["trigger"] == *trigger)
            .unwrap();
        assert_eq!(completion["contents"], body(key));
    }
    let command = body("command");
    assert_eq!(command.split_once('\n').unwrap().1, body("command_fn"));
    source.push_str(&command.replace("$0", ""));
    fs::write(made.join("src/lib.rs"), source).unwrap();
    build_plugin(&folder.0, "event-snippets".as_ref()).unwrap();
}

#[test]
fn the_event_macro_points_out_typos_and_lists_parameters() {
    let folder = Folder::new("event-diagnostics");
    let made = create_plugin(&folder.0, "event-diagnostics").unwrap();
    let manifest = made.join("Cargo.toml");
    use_local_kit(&manifest);
    fs::write(
        made.join("src/lib.rs"),
        "use meow::*;\n#[event] fn jion() {}\n#[event] fn hurt(damage: f32) {}\n#[event] fn tick(extra: f32) {}",
    )
    .unwrap();
    let checked = Command::new(env!("CARGO"))
        .args([
            "check",
            "--offline",
            "--target",
            "wasm32-wasip1",
            "--manifest-path",
        ])
        .arg(&manifest)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&checked.stderr);
    assert!(!checked.status.success());
    assert!(stderr.contains("did you mean `join`?"), "{stderr}");
    assert!(
        stderr.contains("valid parameters: player, attacker, amount, cause"),
        "{stderr}"
    );
    assert!(stderr.contains("it has no event parameters"), "{stderr}");
}

#[test]
fn the_standalone_template_matches_meow_new_when_both_are_present() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let template = root.join("../xo-plugin-template");
    if !template.is_dir() {
        return;
    }
    let folder = Folder::new("template");
    let made = create_plugin(&folder.0, "xo-plugin-template").unwrap();
    let read = |base: &Path, path: &str| {
        fs::read_to_string(base.join(path))
            .unwrap()
            .replace("\r\n", "\n")
    };
    for path in [
        "Cargo.toml",
        ".gitignore",
        "README.md",
        ".vscode/extensions.json",
        ".vscode/meow.code-snippets",
        "editors/README.md",
        "editors/meow.sublime-completions",
        "editors/meow.xml",
        "src/lib.rs",
    ] {
        assert!(
            read(&made, path) == read(&template, path),
            "{path} differs from meow new"
        );
    }
}
