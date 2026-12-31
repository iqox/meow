use serde_json::{Map, Value, json};
use std::fmt::Write as _;

include!("../../meow-plugin-macros/src/events.rs");

struct Event {
    name: &'static str,
    fields: &'static [(&'static str, &'static str)],
    answer: &'static str,
    description: &'static str,
}

macro_rules! editor_events {
    ($(($name:literal, $variant:literal, [$(($field:literal, $kind:literal)),*], $answer:ident, $description:literal),)*) => {
        &[$(Event {
            name: $name,
            fields: &[$(($field, $kind)),*],
            answer: stringify!($answer),
            description: $description,
        },)*]
    };
}

const EVENTS: &[Event] = event_catalog!(editor_events);
const COMMAND: &str = "Runs when a player uses the command.";
const COMMAND_FUNCTION: &str = "fn greet(player: Player) {\n\t$0player.message(\"Hello!\");\n}";

struct Template {
    name: String,
    prefix: String,
    description: &'static str,
    body: String,
}

fn templates() -> impl Iterator<Item = Template> {
    EVENTS
        .iter()
        .flat_map(|event| {
            let fields = event
                .fields
                .iter()
                .map(|(name, kind)| format!("{name}: {kind}"))
                .collect::<Vec<_>>()
                .join(", ");
            let (result, answer) = match event.answer {
                "yes" => (" -> Answer", "\n\tallow()"),
                "text" => (" -> Option<String>", "\n\tNone"),
                _ => ("", ""),
            };
            let name = event.name;
            let body = format!("fn {name}({fields}){result} {{\n\t$0{answer}\n}}");
            [
                Template {
                    name: format!("event_{name}"),
                    prefix: format!("event {name}"),
                    description: event.description,
                    body: format!("#[event]\n{body}"),
                },
                Template {
                    name: name.to_owned(),
                    prefix: name.to_owned(),
                    description: event.description,
                    body,
                },
            ]
        })
        .chain([
            Template {
                name: "command".to_owned(),
                prefix: "command".to_owned(),
                description: COMMAND,
                body: format!("#[command(\"Sends a greeting\")]\n{COMMAND_FUNCTION}"),
            },
            Template {
                name: "command_fn".to_owned(),
                prefix: "command_fn".to_owned(),
                description: COMMAND,
                body: COMMAND_FUNCTION.to_owned(),
            },
        ])
}

pub(crate) fn snippets() -> String {
    let snippets: Map<String, Value> = templates()
        .map(|template| {
            let mut prefixes = vec![template.prefix.as_str()];
            if template.name.starts_with("event_") {
                prefixes.push("event");
            }
            (
                template.name,
                json!({
                    "scope": "rust",
                    "prefix": prefixes,
                    "description": template.description,
                    "body": template.body.lines().collect::<Vec<_>>(),
                }),
            )
        })
        .collect();
    format!("{:#}\n", Value::Object(snippets))
}

pub(crate) fn sublime() -> String {
    let completions: Vec<_> = templates()
        .map(|template| {
            json!({
                "trigger": template.prefix,
                "contents": template.body,
                "annotation": template.description,
                "kind": "snippet",
            })
        })
        .collect();
    let file = json!({"scope": "source.rust", "completions": completions});
    format!("{file:#}\n")
}

pub(crate) fn rustrover() -> String {
    let mut xml = String::from("<templateSet group=\"meow\">\n");
    for template in templates() {
        let body = escape_xml(&template.body.replace("$0", "$END$"));
        let description = escape_xml(template.description);
        let _ = writeln!(
            xml,
            "  <template name=\"{}\" value=\"{body}\" description=\"{description}\" toReformat=\"true\" toShortenFQNames=\"false\">\n    <context><option name=\"RUST_MOD\" value=\"true\" /></context>\n  </template>",
            template.name
        );
    }
    xml.push_str("</templateSet>\n");
    xml
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}
