use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(path).unwrap()
}

fn words(text: &str) -> BTreeSet<&str> {
    text.split(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_')
        .filter(|word| !word.is_empty())
        .collect()
}

#[test]
fn every_rust_example_in_the_plugin_guide_builds_and_loads() {
    let guide = read("docs/plugins.md");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("guide");
    let kit = root
        .join("crates/meow-plugin")
        .to_string_lossy()
        .replace('\\', "/");
    let manifest = read("examples/welcome/Cargo.toml").replace("../../crates/meow-plugin", &kit);
    let lock = read("examples/welcome/Cargo.lock");
    let mut lines = guide.lines().enumerate();
    let mut examples = 0;
    while let Some((line, _)) = lines.find(|(_, text)| text.trim() == "```rust") {
        let mut source = String::new();
        loop {
            let (_, text) = lines.next().expect("unclosed Rust block in plugins.md");
            if text.trim() == "```" {
                break;
            }
            source.push_str(text);
            source.push('\n');
        }
        examples += 1;
        let name = format!("guide_{examples}");
        let folder = target.join(&name);
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(
            folder.join("Cargo.toml"),
            manifest.replace("welcome", &name),
        )
        .unwrap();
        std::fs::write(folder.join("Cargo.lock"), lock.replace("welcome", &name)).unwrap();
        let library = folder.join("src/lib.rs");
        if std::fs::read_to_string(&library).as_deref().ok() != Some(source.as_str()) {
            std::fs::write(library, &source).unwrap();
        }
        if source.contains("resource_pack!(\"../ruby.mcpack\")") {
            std::fs::copy(
                root.join("examples/ruby/ruby.mcpack"),
                folder.join("ruby.mcpack"),
            )
            .unwrap();
        }
        let output = Command::new(env!("CARGO"))
            .args([
                "build",
                "--release",
                "--offline",
                "--locked",
                "--target",
                "wasm32-wasip1",
            ])
            .arg("--manifest-path")
            .arg(folder.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .env("CARGO_PROFILE_RELEASE_LTO", "off")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "plugins.md:{}\n{}",
            line + 1,
            String::from_utf8_lossy(&output.stderr)
        );
        let code =
            std::fs::read(target.join(format!("wasm32-wasip1/release/{name}.wasm"))).unwrap();
        let loaded = meow_plugins::Plugin::load(&name.replace('_', "-"), &code);
        assert!(
            loaded.is_ok(),
            "plugins.md:{}: {:?}",
            line + 1,
            loaded.err()
        );
    }
    assert!(examples > 0, "no Rust examples in plugins.md");
}

#[test]
fn the_guide_names_every_event_of_a_plugin() {
    let source = read("crates/meow-plugins/src/plugin.rs");
    let guide = read("docs/plugins.md");
    let (_, events) = source.split_once("const EVENTS:").unwrap();
    let (events, _) = events.split_once("];").unwrap();
    let events: Vec<&str> = events.split('"').skip(1).step_by(2).collect();
    assert!(events.len() > 30, "{events:?}");
    let known: BTreeSet<&str> = guide.split('`').skip(1).step_by(2).collect();
    let missing: Vec<&&str> = events
        .iter()
        .filter(|name| !known.contains(**name))
        .collect();
    assert!(missing.is_empty(), "not in docs/plugins.md: {missing:?}");
}

#[test]
fn the_guide_lists_every_command() {
    let commands = meow_player::vanilla_commands().unwrap();
    let page = read("docs/commands.md");
    let known = words(&page);
    let missing: Vec<&str> = commands
        .commands(meow_command::Access::Operator)
        .map(|command| command.name)
        .filter(|name| !known.contains(name))
        .collect();
    assert!(missing.is_empty(), "not in docs/commands.md: {missing:?}");
}

#[test]
fn the_guide_explains_every_setting() {
    let sources =
        ["options.rs", "server.rs"].map(|file| read(&format!("crates/meow-config/src/{file}")));
    let guide = read("docs/settings.md");
    let known: BTreeSet<&str> = guide.split('`').skip(1).step_by(2).collect();
    let fields = sources
        .iter()
        .flat_map(|source| source.split("struct ").skip(1))
        .filter(|kind| {
            kind.split(' ')
                .next()
                .is_some_and(|name| name.ends_with("Options"))
                || kind.starts_with("GameplayConfig")
        })
        .flat_map(|kind| kind.split('}').next().unwrap().lines())
        .filter_map(|line| line.trim().strip_prefix("pub"))
        .filter_map(|line| line.trim_start_matches("(crate)").trim().split_once(':'))
        .map(|(name, _)| name);
    let sections = [
        "server", "world", "worlds", "gameplay", "view", "backups", "logs", "packs", "urls",
    ];
    let settings: BTreeSet<&str> = fields.filter(|name| !sections.contains(name)).collect();
    assert!(settings.len() > 30, "{settings:?}");
    let missing: Vec<&&str> = settings.difference(&known).collect();
    assert!(missing.is_empty(), "not in docs/settings.md: {missing:?}");
}
