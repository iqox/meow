use std::collections::BTreeSet;
use std::path::Path;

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
fn the_guide_names_every_event_of_a_plugin() {
    let source = read("crates/plugins/src/plugin.rs");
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
    let commands = xo_player::vanilla_commands().unwrap();
    let page = read("docs/commands.md");
    let known = words(&page);
    let missing: Vec<&str> = commands
        .commands(xo_command::Access::Operator)
        .map(|command| command.name)
        .filter(|name| !known.contains(name))
        .collect();
    assert!(missing.is_empty(), "not in docs/commands.md: {missing:?}");
}
