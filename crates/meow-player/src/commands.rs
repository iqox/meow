use meow_command::{
    Access, Command, CommandSet, CommandSetError, Parameter, ParameterKind as Kind,
};

use crate::effect::Effect;
use crate::enchanting::NAMES;

pub const MAX_GIVEN_ITEMS: i32 = 2_304;
pub const MAX_FILLED_BY_COMMAND: u64 = 32_768;
const LONGEST_EFFECT_SECONDS: i32 = 1_000_000;
const HIGHEST_AMPLIFIER: i32 = 254;

const MODES: Kind = Kind::Choice {
    name: "GameMode",
    values: &[
        "survival",
        "creative",
        "adventure",
        "spectator",
        "s",
        "c",
        "a",
        "0",
        "1",
        "2",
    ],
};
const MOMENTS: Kind = Kind::Choice {
    name: "Moment",
    values: &["day", "noon", "sunset", "night", "midnight", "sunrise"],
};
const WEATHERS: Kind = Kind::Choice {
    name: "WeatherType",
    values: &["clear", "rain", "thunder"],
};
const EFFECTS: Kind = Kind::Choice {
    name: "EffectName",
    values: &Effect::NAMES,
};
const NO_EFFECTS: Kind = Kind::Choice {
    name: "EffectClear",
    values: &["clear"],
};
const YES_OR_NO: Kind = Kind::Choice {
    name: "Boolean",
    values: &["true", "false"],
};
const ENCHANTMENTS: Kind = Kind::Choice {
    name: "EnchantmentName",
    values: &NAMES,
};
const TITLE_ENDS: Kind = Kind::Choice {
    name: "TitleEnd",
    values: &["clear", "reset"],
};
const TITLE_PLACES: Kind = Kind::Choice {
    name: "TitlePlace",
    values: &["title", "subtitle", "actionbar"],
};
const TITLE_TIMES: Kind = Kind::Choice {
    name: "TitleTimes",
    values: &["times"],
};
const FILL_MODES: Kind = Kind::Choice {
    name: "FillMode",
    values: &["replace", "keep", "hollow", "outline"],
};
const FILL_REPLACE: Kind = Kind::Choice {
    name: "FillReplace",
    values: &["replace"],
};
const TIMES: Kind = Kind::Choice {
    name: "TimeQuery",
    values: &["daytime", "day", "gametime"],
};
const ALLOWLIST_ACTIONS: Kind = Kind::Choice {
    name: "AllowlistAction",
    values: &["on", "off", "list"],
};
const ALLOWLIST_CHANGES: Kind = Kind::Choice {
    name: "AllowlistChange",
    values: &["add", "remove"],
};
const SET: Kind = Kind::Choice {
    name: "TimeSet",
    values: &["set"],
};
const ADD: Kind = Kind::Choice {
    name: "TimeAdd",
    values: &["add"],
};
const QUERY: Kind = Kind::Choice {
    name: "TimeAsk",
    values: &["query"],
};

const BACKUP_ACTIONS: Kind = Kind::Choice {
    name: "BackupAction",
    values: &["now"],
};
const WORLD_LIST: Kind = Kind::Choice {
    name: "WorldList",
    values: &["list"],
};
const WORLD_TRAVEL: Kind = Kind::Choice {
    name: "WorldTravel",
    values: &["tp"],
};
const WORLD_ACTIONS: Kind = Kind::Choice {
    name: "WorldAction",
    values: &["create", "load", "unload"],
};

pub fn vanilla_commands() -> Result<CommandSet, CommandSetError> {
    let anyone = |name, description, overloads| Command {
        name,
        aliases: &[],
        description,
        access: Access::Player,
        overloads,
    };
    let operator = |name, description, overloads| Command {
        access: Access::Operator,
        ..anyone(name, description, overloads)
    };
    let player = || Parameter::required("player", Kind::Player);
    let value = |range| Parameter::required("value", Kind::Integer(range));
    let world = || Parameter::required("world", Kind::Word);
    let fill = |rest: &[Parameter]| {
        let area = [
            Parameter::required("from", Kind::Position),
            Parameter::required("to", Kind::Position),
            Parameter::required("block", Kind::Item),
        ];
        area.into_iter().chain(rest.iter().cloned()).collect()
    };
    let ticks = |name| Parameter::required(name, Kind::Integer(0..=i32::MAX));
    CommandSet::new(vec![
        Command {
            aliases: &["?"],
            ..anyone(
                "help",
                "Lists the commands you can use",
                vec![vec![Parameter::optional("command", Kind::Word)]],
            )
        },
        anyone("list", "Lists the players on the server", vec![vec![]]),
        anyone(
            "ping",
            "Tells the network latency of a player",
            vec![vec![Parameter::optional("player", Kind::Player)]],
        ),
        Command {
            aliases: &["msg", "w"],
            ..anyone(
                "tell",
                "Sends a private message to a player",
                vec![vec![player(), Parameter::required("message", Kind::Text)]],
            )
        },
        operator(
            "gamemode",
            "Changes the game mode of a player",
            vec![vec![
                Parameter::required("mode", MODES),
                Parameter::optional("player", Kind::Player),
            ]],
        ),
        operator(
            "defaultgamemode",
            "Changes the game mode of new players in this world",
            vec![vec![Parameter::required("mode", MODES)]],
        ),
        operator(
            "give",
            "Gives an item to a player",
            vec![vec![
                player(),
                Parameter::required("item", Kind::Item),
                Parameter::optional("amount", Kind::Integer(1..=MAX_GIVEN_ITEMS)),
            ]],
        ),
        Command {
            aliases: &["teleport"],
            ..operator(
                "tp",
                "Moves a player to a position or to another player",
                vec![
                    vec![
                        Parameter::required("destination", Kind::Position),
                        Parameter::optional("yaw", Kind::Angle),
                        Parameter::optional("pitch", Kind::Angle),
                    ],
                    vec![Parameter::required("destination", Kind::Player)],
                    vec![
                        player(),
                        Parameter::required("destination", Kind::Position),
                        Parameter::optional("yaw", Kind::Angle),
                        Parameter::optional("pitch", Kind::Angle),
                    ],
                    vec![player(), Parameter::required("destination", Kind::Player)],
                ],
            )
        },
        operator(
            "time",
            "Changes or tells the time of the world",
            vec![
                vec![Parameter::required(
                    "cycle",
                    Kind::Choice {
                        name: "DaylightCycle",
                        values: &["stop", "start"],
                    },
                )],
                vec![Parameter::required("set", SET), value(0..=i32::MAX)],
                vec![
                    Parameter::required("set", SET),
                    Parameter::required("moment", MOMENTS),
                ],
                vec![Parameter::required("add", ADD), value(0..=i32::MAX)],
                vec![
                    Parameter::required("query", QUERY),
                    Parameter::required("time", TIMES),
                ],
            ],
        ),
        operator(
            "effect",
            "Gives an effect to a player or removes them all",
            vec![
                vec![player(), Parameter::required("clear", NO_EFFECTS)],
                vec![
                    player(),
                    Parameter::required("effect", EFFECTS),
                    Parameter::optional("seconds", Kind::Integer(0..=LONGEST_EFFECT_SECONDS)),
                    Parameter::optional("amplifier", Kind::Integer(0..=HIGHEST_AMPLIFIER)),
                    Parameter::optional("hideParticles", YES_OR_NO),
                ],
            ],
        ),
        operator(
            "weather",
            "Changes the weather of the world",
            vec![vec![Parameter::required("weather", WEATHERS)]],
        ),
        operator(
            "clear",
            "Removes items from a player's inventory",
            vec![vec![
                Parameter::optional("player", Kind::Player),
                Parameter::optional("item", Kind::Item),
                Parameter::optional("maxCount", Kind::Integer(-1..=i32::MAX)),
            ]],
        ),
        operator(
            "kill",
            "Kills a player",
            vec![vec![Parameter::optional("player", Kind::Player)]],
        ),
        operator(
            "setworldspawn",
            "Chooses where new players appear in the world",
            vec![vec![Parameter::optional("position", Kind::Position)]],
        ),
        operator(
            "spawnpoint",
            "Chooses where a player appears after dying",
            vec![vec![
                Parameter::optional("player", Kind::Player),
                Parameter::optional("position", Kind::Position),
            ]],
        ),
        operator(
            "enchant",
            "Enchants the item in the hand of a player",
            vec![vec![
                player(),
                Parameter::required("enchantment", ENCHANTMENTS),
                Parameter::optional("level", Kind::Integer(1..=i32::MAX)),
            ]],
        ),
        operator(
            "title",
            "Shows a title on the screen of a player",
            vec![
                vec![player(), Parameter::required("end", TITLE_ENDS)],
                vec![
                    player(),
                    Parameter::required("place", TITLE_PLACES),
                    Parameter::required("text", Kind::Text),
                ],
                vec![
                    player(),
                    Parameter::required("times", TITLE_TIMES),
                    ticks("fadeIn"),
                    ticks("stay"),
                    ticks("fadeOut"),
                ],
            ],
        ),
        operator(
            "playsound",
            "Plays a sound to a player",
            vec![vec![
                Parameter::required("sound", Kind::Word),
                Parameter::optional("player", Kind::Player),
                Parameter::optional("position", Kind::Position),
                Parameter::optional("volume", Kind::Decimal),
                Parameter::optional("pitch", Kind::Decimal),
            ]],
        ),
        operator(
            "fill",
            "Fills a zone with a block",
            vec![
                fill(&[Parameter::optional("mode", FILL_MODES)]),
                fill(&[
                    Parameter::required("replace", FILL_REPLACE),
                    Parameter::required("replaced", Kind::Item),
                ]),
            ],
        ),
        operator(
            "xp",
            "Gives experience points, or levels with an L after the number",
            vec![vec![
                Parameter::required("amount", Kind::Word),
                Parameter::optional("player", Kind::Player),
            ]],
        ),
        Command {
            aliases: &["transfer"],
            ..operator(
                "transferserver",
                "Sends a player to another server",
                vec![vec![
                    player(),
                    Parameter::required("address", Kind::Word),
                    Parameter::optional("port", Kind::Integer(1..=65_535)),
                ]],
            )
        },
        operator(
            "kick",
            "Disconnects a player",
            vec![vec![player(), Parameter::optional("reason", Kind::Text)]],
        ),
        operator(
            "say",
            "Sends an announcement to everyone",
            vec![vec![Parameter::required("message", Kind::Text)]],
        ),
        operator("op", "Makes a player an operator", vec![vec![player()]]),
        operator(
            "deop",
            "Takes the operator permission from a player",
            vec![vec![player()]],
        ),
        operator(
            "ban",
            "Disconnects a player and keeps it from joining again",
            vec![vec![player(), Parameter::optional("reason", Kind::Text)]],
        ),
        operator(
            "unban",
            "Lets a banned player join again",
            vec![vec![player()]],
        ),
        operator(
            "banip",
            "Disconnects an internet address and keeps it from joining again",
            vec![vec![Parameter::required("address", Kind::Word)]],
        ),
        operator(
            "unbanip",
            "Lets a banned internet address join again",
            vec![vec![Parameter::required("address", Kind::Word)]],
        ),
        operator(
            "banlist",
            "Lists the banned players and addresses",
            vec![vec![]],
        ),
        operator(
            "allowlist",
            "Chooses who may join while the allowlist is on",
            vec![
                vec![Parameter::required("action", ALLOWLIST_ACTIONS)],
                vec![Parameter::required("change", ALLOWLIST_CHANGES), player()],
            ],
        ),
        operator(
            "world",
            "Lists, opens, and closes worlds, or sends a player to one",
            vec![
                vec![Parameter::required("list", WORLD_LIST)],
                vec![
                    Parameter::required("tp", WORLD_TRAVEL),
                    world(),
                    Parameter::optional("player", Kind::Player),
                ],
                vec![Parameter::required("action", WORLD_ACTIONS), world()],
            ],
        ),
        operator(
            "backup",
            "Copies every world into the folder of backups",
            vec![vec![Parameter::required("action", BACKUP_ACTIONS)]],
        ),
        operator(
            "status",
            "Shows the memory in use and how fast each world runs",
            vec![vec![]],
        ),
        operator(
            "reload",
            "Reads config.toml again without stopping the server",
            vec![vec![]],
        ),
        operator("stop", "Saves the world and stops the server", vec![vec![]]),
    ])
}
