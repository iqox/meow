use std::path::{Path, PathBuf};
use std::time::Duration;

use meow_contract::{ConfigNode, ConfigPlace, ConfigValue, MAX_CONFIG_DEPTH};
use meow_plugins::{MAX_CONFIG_FILE_BYTES, MAX_CONFIG_FILES, PluginConfigs, ReadConfig};
use meow_server::{LedgerOrder, LedgerThread};
use meow_storage::SavedData;
use tokio::sync::oneshot;

const PLUGIN: &str = "arena";

fn place(file: &str, path: &str) -> ConfigPlace {
    ConfigPlace {
        file: file.to_owned(),
        path: path.to_owned(),
    }
}

fn set(configs: &PluginConfigs, file: &str, path: &str, value: ConfigValue) {
    configs.change(PLUGIN, &place(file, path), Some(value));
}

fn number(value: i64) -> ConfigValue {
    ConfigValue::Integer(value)
}

fn text(value: &str) -> ConfigValue {
    ConfigValue::Text(value.to_owned())
}

fn written(configs: &PluginConfigs) -> Vec<(String, String)> {
    let unsaved = configs.unsaved().into_iter();
    unsaved
        .map(|config| (config.file.name.clone(), config.text().unwrap()))
        .collect()
}

fn read_again(file: &str, source: &str) -> PluginConfigs {
    let configs = PluginConfigs::default();
    let read = ReadConfig::parse(PLUGIN, file, source).unwrap();
    configs.replace(vec![read], 0);
    configs
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("configs_{name}"));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_format_gives_back_what_was_written_in_the_same_order() {
    for file in ["kits.toml", "kits.json", "kits.yml", "kits.yaml"] {
        let configs = PluginConfigs::default();
        let values = [
            ("zeta", number(i64::MIN)),
            ("alpha", ConfigValue::Decimal(1.5)),
            ("whole", ConfigValue::Decimal(2.0)),
            ("open", ConfigValue::Bool(true)),
            ("name", text("\"Rey\" ñ\n\\ #: - 'x' {player}")),
            ("looks_like_a_number", text("12")),
            ("looks_like_a_bool", text("true")),
            ("looks_like_nothing", text("null")),
            ("empty", text("")),
            ("red.size", number(5)),
            ("red.spawns", ConfigValue::List(vec![number(1), number(-2)])),
            ("none", ConfigValue::List(Vec::new())),
            (
                "teams",
                ConfigValue::List(vec![
                    ConfigValue::Table(vec![("id".to_owned(), text("a"))]),
                    ConfigValue::Table(vec![("id".to_owned(), text("b"))]),
                ]),
            ),
        ];
        for (path, value) in &values {
            set(&configs, file, path, value.clone());
        }
        let (name, source) = written(&configs).remove(0);
        assert_eq!(name, file);
        let again = read_again(file, &source);
        for (path, value) in values {
            let found = again.value(PLUGIN, file, path);
            assert_eq!(found, Some(value), "{path} in {source}");
        }
        assert_eq!(again.value(PLUGIN, file, "teams.1.id"), Some(text("b")));
        assert_eq!(again.value(PLUGIN, file, "teams.2.id"), None);
        assert!(source.find("zeta") < source.find("alpha"), "{source}");
        assert!(!again.has_unsaved());
    }
}

#[test]
fn files_written_by_people_are_understood() {
    let toml = "\u{feff}day = 2026-12-27\n[red]\nsize = 5 # big\n";
    let toml = read_again("a.toml", toml);
    assert_eq!(toml.value(PLUGIN, "a", "day"), Some(text("2026-12-27")));
    assert_eq!(toml.value(PLUGIN, "a.toml", "red.size"), Some(number(5)));
    let yaml = "# kits\nred:\n  items: [sword, \"bow\"]\n  1: one\nblue: ~\n";
    let yaml = read_again("a.yml", yaml);
    assert_eq!(
        yaml.value(PLUGIN, "a.yml", "red.items.1"),
        Some(text("bow"))
    );
    assert_eq!(yaml.value(PLUGIN, "a.yml", "red.1"), Some(text("one")));
    assert_eq!(
        yaml.value(PLUGIN, "a.yml", "blue"),
        Some(ConfigValue::Empty)
    );
    for empty in ["a.toml", "a.json", "a.yml"] {
        let table = Some(ConfigValue::Table(Vec::new()));
        assert_eq!(read_again(empty, " \n").value(PLUGIN, empty, ""), table);
    }
}

#[test]
fn a_file_with_a_mistake_is_refused() {
    let deep = |open: &str, close: &str| {
        let times = MAX_CONFIG_DEPTH + 1;
        format!("{{\"a\":{}1{}}}", open.repeat(times), close.repeat(times))
    };
    let far = |open: &str, close: &str| {
        format!("{{\"a\":{}1{}}}", open.repeat(50_000), close.repeat(50_000))
    };
    let bomb = "a: &a [1,1,1,1,1,1,1,1,1]\nb: &b [*a,*a,*a,*a,*a,*a,*a,*a,*a]\nc: &c [*b,*b,*b,*b,*b,*b,*b,*b,*b]\nd: &d [*c,*c,*c,*c,*c,*c,*c,*c,*c]\ne: &e [*d,*d,*d,*d,*d,*d,*d,*d,*d]\nf: &f [*e,*e,*e,*e,*e,*e,*e,*e,*e]\ng: &g [*f,*f,*f,*f,*f,*f,*f,*f,*f]\nh: [*g,*g,*g,*g,*g,*g,*g,*g,*g]\n";
    let wrong = [
        ("a.toml", "size = ".to_owned()),
        ("a.toml", "size = 1\nsize = 2".to_owned()),
        ("a.json", "{\"size\": 1,}".to_owned()),
        ("a.json", "[1, 2]".to_owned()),
        ("a.json", "{\"id\": 18446744073709551615}".to_owned()),
        ("a.yml", "a: [1".to_owned()),
        ("a.yml", "only words".to_owned()),
        ("a.yml", bomb.to_owned()),
        ("a.json", deep("[", "]")),
        ("a.json", far("[", "]")),
        ("a.yml", far("[", "]")),
        (
            "a.toml",
            format!("a = {}1{}", "[".repeat(50_000), "]".repeat(50_000)),
        ),
        (
            "a.toml",
            format!("a = \"{}\"", "b".repeat(MAX_CONFIG_FILE_BYTES)),
        ),
        ("config.toml", String::new()),
        ("A.toml", String::new()),
        ("../a.toml", String::new()),
        ("a/b.toml", String::new()),
        ("a.txt", String::new()),
        ("a.b.toml", String::new()),
        ("", String::new()),
    ];
    for (file, source) in wrong {
        let read = ReadConfig::parse(PLUGIN, file, &source);
        let shown: String = source.chars().take(40).collect();
        assert!(read.is_err(), "{file}: {shown}");
    }
}

#[test]
fn a_change_that_is_not_valid_leaves_everything_as_it_was() {
    let configs = PluginConfigs::default();
    let mut nested = number(1);
    for _ in 0..MAX_CONFIG_DEPTH {
        nested = ConfigValue::List(vec![nested]);
    }
    set(&configs, "a", "list", ConfigValue::List(vec![number(1)]));
    let before = written(&configs);
    let refused = [
        ("a", "list.1", number(2)),
        ("a", "list.x", number(2)),
        ("a", "new..value", number(2)),
        ("a", ".", number(2)),
        ("a", "", number(2)),
        ("a", "deep", nested),
        ("a", "big", text(&"b".repeat(MAX_CONFIG_FILE_BYTES))),
        ("config", "value", number(2)),
        ("../a", "value", number(2)),
        ("b", "", number(2)),
    ];
    for (file, path, value) in refused {
        set(&configs, file, path, value);
        assert_eq!(written(&configs), before, "{file} {path}");
    }
    let half = text(&"b".repeat(MAX_CONFIG_FILE_BYTES * 2 / 3));
    for _ in 0..3 {
        set(&configs, "a", "half", half.clone());
        assert_eq!(configs.value(PLUGIN, "a", "half"), Some(half.clone()));
    }
    set(&configs, "a", "other", half);
    assert_eq!(configs.value(PLUGIN, "a", "other"), None);

    for file in 0..=MAX_CONFIG_FILES {
        set(&configs, &format!("file{file}"), "value", number(1));
    }
    assert_eq!(configs.unsaved().len(), MAX_CONFIG_FILES);
}

#[test]
fn values_are_replaced_and_removed_one_by_one() {
    let configs = PluginConfigs::default();
    set(&configs, "a", "red.size", number(5));
    set(&configs, "a", "red.name", text("Red"));
    set(&configs, "a", "red.size", number(6));
    set(
        &configs,
        "a",
        "list",
        ConfigValue::List(vec![number(1), number(2)]),
    );
    set(&configs, "a", "list.0", number(9));
    let look = |path: &str| configs.value(PLUGIN, "a.toml", path);
    assert_eq!(look("red.size"), Some(number(6)));
    assert_eq!(look("list.0"), Some(number(9)));
    configs.change(PLUGIN, &place("a", "list.0"), None);
    assert_eq!(look("list.0"), Some(number(2)));
    configs.change(PLUGIN, &place("a", "red.size"), None);
    assert_eq!(
        (look("red.size"), look("red.name")),
        (None, Some(text("Red")))
    );
    configs.change(PLUGIN, &place("a", "red.none.size"), None);
    set(&configs, "a", "red", number(1));
    set(&configs, "a", "red.size", number(2));
    assert_eq!(look("red.size"), Some(number(2)));
    configs.change(PLUGIN, &place("a", ""), None);
    assert_eq!(look(""), Some(ConfigValue::Table(Vec::new())));
    assert_eq!(configs.value("other", "a.toml", ""), None);
}

#[test]
fn nodes_that_do_not_fit_are_refused() {
    let mut deep = vec![ConfigNode::List(1); 60_000];
    deep.push(ConfigNode::Empty);
    let wrong = [
        Vec::new(),
        vec![ConfigNode::List(u32::MAX)],
        vec![ConfigNode::Table(vec!["a".to_owned()])],
        vec![ConfigNode::Empty, ConfigNode::Empty],
        deep,
    ];
    for nodes in wrong {
        assert_eq!(ConfigValue::from_nodes(nodes), None);
    }
}

#[test]
fn the_first_text_of_a_file_keeps_its_comments_until_something_changes() {
    let configs = PluginConfigs::default();
    let first = "# How big\nsize = 5\n";
    configs.start(PLUGIN, "map.toml", first);
    assert_eq!(
        written(&configs),
        [("map.toml".to_owned(), first.to_owned())]
    );
    set(&configs, "map.toml", "size", number(6));
    configs.start(PLUGIN, "map.toml", first);
    assert_eq!(
        written(&configs),
        [("map.toml".to_owned(), "size = 6\n".to_owned())]
    );
}

#[test]
fn a_reload_reads_the_disk_but_keeps_what_was_not_saved_yet() {
    let configs = PluginConfigs::default();
    set(&configs, "saved", "value", number(1));
    configs.mark_saved(&configs.unsaved().remove(0));
    set(&configs, "gone", "value", number(1));
    configs.mark_saved(&configs.unsaved().remove(0));
    set(&configs, "waiting", "value", number(1));
    let since = configs.revision();
    let read = ["saved", "waiting", "late"].map(|name| {
        let file = format!("{name}.toml");
        ReadConfig::parse(PLUGIN, &file, "value = 2").unwrap()
    });
    set(&configs, "late", "value", number(1));
    configs.mark_saved(&configs.unsaved().remove(0));
    configs.replace(read.to_vec(), since);
    let look = |name: &str| configs.value(PLUGIN, name, "value");
    assert_eq!(look("saved"), Some(number(2)));
    assert_eq!(look("gone"), None);
    assert_eq!(look("waiting"), Some(number(1)));
    assert_eq!(look("late"), Some(number(1)));
}

#[test]
fn a_change_made_while_saving_is_saved_too() {
    let configs = PluginConfigs::default();
    set(&configs, "a", "value", number(1));
    let saving = configs.unsaved().remove(0);
    set(&configs, "a", "value", number(2));
    configs.mark_saved(&saving);
    assert_eq!(saving.text().unwrap(), "value = 1\n");
    assert_eq!(written(&configs)[0].1, "value = 2\n");
}

#[tokio::test]
async fn files_reach_the_disk_soon_when_asked_and_when_closing() {
    let folder = Folder::new("disk");
    let configs = PluginConfigs::default();
    let data = SavedData::open(&folder.0).unwrap();
    let ledger = LedgerThread::start(data, configs.clone()).unwrap();
    let path = folder.0.join("arena/map.json");
    let on_disk = || std::fs::read_to_string(&path).unwrap_or_default();
    set(&configs, "map.json", "size", number(1));
    let mut waits = 0;
    while on_disk().is_empty() {
        waits += 1;
        assert!(waits < 200, "the file never reaches the disk");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(on_disk(), "{\n  \"size\": 1\n}\n");
    set(&configs, "map.json", "size", number(2));
    let (saver, saved) = oneshot::channel();
    let orders = ledger.orders();
    assert!(orders.send(LedgerOrder::Save(saver)).await.is_ok());
    saved.await.unwrap().unwrap();
    assert!(on_disk().contains('2') && !configs.has_unsaved());
    set(&configs, "map.json", "size", number(3));
    drop(orders);
    ledger.close().await;
    assert!(on_disk().contains('3'));
}
