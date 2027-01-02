use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use meow_config::AccessList;
use meow_gameplay::with_features;
use meow_nbt::NbtTag;
use meow_player::{
    Control, Effect, FIRST_DISPLAY_ID, FIRST_LIGHTNING_ID, FIRST_PROJECTILE_ID, FIRST_PUPPET_ID,
    Feature, Ingredient, MAX_PENDING_FORMS, MAX_PUPPETS, Menu, Module, Modules, PlayerId,
    PlayerView, Product, Recipe, Setup, SetupError, Station, UNLOAD_INTERVAL_TICKS,
};
use meow_plugins::{Plugin, PluginError, Plugins};
use meow_protocol::{
    ABILITY_MAY_FLY, ACTOR_EVENT_FIREWORK, ACTOR_EVENT_HURT, ACTOR_FLAG_IMMOBILE,
    ANIMATE_CRITICAL_HIT, ANIMATE_SWING_ARM, ATTRIBUTE_MOVEMENT, BELOW_NAME_SLOT,
    BLOCK_ACTION_PREDICT_DESTROY, BlockAction, BlockActorData, BossChange, CameraShake,
    ContainerClose, EffectChange, Enchantment, GameMode, GamePacket,
    HudElement as ProtocolHudElement, INPUT_START_FLYING, INPUT_START_GLIDING, INPUT_START_JUMPING,
    INPUT_START_SNEAKING, INPUT_START_SPRINTING, INPUT_START_SWIMMING, INPUT_STOP_FLYING,
    INPUT_STOP_GLIDING, INPUT_STOP_SNEAKING, INPUT_STOP_SPRINTING, INPUT_STOP_SWIMMING,
    METADATA_ALWAYS_SHOW_NAME, METADATA_FLAGS, METADATA_NAME, METADATA_SCALE,
    METADATA_TEXT_BELOW_NAME, METADATA_VARIANT, MetadataValue, PLAYER_LIST_SLOT, PlaySound,
    PlayerList, ScoreChange, SetTitle, ShakeKind as ProtocolShakeKind, Skin, StackAction,
    StopSound, Text, ToastRequest, Transfer, WORLD_EVENT_PARTICLE, WORLD_EVENT_START_RAIN,
    WORLD_EVENT_START_THUNDER, WORLD_EVENT_STOP_RAIN, WORLD_EVENT_STOP_THUNDER,
};
use meow_protocol::{
    CameraInstruction, CommandParameterType, Easing, INPUT_LOCK_CAMERA, INPUT_LOCK_JUMP,
    INPUT_LOCK_MOVEMENT, MAP_SIDE, MapItemData,
};
use meow_server::{read_plugins, reload_plugins};
use meow_testing::{GROUND, SPAWN, TestServer};

const FLOOR: [i32; 3] = [3, 63, 3];

fn welcome() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| example("welcome"))
}

fn example(name: &str) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    build(&root.join("examples").join(name), name)
}

fn written(name: &str, source: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let welcome = root.join("examples/welcome");
    let kit = root.join("crates/meow-plugin");
    let kit = kit.to_string_lossy().replace('\\', "/");
    let manifest = std::fs::read_to_string(welcome.join("Cargo.toml")).unwrap();
    let manifest = manifest
        .replace("../../crates/meow-plugin", &kit)
        .replace("\"welcome\"", &format!("\"{name}\""));
    let lock = std::fs::read_to_string(welcome.join("Cargo.lock")).unwrap();
    let lock = lock.replace("\"welcome\"", &format!("\"{name}\""));
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::write(folder.join("Cargo.toml"), manifest).unwrap();
    std::fs::write(folder.join("Cargo.lock"), lock).unwrap();
    std::fs::write(folder.join("src/lib.rs"), source).unwrap();
    folder
}

fn build(folder: &Path, name: &str) -> Vec<u8> {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plugins");
    let built = Command::new(env!("CARGO"))
        .args(["build", "--release", "--locked"])
        .args(["--target", "wasm32-wasip1"])
        .arg("--manifest-path")
        .arg(folder.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .env("CARGO_PROFILE_RELEASE_LTO", "off")
        .status();
    assert!(
        built.is_ok_and(|status| status.success()),
        "the plugin did not compile, try `rustup target add wasm32-wasip1`"
    );
    std::fs::read(target.join(format!("wasm32-wasip1/release/{name}.wasm"))).unwrap()
}

fn plugin(name: &str, code: &[u8]) -> Plugin {
    match Plugin::load(name, code) {
        Ok(plugin) => plugin,
        Err(err) => unreachable!("{err}"),
    }
}

fn handmade(body: &str) -> Vec<u8> {
    let text = format!(
        r#"(module
            (import "wasi_snapshot_preview1" "fd_write"
                (func $write (param i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (func $send (param $at i32) (param $length i32)
                (i32.store (i32.const 0) (local.get $at))
                (i32.store (i32.const 4) (local.get $length))
                (drop (call $write (i32.const 4) (i32.const 0) (i32.const 1) (i32.const 8))))
            {body})"#
    );
    match wat::parse_str(text) {
        Ok(code) => code,
        Err(err) => unreachable!("{err}"),
    }
}

fn complete(modules: Modules, is_wanted: impl Fn(Feature) -> bool) -> Modules {
    let mut setup = modules.prepare().unwrap();
    with_features(modules, &mut setup, is_wanted).unwrap()
}

fn server(mode: GameMode, plugins: impl IntoIterator<Item = Plugin>) -> TestServer {
    let plugins: Plugins = plugins.into_iter().collect();
    let modules = plugins.add_to(Modules::default());
    match TestServer::with_modules(mode, &complete(modules, |_| true)) {
        Ok(mut server) => {
            server.start();
            server
        }
        Err(err) => unreachable!("{err}"),
    }
}

fn arena_controls() -> Plugin {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    let code = CODE.get_or_init(|| {
        let source = r#"
use meow::*;

#[command("Reads the player's state")]
fn arena_state(player: Player) -> String {
    format!("{}:{}:{}:{}:{}", player.is_sneaking(), player.is_flying(),
        player.has_effect(Effect::Speed), player.account_id().unwrap_or_default(),
        player.locale().unwrap_or_default())
}

#[event]
fn chat(player: Player) -> Answer {
    if player.is_sneaking() && player.is_flying() && player.has_effect(Effect::Speed)
        && player.account_id().is_some() && player.locale().as_deref() == Some("es_MX") {
        deny("Ready to race")
    } else {
        allow()
    }
}

#[command("Starts or stops flying")]
fn arena_fly(player: Player, flying: bool, allowed: bool) {
    if allowed {
        player.allow_flight(true);
    }
    player.set_flying(flying);
}

#[command("Moves into the arena")]
fn arena_move(player: Player, world: String) {
    player.send_to_world(world);
}

#[command("Clears the previous fall")]
fn arena_land(player: Player) {
    player.reset_fall_distance();
}

#[command("Adds a speed boost")]
fn arena_speed(player: Player) {
    player.add_effect(Effect::Speed, 1, 3, false);
}

#[command("Adds a shield")]
fn arena_shield(player: Player, enabled: bool) {
    player.set_absorption(if enabled { 6.0 } else { 0.0 });
}

#[command("Deals test damage")]
fn arena_hit(player: Player) {
    player.hurt(4.0);
}

#[command("Changes the uniform")]
fn arena_uniform(player: Player, valid: bool) {
    let size = if valid { 64 * 64 * 4 } else { 4 };
    player.set_skin(&vec![255; size], true);
    player.set_always_show_name_tag(false);
}

#[command("Shows names again")]
fn arena_names(player: Player) {
    player.set_always_show_name_tag(true);
}

#[command("Drops prizes")]
fn arena_prizes(player: Player) {
    if let Some(position) = player.position() {
        drop_item_with_motion(position, "gold_ingot", [0.0; 3], 20);
        drop_item_with_motion([4.5, 64.5, 0.5], "diamond", [0.25, 0.2, 0.0], 20);
        drop_item_with_motion(position, "emerald", [0.0; 3], 32_767);
        drop_item_with_motion(position, "apple", [f32::NAN, 0.0, 0.0], 20);
    }
}
"#;
        build(&written("arena_controls", source), "arena_controls")
    });
    plugin("arena_controls", code)
}

#[test]
fn arena_plugins_read_the_live_player_and_the_state_in_a_cancelable_event() {
    let mut server = server(GameMode::Survival, [arena_controls()]);
    let arena_modules = [arena_controls()]
        .into_iter()
        .collect::<Plugins>()
        .add_to(Modules::default());
    server
        .add_template(
            "arena",
            GameMode::Survival,
            complete(arena_modules, |_| true),
        )
        .unwrap();
    let profile = |name: &str, uuid, xuid: &str| meow_player::PlayerProfile {
        name: name.to_owned(),
        uuid,
        xuid: xuid.to_owned(),
        play_fab_id: String::new(),
        skin: Arc::default(),
    };
    let locale = meow_protocol::client_locale(br#"{"LanguageCode":"es_MX"}"#);
    let ana = server.join_as_with_locale(profile("Ana", [1; 16], "42"), locale);
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["false:false:false:xuid:42:es_MX"]
    );

    server.run(ana, "/arena-fly true false");
    assert!(!server.player(ana).unwrap().is_flying());
    server.run(ana, "/arena-fly true true");
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet, GamePacket::UpdateAbilities(abilities)
            if abilities.layers.iter().any(|layer| layer.values & meow_protocol::ABILITY_FLYING != 0)
    )));
    server.press(ana, INPUT_START_SNEAKING);
    server.run(ana, "/arena-speed");
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["true:true:true:xuid:42:es_MX"]
    );
    server.packets(ana);
    server.say(ana, "start");
    assert_eq!(server.messages(ana), ["Ready to race"]);

    server.ticks(4);
    server.press(ana, INPUT_STOP_SNEAKING);
    server.run(ana, "/arena-fly false false");
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["false:false:false:xuid:42:es_MX"]
    );

    server.run(ana, "/arena-move arena");
    server.tick();
    assert_eq!(server.whereabouts(ana), Some("arena"));
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["false:false:false:xuid:42:es_MX"]
    );
    server.run(ana, "/arena-move world");
    server.tick();
    assert_eq!(server.whereabouts(ana), Some("world"));
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["false:false:false:xuid:42:es_MX"]
    );
    server.leave(ana);
    let renamed = server.join_as(profile("Runner", [2; 16], "42"));
    assert_eq!(
        server.run(renamed, "/arena-state"),
        ["false:false:false:xuid:42:"]
    );
    let offline = server.join_as(profile("Ben", [3; 16], ""));
    assert_eq!(
        server.run(offline, "/arena-state"),
        ["false:false:false:uuid:03030303-0303-0303-0303-030303030303:"]
    );
}

#[test]
fn arena_plugins_clear_a_fall_and_grant_a_shield() {
    let mut server = server(GameMode::Survival, [arena_controls()]);
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    let [x, y, z] = SPAWN;
    for id in [ana, ben] {
        for height in [4.0, 8.0, 12.0, 8.0, 4.0] {
            server.walk_to(id, [x, y + height, z]);
        }
        assert!(server.player(id).unwrap().fallen_distance() > 7.0);
        if id == ana {
            server.run(id, "/arena-land");
            assert_eq!(server.player(id).unwrap().fallen_distance(), 0.0);
            server.walk_to(id, [x, y + 2.0, z]);
            server.run(id, "/arena-land");
        }
        server.walk_to(id, [x, y, z]);
    }
    assert_eq!(server.player(ana).unwrap().health(), 20.0);
    assert!(server.player(ben).unwrap().health() < 20.0);
    server.ticks(10);
    server.packets(ana);

    server.run(ana, "/arena-shield true");
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet, GamePacket::UpdateAttributes(update)
            if update.attributes.iter().any(|attr| attr.name == "minecraft:absorption"
                && (attr.value - 6.0).abs() < f32::EPSILON)
    )));
    server.run(ana, "/arena-hit");
    assert_eq!(server.player(ana).unwrap().absorption(), 2.0);
    assert_eq!(server.player(ana).unwrap().health(), 20.0);
    server.run(ana, "/arena-shield false");
    assert_eq!(server.player(ana).unwrap().absorption(), 0.0);
}

#[test]
fn arena_plugins_send_a_live_uniform_once_per_viewer_and_keep_the_name_available() {
    let mut server = server(GameMode::Survival, [arena_controls()]);
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.tick();
    let uuid = server.level().profile(ana).unwrap().uuid;
    server.packets(ana);
    server.packets(ben);

    server.run(ana, "/arena-uniform true");
    server.tick();
    for viewer in [ana, ben] {
        let packets = server.packets(viewer);
        let skins: Vec<_> = packets
            .iter()
            .filter(|packet| {
                matches!(
                    packet, GamePacket::PlayerSkin(id, skin)
                        if *id == uuid && skin.slim_arms && skin.image.data.len() == 16_384
                )
            })
            .collect();
        assert_eq!(skins.len(), 1);
        let mut bytes = bytes::BytesMut::new();
        skins[0].encode(&mut bytes).unwrap();
        assert_eq!(bytes[0], 93);
        assert_eq!(&bytes[bytes.len() - 2..], &[0, 0]);
        println!(
            "Uniform packet: {} bytes per player before compression",
            bytes.len()
        );
        if viewer == ben {
            assert!(packets.iter().any(|packet| matches!(
                packet, GamePacket::SetActorData(data)
                    if data.runtime_id == ana
                        && data.metadata.0.get(&METADATA_ALWAYS_SHOW_NAME) == Some(&MetadataValue::Byte(0))
                        && data.metadata.0.get(&METADATA_NAME) == Some(&MetadataValue::String("Ana".to_owned()))
            )));
        }
    }

    server.run(ana, "/arena-uniform true");
    server.run(ana, "/arena-uniform false");
    assert!(
        !server
            .packets(ben)
            .iter()
            .any(|packet| matches!(packet, GamePacket::PlayerSkin(..)))
    );
    server.run(ana, "/arena-names");
    server.tick();
    assert!(server.packets(ben).iter().any(|packet| matches!(
        packet, GamePacket::SetActorData(data)
            if data.runtime_id == ana
                && data.metadata.0.get(&METADATA_ALWAYS_SHOW_NAME) == Some(&MetadataValue::Byte(1))
    )));

    let late = server.join("Cleo");
    assert!(server.packets(late).iter().any(|packet| matches!(
        packet, GamePacket::PlayerList(PlayerList::Add(entries))
            if entries.iter().any(|entry| entry.uuid == uuid && entry.skin.slim_arms)
    )));
}

#[test]
fn arena_plugins_drop_pickupable_prizes_after_a_delay() {
    let mut server = server(GameMode::Survival, [arena_controls()]);
    let ana = server.join("Ana");
    server.packets(ana);
    server.run(ana, "/arena-prizes");
    server.tick();
    let packets = server.packets(ana);
    let drops: Vec<_> = packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::AddItemActor(drop) => Some(drop),
            _ => None,
        })
        .collect();
    assert_eq!(drops.len(), 2);
    assert!(drops.iter().any(|drop| drop.velocity[0] > 0.1));
    server.ticks(18);
    assert!(
        !server
            .packets(ana)
            .iter()
            .any(|packet| matches!(packet, GamePacket::TakeItemActor(_)))
    );
    server.ticks(2);
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet, GamePacket::TakeItemActor(item) if item.taker_runtime_id == ana
    )));
}

#[test]
fn the_example_greets_and_guards_the_floor() {
    let mut server = server(GameMode::Creative, [plugin("welcome", welcome())]);
    let ana = server.join("Ana");
    let greeting = "Welcome, Ana!".to_owned();
    assert!(server.messages(ana).contains(&greeting));

    server.break_block(ana, FLOOR);
    server.tick();
    let messages = server.messages(ana);
    assert!(messages.iter().any(|text| text == "You cannot break that"));
    assert!(messages.iter().any(|text| text == "The floor stays"));
}

#[test]
fn an_operator_lists_the_plugins() {
    let mut server = server(GameMode::Creative, [plugin("welcome", welcome())]);
    assert_eq!(server.console("plugins"), ["Plugins (1): welcome"]);
}

#[test]
fn a_command_reads_its_arguments_and_waits() {
    let mut server = server(GameMode::Survival, [plugin("welcome", welcome())]);
    let ana = server.join("Ana");
    server.fall(ana, 12.0);
    let hurt = server.player(ana).map_or(0.0, |player| player.health());
    assert!(hurt < 20.0);

    let answers = server.run(ana, "/heal 1");
    assert_eq!(answers, ["Healed"]);
    let healed = server.player(ana).map_or(0.0, |player| player.health());
    assert!((healed - hurt - 1.0).abs() < 0.01);

    server.messages(ana);
    server.ticks(55);
    let question = "Feeling better?".to_owned();
    assert!(!server.messages(ana).contains(&question));
    server.ticks(10);
    assert!(server.messages(ana).contains(&question));
}

#[test]
fn a_wrong_argument_never_reaches_the_plugin() {
    let mut server = server(GameMode::Creative, [plugin("welcome", welcome())]);
    let ana = server.join("Ana");
    for line in ["/heal 256", "/heal -1", "/heal lots"] {
        let answers = server.run(ana, line);
        assert!(!answers.contains(&"Healed".to_owned()), "{line}");
        assert!(!answers.is_empty(), "{line}");
    }
}

#[test]
fn an_endless_plugin_is_turned_off_and_the_world_goes_on() {
    let endless = handmade(r#"(func (export "xo1:event:chat") (loop $again (br $again)))"#);
    let mut server = server(GameMode::Creative, [plugin("endless", &endless)]);
    let ana = server.join("Ana");
    for _ in 0..3 {
        server.messages(ana);
        server.say(ana, "hello");
        assert!(!server.messages(ana).contains(&"<Ana> hello".to_owned()));
        server.ticks(40);
    }
    server.say(ana, "hello");
    assert!(server.messages(ana).contains(&"<Ana> hello".to_owned()));
}

#[test]
fn a_plugin_that_never_stops_asking_is_turned_off() {
    let asking = handmade(
        r#"(data (i32.const 64) "\01\00")
        (func (export "xo1:event:join")
            (loop $again (call $send (i32.const 64) (i32.const 2)) (br $again)))"#,
    );
    let mut server = server(GameMode::Creative, [plugin("asking", &asking)]);
    for name in ["Ana", "Ben", "Cleo", "Dan"] {
        let id = server.join(name);
        server.tick();
        assert!(server.player(id).is_some());
    }
}

#[test]
fn nonsense_from_a_plugin_does_not_stop_the_world() {
    let bodies = [
        r#"(data (i32.const 64) "\ff\ff\ff") (func (export "xo1:event:join") (call $send (i32.const 64) (i32.const 3)))"#,
        r#"(func (export "xo1:event:join") (call $send (i32.const -8) (i32.const 64)))"#,
        r#"(func (export "xo1:event:join") (call $send (i32.const 64) (i32.const -1)))"#,
        r#"(func (export "xo1:event:join") unreachable)"#,
        r#"(func (export "xo1:event:join") (drop (memory.grow (i32.const 65000))) (i32.store (i32.const 200000000) (i32.const 1)))"#,
        r#"(func (export "xo1:event:join") (drop (call $write (i32.const 4) (i32.const 0) (i32.const -1) (i32.const 8))))"#,
    ];
    for body in bodies {
        let mut server = server(GameMode::Creative, [plugin("nonsense", &handmade(body))]);
        let ana = server.join("Ana");
        server.ticks(3);
        assert!(server.player(ana).is_some(), "{body}");
    }
}

#[test]
fn a_refusal_from_one_plugin_is_enough() {
    let refuses = handmade(
        r#"(data (i32.const 64) "\02\01\02no")
        (func (export "xo1:event:chat") (call $send (i32.const 64) (i32.const 5)))"#,
    );
    let mut server = server(
        GameMode::Creative,
        [plugin("welcome", welcome()), plugin("refuses", &refuses)],
    );
    let ana = server.join("Ana");
    server.messages(ana);
    server.say(ana, "hello");
    assert_eq!(server.messages(ana), ["no"]);
}

#[test]
fn files_that_are_not_plugins_are_refused() {
    assert!(matches!(
        Plugin::load("noise", b"not a plugin"),
        Err(PluginError::Sandbox(_))
    ));
    assert!(matches!(
        Plugin::load("empty", &handmade("")),
        Err(PluginError::Empty)
    ));
    let newer = handmade(r#"(func (export "xo2:event:join"))"#);
    assert!(matches!(
        Plugin::load("newer", &newer),
        Err(PluginError::OtherVersion(_))
    ));
    let unknown = handmade(r#"(func (export "xo1:event:dance"))"#);
    assert!(matches!(
        Plugin::load("unknown", &unknown),
        Err(PluginError::OtherVersion(_))
    ));
    let endless = handmade(
        r#"(func (export "_initialize") (loop $again (br $again))) (func (export "xo1:event:join"))"#,
    );
    assert!(Plugin::load("endless", &endless).is_err());
}

static FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_folder(plugins: Vec<Plugin>) {
    *FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct Folder;

impl Module for Folder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn a_reload_changes_only_the_plugins_that_changed() {
    let refusing = |word: &str| {
        handmade(&format!(
            r#"(data (i32.const 64) "\02\01\02{word}")
            (func (export "xo1:event:chat") (call $send (i32.const 64) (i32.const 5)))"#
        ))
    };
    change_folder(vec![plugin("words", &refusing("no"))]);
    let modules = Plugins::default().add_to(Modules::default().with(|| Folder));
    let mut server = match TestServer::with_modules(GameMode::Survival, &modules) {
        Ok(server) => server,
        Err(err) => unreachable!("{err}"),
    };
    server.start();
    let ana = server.join("Ana");
    server.messages(ana);
    server.say(ana, "hello");
    assert_eq!(server.messages(ana), ["no"]);
    assert_ne!(server.run(ana, "/heal"), ["Healed"]);

    change_folder(vec![plugin("welcome", welcome())]);
    assert!(server.reload_options().is_ok());
    server.messages(ana);
    server.say(ana, "hello");
    assert_eq!(server.messages(ana), ["<Ana> hello"]);
    assert_eq!(server.run(ana, "/heal"), ["Healed"]);

    change_folder(vec![
        plugin("welcome", welcome()),
        plugin("words", &refusing("ay")),
    ]);
    assert!(server.reload_options().is_ok());
    server.ticks(65);
    let messages = server.messages(ana);
    assert!(messages.contains(&"Feeling better?".to_owned()));
    server.say(ana, "hello");
    assert_eq!(server.messages(ana), ["ay"]);

    change_folder(Vec::new());
    assert!(server.reload_options().is_ok());
    assert_ne!(server.run(ana, "/heal"), ["Healed"]);
}

#[test]
fn a_plugin_remembers_between_events_commands_and_timers() {
    let mut server = server(GameMode::Creative, [plugin("welcome", welcome())]);
    let ana = server.join("Ana");
    assert_eq!(server.run(ana, "/visits"), ["1 visits"]);
    let ben = server.join("Ben");
    assert_eq!(server.run(ben, "/visits"), ["2 visits"]);
}

#[test]
fn a_timer_changes_what_the_plugin_remembers() {
    let countdown = plugin("countdown", &example("countdown"));
    let mut server = server(GameMode::Creative, [countdown]);
    let ana = server.join("Ana");
    server.messages(ana);
    for _ in 0..2 {
        assert!(server.run(ana, "/countdown 2").is_empty());
        assert_eq!(server.run(ana, "/countdown 9"), ["It is already counting"]);
        server.ticks(100);
        assert_eq!(server.messages(ana), ["2", "1", "Go!"]);
    }
}

fn dig(server: &mut TestServer, id: u64, position: [i32; 3], ticks: u32) {
    server.break_block(id, position);
    for _ in 0..ticks {
        server.input(id, |_| {});
        server.tick();
    }
    server.input(id, |input| {
        input.block_actions.push(BlockAction {
            action: BLOCK_ACTION_PREDICT_DESTROY,
            position,
            face: 1,
        });
    });
    server.tick();
}

#[test]
fn the_example_shows_screens_gives_items_fills_and_restores_state() {
    let mut server = server(GameMode::Adventure, [plugin("welcome", welcome())]);
    let ana = server.join("Ana");
    let join_packets = server.packets(ana);
    assert!(
        join_packets
            .iter()
            .any(|packet| *packet == GamePacket::SetTitle(SetTitle::Title("Welcome!".to_owned())))
    );

    assert!(server.hold(ana, "dirt", 10));
    server.packets(ana);
    assert_eq!(server.run(ana, "/snow-round"), ["Ready"]);

    let packets = server.packets(ana);
    let titles: Vec<&SetTitle> = packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::SetTitle(title) => Some(title),
            _ => None,
        })
        .collect();
    assert_eq!(
        titles,
        [
            &SetTitle::Times {
                fade_in: 0,
                stay: 20,
                fade_out: 5,
            },
            &SetTitle::Title("Go!".to_owned()),
            &SetTitle::Subtitle("Last one wins".to_owned()),
            &SetTitle::ActionBar("Snow breaker ready".to_owned()),
        ]
    );
    assert!(packets.iter().any(|packet| {
        matches!(packet, GamePacket::PlaySound(sound) if sound.name == "random.click")
    }));

    let session = server.player(ana).unwrap();
    let sidebar = session.sidebar().unwrap();
    assert_eq!(sidebar.title(), "Spleef");
    assert_eq!(sidebar.lines(), ["Players: 1", "Floor: snow"]);
    assert_eq!(session.game_mode(), GameMode::Survival);
    assert_eq!(session.position(), [4.0, 64.0, 4.0]);
    assert_eq!(server.block_at([3, 63, 3]), Some("minecraft:snow"));
    assert_eq!(server.block_at([5, 63, 5]), Some("minecraft:snow"));

    let inventory = session.inventory();
    assert_eq!(inventory.held_slot(), 0);
    let shovel = inventory.held().unwrap();
    assert_eq!(
        server.level().item_name(shovel),
        Some("minecraft:diamond_shovel")
    );
    assert_eq!(shovel.count, 1);
    assert_eq!(shovel.custom_name(), Some("Snow breaker"));
    assert!(shovel.is_unbreakable());
    assert_eq!(shovel.enchantment_level(Enchantment::Efficiency), 5);
    let apple = inventory.slot(1).unwrap();
    assert_eq!(server.level().item_name(apple), Some("minecraft:apple"));
    assert_eq!(apple.count, 1);
    let bread = inventory.slot(2).unwrap();
    assert_eq!(server.level().item_name(bread), Some("minecraft:bread"));
    assert_eq!(bread.count, 2);

    server.select(ana, 1);
    server.tick();
    server.messages(ana);
    dig(&mut server, ana, [4, 63, 4], 25);
    assert!(
        server
            .messages(ana)
            .iter()
            .any(|text| text == "Use the shovel")
    );
    assert_eq!(server.block_at([4, 63, 4]), Some("minecraft:snow"));

    server.select(ana, 0);
    server.tick();
    dig(&mut server, ana, [4, 63, 4], 5);
    assert_eq!(server.block_at([4, 63, 4]), Some("minecraft:air"));

    assert_eq!(
        server.run(ana, "/leave-round"),
        ["Some(Survival):diamond_shovel"]
    );
    let restored = server.player(ana).unwrap();
    assert!(restored.sidebar().is_none());
    assert_eq!(restored.game_mode(), GameMode::Adventure);
    assert_eq!(restored.position(), SPAWN);
    let dirt = restored.inventory().held().unwrap();
    assert_eq!(server.level().item_name(dirt), Some("minecraft:dirt"));
    assert_eq!(dirt.count, 10);
}

#[test]
fn unknown_names_do_nothing_and_do_not_break_the_world() {
    let unknown = handmade(
        r#"(data (i32.const 64) "\00\04\01\07unicorn\01\00\00\00")
        (data (i32.const 128) "\00\0f\01\00\01\0ediamond_shovel\01\00\00\01\05bogus\01")
        (data (i32.const 192) "\00\05\06\7e\06\07unicorn")
        (data (i32.const 256) "\00\12\06\7e\06\08\7e\08\07unicorn")
        (data (i32.const 320) "\00\0b\01\0bnot..asound")
        (data (i32.const 384) "\00\0b\01\09bad sound")
        (func (export "xo1:event:join")
            (call $send (i32.const 64) (i32.const 15))
            (call $send (i32.const 64) (i32.const 15))
            (call $send (i32.const 128) (i32.const 31))
            (call $send (i32.const 128) (i32.const 31))
            (call $send (i32.const 192) (i32.const 13))
            (call $send (i32.const 192) (i32.const 13))
            (call $send (i32.const 256) (i32.const 16))
            (call $send (i32.const 256) (i32.const 16))
            (call $send (i32.const 320) (i32.const 15))
            (call $send (i32.const 320) (i32.const 15))
            (call $send (i32.const 384) (i32.const 13))
            (call $send (i32.const 384) (i32.const 13)))"#,
    );
    let mut server = server(GameMode::Survival, [plugin("unknown", &unknown)]);
    let ana = server.join("Ana");
    server.tick();
    assert_eq!(server.block_at(FLOOR), Some("minecraft:stone"));
    assert!(
        !server
            .packets(ana)
            .iter()
            .any(|packet| matches!(packet, GamePacket::PlaySound(_)))
    );
    let session = server.player(ana).unwrap();
    let shovel = session.inventory().slot(0).unwrap();
    assert_eq!(
        server.level().item_name(shovel),
        Some("minecraft:diamond_shovel")
    );
    assert!(shovel.enchantments().is_empty());
    assert!(session.inventory().slot(1).is_none());
}

#[test]
fn out_of_range_and_invalid_orders_from_a_plugin_are_ignored() {
    let invalid = handmade(
        r#"(data (i32.const 64) "\00\12\00\7e\00\d0\0f\7e\d0\0f\04snow")
        (data (i32.const 128) "\00\04\01\05apple\88\27\00\00\00")
        (data (i32.const 192) "\00\04\01\05apple\00\00\00\00")
        (data (i32.const 256) "\00\0f\01\24\01\05apple\01\00\00\00")
        (data (i32.const 320) "\00\10\01\09")
        (data (i32.const 384) "\00\03\01\00\00\c0\7f\00\00\80\42\00\00\00\00")
        (data (i32.const 448) "\00\09\01\07TooMany\10\01a\01a\01a\01a\01a\01a\01a\01a\01a\01a\01a\01a\01a\01a\01a\01a")
        (func (export "xo1:event:join")
            (call $send (i32.const 64) (i32.const 15))
            (call $send (i32.const 128) (i32.const 14))
            (call $send (i32.const 192) (i32.const 13))
            (call $send (i32.const 256) (i32.const 15))
            (call $send (i32.const 320) (i32.const 4))
            (call $send (i32.const 384) (i32.const 15))
            (call $send (i32.const 448) (i32.const 44)))"#,
    );
    let mut server = server(GameMode::Survival, [plugin("invalid", &invalid)]);
    let ana = server.join("Ana");
    server.tick();
    assert_eq!(server.block_at(FLOOR), Some("minecraft:stone"));
    let session = server.player(ana).unwrap();
    assert_eq!(session.position(), SPAWN);
    assert_eq!(session.inventory().held_slot(), 0);
    assert!(session.inventory().slot(0).is_none());
    assert!(session.sidebar().is_none());
}

#[test]
fn judges_defer_new_orders_and_departed_players_do_nothing() {
    let deferred = handmade(
        r#"(data (i32.const 64) "\00\0c\01\02")
        (data (i32.const 128) "\00\0f\01\00\00")
        (data (i32.const 192) "\00\0c\63\03")
        (data (i32.const 256) "\00\0b\63\0crandom.click")
        (func (export "xo1:event:chat")
            (call $send (i32.const 64) (i32.const 4))
            (call $send (i32.const 128) (i32.const 5))
            (call $send (i32.const 192) (i32.const 4))
            (call $send (i32.const 256) (i32.const 16)))"#,
    );
    let mut server = server(GameMode::Creative, [plugin("deferred", &deferred)]);
    let ana = server.join("Ana");
    assert!(server.hold(ana, "dirt", 5));
    server.say(ana, "hi");
    assert_eq!(server.player(ana).unwrap().game_mode(), GameMode::Creative);
    assert!(server.player(ana).unwrap().inventory().slot(0).is_some());
    server.tick();
    let session = server.player(ana).unwrap();
    assert_eq!(session.game_mode(), GameMode::Adventure);
    assert!(session.inventory().slot(0).is_none());
}

#[test]
fn a_plugin_fills_a_limited_number_of_blocks_in_one_tick() {
    let greedy = handmade(
        r#"(data (i32.const 64) "\00\12\00\7e\00\3e\7e\3e\04snow")
        (data (i32.const 128) "\00\12\00\80\01\00\00\80\01\00\04snow")
        (func (export "xo1:event:chat")
            (local $times i32)
            (loop $again
                (call $send (i32.const 64) (i32.const 13))
                (local.set $times (i32.add (local.get $times) (i32.const 1)))
                (br_if $again (i32.lt_u (local.get $times) (i32.const 300))))
            (call $send (i32.const 128) (i32.const 15)))"#,
    );
    let mut server = server(GameMode::Creative, [plugin("greedy", &greedy)]);
    let ana = server.join("Ana");
    server.say(ana, "now");
    server.tick();
    assert_eq!(server.block_at([0, 63, 0]), Some("minecraft:snow"));
    assert_eq!(server.block_at([0, 64, 0]), Some("minecraft:air"));
}

const HEARING: &str = r#"use meow::*;

#[event]
fn break_block(block: Block) -> Answer {
    if block.is("slime") {
        return allow().without_drops();
    }
    allow()
}

#[event]
fn click_block(player: Player, block: Block) -> Answer {
    player.message(format!("clicked:{}", block.name()));
    if block.is("chest") {
        return deny("no chest");
    }
    if block.is("emerald_block") {
        return deny("no emerald");
    }
    allow()
}

#[event]
fn drop_item(player: Player, item: String) -> Answer {
    player.message(format!("drop:{item}"));
    if item == "diamond" {
        return deny("keep diamonds");
    }
    allow()
}

#[event]
fn hurt(player: Player, attacker: Option<Player>, amount: f32) -> Answer {
    match attacker {
        Some(other) => {
            player.message(format!("hurt:{}:{}", other.name(), amount > 0.0));
            if other.name() == "Guard" {
                return deny("peace");
            }
        }
        None => {
            player.message(format!("hurt:env:{}", amount > 0.0));
            if amount > 15.0 {
                return deny("soft landing");
            }
        }
    }
    allow()
}

#[event]
fn moved(player: Player, position: Position) {
    let x = position.x.floor() as i32;
    let z = position.z.floor() as i32;
    player.message(format!("moved:{x},{z}"));
}

#[event]
fn death(player: Player, killer: Option<Player>) {
    match killer {
        Some(killer) => broadcast(format!("death:{}:{}", player.name(), killer.name())),
        None => broadcast(format!("death:{}:none", player.name())),
    }
}

#[event]
fn respawn(player: Player) {
    player.message("respawned");
}
"#;

fn hearing() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("hearing", HEARING), "hearing"))
}

#[test]
fn break_block_can_allow_without_drops() {
    let mut server = server(GameMode::Survival, [plugin("hearing", hearing())]);
    let ana = server.join("Ana");
    server.console("fill 3 64 0 3 64 0 slime");
    server.console("fill 4 64 0 4 64 0 tnt");
    server.tick();
    assert_eq!(server.block_at([3, 64, 0]), Some("minecraft:slime"));
    assert_eq!(server.block_at([4, 64, 0]), Some("minecraft:tnt"));

    server.break_block(ana, [3, 64, 0]);
    server.tick();
    assert_eq!(server.block_at([3, 64, 0]), Some("minecraft:air"));
    assert_eq!(server.level().dropped_items().iter().count(), 0);

    server.break_block(ana, [4, 64, 0]);
    server.tick();
    assert_eq!(server.block_at([4, 64, 0]), Some("minecraft:air"));
    assert_eq!(server.level().dropped_items().iter().count(), 1);
}

#[test]
fn click_block_and_drop_item_can_allow_or_refuse() {
    let mut server = server(GameMode::Survival, [plugin("hearing", hearing())]);
    let ana = server.join("Ana");
    server.console("fill 2 64 0 2 64 0 chest");
    server.console("fill 2 64 1 2 64 1 barrel");
    server.tick();

    server.messages(ana);
    server.click_block(ana, [2, 64, 0]);
    server.tick();
    assert_eq!(server.player(ana).unwrap().open_container(), None);
    let messages = server.messages(ana);
    assert!(messages.contains(&"no chest".to_owned()));
    assert!(messages.contains(&"clicked:chest".to_owned()));

    server.click_block(ana, [2, 64, 1]);
    server.tick();
    assert_eq!(
        server.player(ana).unwrap().open_container(),
        Some([2, 64, 1])
    );
    assert!(server.messages(ana).contains(&"clicked:barrel".to_owned()));
    server.close_window(ana);
    server.tick();

    server.ticks(20);
    server.console("fill 2 64 1 2 64 1 emerald_block");
    assert!(server.hold(ana, "stone", 1));
    server.tick();
    server.messages(ana);
    server.click_block(ana, [2, 64, 1]);
    server.tick();
    assert_eq!(server.block_at([2, 65, 1]), Some("minecraft:air"));
    assert!(server.player(ana).unwrap().inventory().held().is_some());
    let messages = server.messages(ana);
    assert!(messages.contains(&"no emerald".to_owned()));
    assert!(messages.contains(&"clicked:emerald_block".to_owned()));

    server.ticks(20);
    assert!(server.hold(ana, "diamond", 1));
    server.messages(ana);
    server.drop_held(ana);
    server.tick();
    assert!(server.player(ana).unwrap().inventory().held().is_some());
    assert_eq!(server.level().dropped_items().iter().count(), 0);
    let messages = server.messages(ana);
    assert!(messages.contains(&"keep diamonds".to_owned()));
    assert!(messages.contains(&"drop:diamond".to_owned()));

    assert!(server.hold(ana, "apple", 1));
    server.messages(ana);
    server.drop_held(ana);
    server.tick();
    assert!(server.player(ana).unwrap().inventory().held().is_none());
    assert_eq!(server.level().dropped_items().iter().count(), 1);
    assert!(server.messages(ana).contains(&"drop:apple".to_owned()));
}

#[test]
fn hurt_death_and_respawn_are_heard_and_hurt_can_refuse() {
    let mut server = server(GameMode::Survival, [plugin("hearing", hearing())]);
    let ana = server.join("Ana");
    let guard = server.join("Guard");
    let ben = server.join("Ben");
    server.tick();

    server.messages(ana);
    server.messages(guard);
    server.attack(guard, ana);
    server.tick();
    assert_eq!(server.player(ana).unwrap().health(), 20.0);
    assert!(server.messages(guard).contains(&"peace".to_owned()));
    assert!(server.messages(ana).contains(&"hurt:Guard:true".to_owned()));

    server.fall(ana, 25.0);
    server.tick();
    assert_eq!(server.player(ana).unwrap().health(), 20.0);
    let messages = server.messages(ana);
    assert!(messages.contains(&"soft landing".to_owned()));
    assert!(messages.contains(&"hurt:env:true".to_owned()));

    server.fall(ana, 18.0);
    server.ticks(15);
    assert!(server.player(ana).unwrap().health() < 10.0);
    assert!(server.hold(ben, "diamond_sword", 1));
    server.messages(ana);
    server.messages(ben);
    server.attack(ben, ana);
    server.tick();
    assert!(!server.player(ana).unwrap().is_alive());
    assert!(server.messages(ben).contains(&"death:Ana:Ben".to_owned()));
    assert!(server.messages(ana).contains(&"hurt:Ben:true".to_owned()));

    server.messages(ana);
    server.respawn(ana);
    server.tick();
    assert!(server.player(ana).unwrap().is_alive());
    assert!(server.messages(ana).contains(&"respawned".to_owned()));

    server.messages(ana);
    server.console("kill Ben");
    server.tick();
    assert!(server.messages(ana).contains(&"death:Ben:none".to_owned()));
}

#[test]
fn moved_only_fires_on_new_block_and_costs_no_call_when_not_exported() {
    let mut world = server(GameMode::Creative, [plugin("hearing", hearing())]);
    let ana = world.join("Ana");
    world.tick();
    world.messages(ana);

    world.walk_to(ana, [0.8, 64.0, 0.8]);
    world.tick();
    assert!(world.messages(ana).is_empty());

    world.walk_to(ana, [1.2, 64.0, 0.5]);
    world.tick();
    assert_eq!(world.messages(ana), ["moved:1,0"]);

    world.walk_to(ana, [1.8, 64.0, 0.8]);
    world.tick();
    assert!(world.messages(ana).is_empty());

    world.walk_to(ana, [1.5, 64.0, 1.3]);
    world.tick();
    assert_eq!(world.messages(ana), ["moved:1,1"]);

    let no_moved = handmade(
        r#"(data (i32.const 64) "\02\01\02ok")
        (func (export "xo1:event:chat") (call $send (i32.const 64) (i32.const 5)))"#,
    );
    let mut world = server(GameMode::Creative, [plugin("no_moved", &no_moved)]);
    let ana = world.join("Ana");
    world.tick();
    for step in 1..=5 {
        world.walk_to(ana, [step as f32 + 0.5, 64.0, 0.5]);
        world.tick();
    }
    world.messages(ana);
    world.say(ana, "hi");
    assert_eq!(world.messages(ana), ["ok"]);

    let traps_on_move = handmade(
        r#"(data (i32.const 64) "\02\01\02ok")
        (func (export "xo1:event:chat") (call $send (i32.const 64) (i32.const 5)))
        (func (export "xo1:event:moved") unreachable)"#,
    );
    let mut world = server(GameMode::Creative, [plugin("traps", &traps_on_move)]);
    let ana = world.join("Ana");
    world.tick();
    for offset in [0.6, 0.7, 0.8, 0.9] {
        world.walk_to(ana, [offset, 64.0, 0.5]);
        world.tick();
    }
    world.messages(ana);
    world.say(ana, "still here");
    assert_eq!(world.messages(ana), ["ok"]);
}

#[test]
fn without_drops_acts_like_allow_in_other_events() {
    let silent_allow = handmade(
        r#"(data (i32.const 64) "\02\05")
        (func (export "xo1:event:chat") (call $send (i32.const 64) (i32.const 2)))
        (func (export "xo1:event:click_block") (call $send (i32.const 64) (i32.const 2)))"#,
    );
    let mut server = server(GameMode::Creative, [plugin("silent", &silent_allow)]);
    let ana = server.join("Ana");
    server.console("fill 2 64 0 2 64 0 chest");
    server.tick();
    server.messages(ana);
    server.say(ana, "hello");
    assert_eq!(server.messages(ana), ["<Ana> hello"]);

    server.click_block(ana, [2, 64, 0]);
    server.tick();
    assert_eq!(
        server.player(ana).unwrap().open_container(),
        Some([2, 64, 0])
    );
}

#[test]
fn a_failed_plugin_only_blocks_the_call_where_it_failed() {
    let failing = handmade(
        r#"(func (export "xo1:event:click_block") unreachable)
        (func (export "xo1:event:drop_item") unreachable)
        (func (export "xo1:event:hurt") unreachable)
        (func (export "xo1:event:break_block") unreachable)"#,
    );
    let mut server = server(GameMode::Survival, [plugin("failing", &failing)]);
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.console("fill 2 64 0 2 64 0 chest");
    server.console("fill 3 64 0 3 64 0 tnt");
    assert!(server.hold(ana, "apple", 1));
    server.tick();

    server.click_block(ana, [2, 64, 0]);
    server.tick();
    assert_eq!(server.player(ana).unwrap().open_container(), None);

    server.drop_held(ana);
    server.tick();
    assert!(server.player(ana).unwrap().inventory().held().is_some());

    server.attack(ben, ana);
    server.ticks(3);
    assert_eq!(server.player(ana).unwrap().health(), 20.0);

    server.drop_held(ana);
    server.tick();
    assert!(server.player(ana).unwrap().inventory().held().is_none());

    server.attack(ben, ana);
    server.tick();
    assert!(server.player(ana).unwrap().health() < 20.0);

    server.break_block(ana, [3, 64, 0]);
    server.tick();
    assert_eq!(server.block_at([3, 64, 0]), Some("minecraft:air"));

    server.click_block(ana, [2, 64, 0]);
    server.tick();
    assert_eq!(
        server.player(ana).unwrap().open_container(),
        Some([2, 64, 0])
    );
}

fn message_formats_code() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| {
        let source = r#"
use meow::*;

#[event]
fn join_message(player: Player) -> Option<String> {
    let name = player.name();
    match name.as_str() {
        "Quiet" => Some(String::new()),
        "Vanilla" => None,
        _ => Some(format!("§a+ {name}")),
    }
}

#[event]
fn leave_message(name: String) -> Option<String> {
    match name.as_str() {
        "Quiet" => Some(String::new()),
        "Vanilla" => None,
        _ => Some(format!("§c- {name}")),
    }
}

#[event]
fn chat(message: String) -> Answer {
    allow_if(message != "blocked")
}

#[event]
fn chat_format(player: Player, message: String) -> Option<String> {
    match message.as_str() {
        "quiet" => Some(String::new()),
        "default" => None,
        "long" => Some("é".repeat(600)),
        _ => Some(format!("§a[Racer] {}:\n{message}", player.name())),
    }
}

#[event]
fn death_message(player: Player, killer: Option<Player>, cause: String) -> Option<String> {
    let name = player.name();
    match name.as_str() {
        "Quiet" => Some(String::new()),
        "Vanilla" => None,
        _ => {
            let killer = killer.map(|killer| killer.name()).unwrap_or_else(|| "none".to_owned());
            Some(format!("{name}/{killer}/{cause}"))
        }
    }
}

"#;
        build(&written("message_formats", source), "message_formats")
    })
}

fn speech_packets(server: &mut TestServer, id: PlayerId) -> Vec<Text> {
    server
        .packets(id)
        .into_iter()
        .filter_map(|packet| match packet {
            GamePacket::Text(text) => Some(text),
            _ => None,
        })
        .collect()
}

fn message_bytes(text: &Text) -> usize {
    let mut encoded = Default::default();
    GamePacket::Text(text.clone()).encode(&mut encoded).unwrap();
    encoded.len()
}

#[test]
fn message_formats_join_and_leave_once_across_worlds() {
    let formats = plugin("formats", message_formats_code());
    let mut server = server(GameMode::Survival, [formats.clone()]);
    let plugins: Plugins = [formats].into_iter().collect();
    server
        .add_world_with("arena", GameMode::Survival, |level| {
            plugins.add_to(Modules::default()).install_in(level)
        })
        .unwrap();
    let ben = server.join("Ben");
    let eva = server.join("Eva");
    server.console("world tp arena Eva");
    server.ticks(5);
    assert_eq!(server.whereabouts(eva), Some("arena"));
    speech_packets(&mut server, ben);
    speech_packets(&mut server, eva);

    let ana = server.join("Ana");
    let joined = Text::System("§a+ Ana".to_owned());
    assert_eq!(
        speech_packets(&mut server, ben),
        std::slice::from_ref(&joined)
    );
    assert_eq!(
        speech_packets(&mut server, ana),
        std::slice::from_ref(&joined)
    );
    server.console("world tp arena Ana");
    server.ticks(5);
    assert_eq!(server.whereabouts(ana), Some("arena"));
    for id in [ana, ben, eva] {
        assert!(speech_packets(&mut server, id).is_empty());
    }
    server.leave(ana);
    let left = Text::System("§c- Ana".to_owned());
    assert_eq!(
        speech_packets(&mut server, eva),
        std::slice::from_ref(&left)
    );
    assert!(speech_packets(&mut server, ben).is_empty());
    println!(
        "join {} bytes, leave {} bytes",
        message_bytes(&joined),
        message_bytes(&left)
    );

    let vanilla = server.join("Vanilla");
    assert!(matches!(&speech_packets(&mut server, ben)[..],
        [Text::Translation { key: "§e%multiplayer.player.joined", parameters }]
        if parameters == &["Vanilla"]));
    server.leave(vanilla);
    assert!(matches!(&speech_packets(&mut server, ben)[..],
        [Text::Translation { key: "§e%multiplayer.player.left", parameters }]
        if parameters == &["Vanilla"]));

    let quiet = server.join("Quiet");
    assert!(speech_packets(&mut server, ben).is_empty());
    server.leave(quiet);
    assert!(speech_packets(&mut server, ben).is_empty());
}

#[test]
fn message_formats_clean_chat_and_keep_the_first_answer() {
    let second = handmade(
        r#"(data (i32.const 64) "\02\02\06second")
        (func (export "xo1:event:chat_format") (call $send (i32.const 64) (i32.const 9)))"#,
    );
    let mut server = server(
        GameMode::Survival,
        [
            plugin("formats", message_formats_code()),
            plugin("second", &second),
        ],
    );
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    speech_packets(&mut server, ana);
    speech_packets(&mut server, ben);
    server.say(ana, "hi\n§cAdmin§r\u{202e}: hey");
    let formatted = Text::System("§a[Racer] Ana: hi Admin: hey".to_owned());
    for id in [ana, ben] {
        assert_eq!(
            speech_packets(&mut server, id),
            std::slice::from_ref(&formatted)
        );
    }
    println!("formatted chat {} bytes", message_bytes(&formatted));
    server.say(ana, "blocked");
    server.say(ana, "quiet");
    assert!(speech_packets(&mut server, ana).is_empty());
    assert!(speech_packets(&mut server, ben).is_empty());
    server.say(ana, "default");
    assert_eq!(
        speech_packets(&mut server, ben),
        [Text::System("second".to_owned())]
    );
    server.say(ana, "long");
    let capped = Text::System("é".repeat(meow_player::MAX_CHAT_CHARACTERS));
    assert_eq!(
        speech_packets(&mut server, ben),
        std::slice::from_ref(&capped)
    );
    println!("capped chat {} bytes", message_bytes(&capped));
}

#[test]
fn message_formats_death_with_killer_or_cause_and_can_hide_it() {
    let mut server = server(
        GameMode::Survival,
        [plugin("formats", message_formats_code())],
    );
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    let eva = server.join("Eva");
    let vanilla = server.join("Vanilla");
    let quiet = server.join("Quiet");
    server.ticks(10);
    assert!(server.hold(ben, "diamond_sword", 1));
    for id in [ana, ben, eva, vanilla, quiet] {
        server.packets(id);
    }
    server.fall(ana, 18.0);
    server.ticks(15);
    server.attack(ben, ana);
    server.tick();
    let killed = Text::System("Ana/Ben/attack".to_owned());
    assert_eq!(
        speech_packets(&mut server, ben),
        std::slice::from_ref(&killed)
    );
    let packets = server.packets(ana);
    assert!(
        packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::DeathInfo(info)
        if info.cause == "Ana/Ben/attack" && info.parameters.is_empty()))
    );
    let mut encoded = Default::default();
    for packet in packets
        .iter()
        .filter(|packet| matches!(packet, GamePacket::DeathInfo(_)))
    {
        packet.encode(&mut encoded).unwrap();
    }
    println!(
        "death message {} bytes, death screen {} bytes",
        message_bytes(&killed),
        encoded.len()
    );

    server.console("kill Eva");
    assert_eq!(
        speech_packets(&mut server, ben),
        [Text::System("Eva/none/other".to_owned())]
    );
    server.console("kill Vanilla");
    assert!(matches!(&speech_packets(&mut server, ben)[..],
        [Text::Translation { key: "death.attack.generic", parameters }]
        if parameters == &["Vanilla"]));
    assert!(
        server
            .packets(vanilla)
            .iter()
            .any(|packet| matches!(packet, GamePacket::DeathInfo(info)
        if info.cause == "death.attack.generic" && info.parameters == ["Vanilla"]))
    );
    server.console("kill Quiet");
    assert!(speech_packets(&mut server, ben).is_empty());
    assert!(
        server
            .packets(quiet)
            .iter()
            .any(|packet| matches!(packet, GamePacket::DeathInfo(info)
        if info.cause.is_empty() && info.parameters.is_empty()))
    );
}

#[test]
fn message_formats_use_the_game_defaults_after_a_trap_or_timeout() {
    let traps = handmade(
        r#"(func (export "xo1:event:join_message") unreachable)
        (func (export "xo1:event:death_message") unreachable)"#,
    );
    let timeout = handmade(
        r#"(func (export "xo1:event:chat_format") (loop $forever (br $forever)))
        (func (export "xo1:event:leave_message") (loop $forever (br $forever)))"#,
    );
    let mut server = server(
        GameMode::Survival,
        [
            plugin("traps", &traps),
            plugin("timeout", &timeout),
            plugin("formats", message_formats_code()),
        ],
    );
    let ben = server.join("Ben");
    speech_packets(&mut server, ben);
    let ana = server.join("Ana");
    assert!(matches!(&speech_packets(&mut server, ben)[..],
        [Text::Translation { key: "§e%multiplayer.player.joined", parameters }]
        if parameters == &["Ana"]));
    server.say(ana, "hello");
    assert!(matches!(&speech_packets(&mut server, ben)[..],
        [Text::Chat(said)] if said.name == "Ana" && said.message == "hello"));
    server.console("kill Ana");
    assert!(matches!(&speech_packets(&mut server, ben)[..],
        [Text::Translation { key: "death.attack.generic", parameters }]
        if parameters == &["Ana"]));
    server.leave(ana);
    assert!(matches!(&speech_packets(&mut server, ben)[..],
        [Text::Translation { key: "§e%multiplayer.player.left", parameters }]
        if parameters == &["Ana"]));
    server.join("Eva");
    assert_eq!(
        speech_packets(&mut server, ben),
        [Text::System("§a+ Eva".to_owned())]
    );
}

const ARENA: &str = r#"use std::cell::Cell;
use meow::*;

thread_local! {
    static DROPPED: Cell<u32> = const { Cell::new(0) };
}

struct Watch;

impl Drop for Watch {
    fn drop(&mut self) {
        DROPPED.with(|count| count.set(count.get() + 1));
    }
}

#[derive(Default)]
struct Arena {
    entered: u32,
}

#[event]
fn start() {
    if is_default_world() {
        fill([32, 120, 32], [47, 120, 47], "snow");
        set_block([50, 120, 50], "gold_block");
    }
}

#[event]
fn chat(player: Player) -> Answer {
    player.message(format!("judge_default:{}", is_default_world()));
    allow()
}

fn plain_enter(player: Player) {
    player.message("plain");
}

fn state_enter(player: Player, arena: &mut Arena) {
    arena.entered += 1;
    player.message(format!("entered:{}", arena.entered));
}

#[command("Opens the menu")]
fn menu(player: Player, arena: &mut Arena) {
    let watch = Watch;
    let menu = Menu::new("Spleef")
        .text(format!("Players waiting: {}", arena.entered))
        .button("Plain", plain_enter)
        .button_with_image("Play", "textures/items/diamond_shovel", state_enter)
        .button("Closure", move |who: Player| {
            let _keep = &watch;
            who.message("closure");
        })
        .button("Not now", |_| {});
    player.show_menu(menu);
}

#[command("Opens another menu")]
fn replace_menu(player: Player) {
    let menu = Menu::new("Second").button("Fresh", |who: Player| who.message("fresh"));
    player.show_menu(menu);
}

#[command("Opens an over-limit menu")]
fn bad_menu(player: Player, kind: String) {
    let menu = match kind.as_str() {
        "buttons" => {
            let mut menu = Menu::new("Many");
            for i in 0..65 {
                menu = menu.button(format!("b{i}"), |_| {});
            }
            menu
        }
        "title" => Menu::new("a".repeat(257)).button("Ok", |_| {}),
        "text" => Menu::new("Ok").text("a".repeat(4097)).button("Ok", |_| {}),
        "button" => Menu::new("Ok").button("a".repeat(257), |_| {}),
        "image" => Menu::new("Ok").button_with_image("Ok", "a".repeat(257), |_| {}),
        _ => Menu::new("Ok"),
    };
    player.show_menu(menu);
}

#[command("Reports plugin state")]
fn arena_state(arena: &mut Arena) -> String {
    let dropped = DROPPED.with(Cell::get);
    format!(
        "entered:{} dropped:{dropped} default:{}",
        arena.entered,
        is_default_world()
    )
}

#[command("Tries invalid block edits")]
fn bad_edits() {
    set_block([0, 400, 0], "snow");
    set_block([0, -100, 0], "snow");
    fill([0, 120, 0], [16400, 120, 0], "snow");
}
"#;

fn arena() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("arena", ARENA), "arena"))
}

static MENU_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_menu_folder(plugins: Vec<Plugin>) {
    *MENU_FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct MenuFolder;

impl Module for MenuFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = MENU_FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn menus_run_each_button_change_state_replace_close_and_drop_on_leave() {
    let mut server = server(GameMode::Survival, [plugin("arena", arena())]);
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.tick();

    server.ticks(20);
    assert!(server.run(ana, "/menu").is_empty());
    let form = server.form(ana).unwrap();
    assert_eq!(form["title"], "Spleef");
    assert_eq!(form["content"], "Players waiting: 0");
    assert_eq!(form["elements"][1]["image"]["type"], "path");
    assert_eq!(
        form["elements"][1]["image"]["data"],
        "textures/items/diamond_shovel"
    );

    server.messages(ana);
    assert!(server.press_button(ana, "Plain"));
    assert_eq!(server.messages(ana), ["plain"]);
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:0 dropped:1 default:true"]
    );

    server.ticks(20);
    assert!(server.run(ana, "/menu").is_empty());
    assert!(server.press_button(ana, "Play"));
    assert_eq!(server.messages(ana), ["entered:1"]);
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:1 dropped:2 default:true"]
    );

    server.ticks(20);
    assert!(server.run(ana, "/menu").is_empty());
    assert_eq!(server.form(ana).unwrap()["content"], "Players waiting: 1");
    assert!(server.press_button(ana, "Closure"));
    assert_eq!(server.messages(ana), ["closure"]);
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:1 dropped:3 default:true"]
    );

    server.ticks(20);
    assert!(server.run(ana, "/menu").is_empty());
    assert!(server.press_button(ana, "Not now"));
    assert!(server.messages(ana).is_empty());
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:1 dropped:4 default:true"]
    );

    server.ticks(20);
    assert!(server.run(ana, "/menu").is_empty());
    server.close_form(ana);
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:1 dropped:5 default:true"]
    );

    server.ticks(20);
    assert!(server.run(ana, "/menu").is_empty());
    assert!(server.run(ana, "/replace-menu").is_empty());
    assert_eq!(server.form(ana).unwrap()["title"], "Second");
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:1 dropped:6 default:true"]
    );
    assert!(!server.press_button(ana, "Play"));
    assert!(server.press_button(ana, "Fresh"));
    assert_eq!(server.messages(ana), ["fresh"]);

    server.ticks(20);
    assert!(server.run(ana, "/menu").is_empty());
    assert!(server.form(ana).is_some());
    server.leave(ana);
    server.tick();
    assert_eq!(
        server.run(ben, "/arena-state"),
        ["entered:1 dropped:7 default:true"]
    );

    for kind in ["buttons", "title", "text", "button", "image"] {
        assert!(server.run(ben, &format!("/bad-menu {kind}")).is_empty());
        assert_eq!(server.form(ben), None, "{kind}");
    }
    assert!(server.run(ben, "/bad-edits").is_empty());
    server.ticks(3);
    assert_eq!(
        server.run(ben, "/arena-state"),
        ["entered:1 dropped:7 default:true"]
    );
}

#[test]
fn a_replaced_plugin_ignores_answers_to_its_previous_menu() {
    change_menu_folder(vec![plugin("arena", arena())]);
    let modules = Plugins::default().add_to(Modules::default().with(|| MenuFolder));
    let mut server = match TestServer::with_modules(GameMode::Survival, &modules) {
        Ok(server) => server,
        Err(err) => unreachable!("{err}"),
    };
    server.start();
    let ana = server.join("Ana");
    server.tick();

    assert!(server.run(ana, "/menu").is_empty());
    assert_eq!(server.form(ana).unwrap()["title"], "Spleef");

    let mut replaced = arena().to_vec();
    replaced.extend_from_slice(&[0, 3, 2, b'v', b'2']);
    change_menu_folder(vec![plugin("arena", &replaced)]);
    assert!(server.reload_options().is_ok());
    server.tick();

    server.messages(ana);
    assert!(server.press_button(ana, "Play"));
    assert!(server.messages(ana).is_empty());
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:0 dropped:0 default:true"]
    );

    assert!(server.run(ana, "/menu").is_empty());
    assert!(server.press_button(ana, "Play"));
    assert_eq!(server.messages(ana), ["entered:1"]);
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:1 dropped:1 default:true"]
    );
}

#[test]
fn a_refused_menu_delivers_the_closed_answer_to_the_plugin() {
    struct Blocker;

    impl Module for Blocker {
        type Player = ();

        fn joined(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
            for _ in 0..MAX_PENDING_FORMS {
                level.show_menu(id, Menu::new("Busy").button("Ok", |_, _, _| {}));
            }
        }
    }

    let plugins: Plugins = [plugin("arena", arena())].into_iter().collect();
    let modules = plugins.add_to(Modules::default().with(|| Blocker));
    let mut server = match TestServer::with_modules(GameMode::Survival, &modules) {
        Ok(server) => server,
        Err(err) => unreachable!("{err}"),
    };
    server.start();
    let ana = server.join("Ana");
    server.tick();

    assert_eq!(server.form(ana).unwrap()["title"], "Busy");
    assert!(server.run(ana, "/menu").is_empty());
    assert_eq!(server.form(ana).unwrap()["title"], "Busy");
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:0 dropped:1 default:true"]
    );
}

#[test]
fn start_fills_unloaded_boxes_and_is_default_world_distinguishes_worlds() {
    let plugins: Plugins = [plugin("arena", arena())].into_iter().collect();
    let default_modules = plugins.clone().add_to(Modules::default());
    let mut server =
        match TestServer::with_modules(GameMode::Survival, &complete(default_modules, |_| true)) {
            Ok(server) => server,
            Err(err) => unreachable!("{err}"),
        };
    let sky_modules = plugins.add_to(Modules::default());
    assert!(
        server
            .add_world_with("sky", GameMode::Survival, |level| {
                sky_modules.install_in(level)
            })
            .is_ok()
    );
    server.start();
    server.ticks(3);

    assert_eq!(server.block_at([32, 120, 32]), Some("minecraft:snow"));
    assert_eq!(server.block_at([40, 120, 40]), Some("minecraft:snow"));
    assert_eq!(server.block_at([47, 120, 47]), Some("minecraft:snow"));
    assert_eq!(server.block_at([50, 120, 50]), Some("minecraft:gold_block"));
    assert_ne!(
        server
            .world("sky")
            .unwrap()
            .terrain()
            .name_at([40, 120, 40]),
        Some("minecraft:snow")
    );

    let ana = server.join("Ana");
    server.tick();
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:0 dropped:0 default:true"]
    );
    server.messages(ana);
    server.say(ana, "hello");
    server.tick();
    assert!(
        server
            .messages(ana)
            .contains(&"judge_default:true".to_owned())
    );

    server.console("world tp sky Ana");
    server.ticks(5);
    assert_eq!(server.whereabouts(ana), Some("sky"));
    assert_eq!(
        server.run(ana, "/arena-state"),
        ["entered:0 dropped:0 default:false"]
    );
    server.messages(ana);
    server.say(ana, "hello");
    server.tick();
    assert!(
        server
            .messages(ana)
            .contains(&"judge_default:false".to_owned())
    );
}

const CONFIGURED: &str = r#"use meow::*;

options! {
    "If the winner gets a prize"
    prize: bool = true,
    "Small count"
    small: u8 = 7,
    "Medium count"
    medium: u16 = 500,
    "Seconds before a match begins"
    countdown: u32 = 5,
    "Signed offset"
    offset: i32 = -12,
    "Speed multiplier"
    speed: f32 = 1.5,
    "Message with special characters"
    note: String = "Line 1\nLine \"2\" \\ tab\there",
}

#[derive(Default)]
struct Runs {
    starts: u32,
    calls: u32,
}

#[event]
fn start(runs: &mut Runs) {
    runs.starts += 1;
}

#[command("Shows the current options")]
fn show(runs: &mut Runs) -> String {
    runs.calls += 1;
    let o = options();
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{},{}",
        o.prize, o.small, o.medium, o.countdown, o.offset, o.speed, o.note, runs.starts, runs.calls
    )
}

#[event]
fn chat(message: String) -> Answer {
    if message == "check" {
        return deny(format!("{}:{}", options().countdown, options().prize));
    }
    allow()
}
"#;

fn configured() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("configured", CONFIGURED), "configured"))
}

#[test]
fn plugin_options_use_defaults_written_file_and_changed_values() {
    let base = plugin("configured", configured());
    assert!(base.has_options());
    let expected_default = "true|7|500|5|-12|1.5|Line 1\nLine \"2\" \\ tab\there|1,1";

    let mut world = server(GameMode::Creative, [base.clone()]);
    let ana = world.join("Ana");
    assert_eq!(world.run(ana, "/show"), [expected_default]);
    world.messages(ana);
    world.say(ana, "check");
    assert_eq!(world.messages(ana), ["5:true"]);

    let written = base.default_options().unwrap();
    assert!(written.contains("# Seconds before a match begins\ncountdown = 5\n"));
    assert!(written.contains("# Message with special characters\n"));
    let from_written = base.with_options(&written).unwrap();
    let mut world = server(GameMode::Creative, [from_written]);
    let ana = world.join("Ana");
    assert_eq!(world.run(ana, "/show"), [expected_default]);

    let changed = base
        .with_options(
            "prize = false\n\
            small = 255\n\
            medium = 65535\n\
            countdown = 4294967295\n\
            offset = -2147483648\n\
            speed = -2.25\n\
            note = \"Hi!\\nNext \\\"line\\\" \\\\ ok\"\n",
        )
        .unwrap();
    let mut world = server(GameMode::Creative, [changed]);
    let ana = world.join("Ana");
    assert_eq!(
        world.run(ana, "/show"),
        ["false|255|65535|4294967295|-2147483648|-2.25|Hi!\nNext \"line\" \\ ok|1,1"]
    );
    world.messages(ana);
    world.say(ana, "check");
    assert_eq!(world.messages(ana), ["4294967295:false"]);

    let partial = base.with_options("countdown = 12\nspeed = 2\n").unwrap();
    let mut world = server(GameMode::Creative, [partial]);
    let ana = world.join("Ana");
    assert_eq!(
        world.run(ana, "/show"),
        ["true|7|500|12|-12|2|Line 1\nLine \"2\" \\ tab\there|1,1"]
    );
}

#[test]
fn plugin_options_errors_name_file_option_and_expected() {
    let base = plugin("configured", configured());
    let cases = [
        ("extra = 1", "extra", "countdown"),
        ("prize = \"yes\"", "prize", "true or false"),
        ("small = \"ten\"", "small", "255"),
        ("small = 256", "small", "255"),
        ("small = -1", "small", "255"),
        ("medium = true", "medium", "65535"),
        ("medium = 65536", "medium", "65535"),
        ("medium = -1", "medium", "65535"),
        ("countdown = 1.5", "countdown", "4294967295"),
        ("countdown = -1", "countdown", "4294967295"),
        ("countdown = 4294967296", "countdown", "4294967295"),
        ("offset = \"no\"", "offset", "-2147483648"),
        ("offset = 2147483648", "offset", "2147483647"),
        ("offset = -2147483649", "offset", "-2147483648"),
        ("speed = true", "speed", "decimal"),
        ("speed = nan", "speed", "finite"),
        ("speed = inf", "speed", "finite"),
        ("speed = 1e300", "speed", "finite"),
        ("note = 42", "note", "text"),
    ];
    for (input, option, expected) in cases {
        let err = base.with_options(input).err().unwrap().to_string();
        assert!(
            err.contains("plugin_data/configured/config.toml")
                && err.contains(option)
                && err.contains(expected),
            "{input} -> {err}"
        );
    }
    let long_text = format!("note = \"{}\"", "a".repeat(4_097));
    let err = base.with_options(&long_text).err().unwrap().to_string();
    assert!(
        err.contains("plugin_data/configured/config.toml")
            && err.contains("note")
            && err.contains("4096"),
        "{err}"
    );
    let syntax = base.with_options("countdown = ").err().unwrap().to_string();
    assert!(
        syntax.contains("plugin_data/configured/config.toml"),
        "{syntax}"
    );
}

static CONFIGURED_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_configured_folder(plugins: Vec<Plugin>) {
    *CONFIGURED_FOLDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct ConfiguredFolder;

impl Module for ConfiguredFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = CONFIGURED_FOLDER
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn a_reload_changing_one_option_restarts_only_that_plugin() {
    let base = plugin("configured", configured());
    let initial = base.with_options("countdown = 5\n").unwrap();
    change_configured_folder(vec![plugin("welcome", welcome()), initial]);
    let modules = Plugins::default().add_to(Modules::default().with(|| ConfiguredFolder));
    let mut world = match TestServer::with_modules(GameMode::Creative, &modules) {
        Ok(world) => world,
        Err(err) => unreachable!("{err}"),
    };
    world.start();
    let ana = world.join("Ana");
    assert_eq!(world.run(ana, "/visits"), ["1 visits"]);
    assert_eq!(
        world.run(ana, "/show"),
        ["true|7|500|5|-12|1.5|Line 1\nLine \"2\" \\ tab\there|1,1"]
    );

    let updated = base.with_options("countdown = 9\n").unwrap();
    change_configured_folder(vec![plugin("welcome", welcome()), updated]);
    assert!(world.reload_options().is_ok());
    world.tick();
    assert_eq!(world.run(ana, "/visits"), ["1 visits"]);
    assert_eq!(
        world.run(ana, "/show"),
        ["true|7|500|9|-12|1.5|Line 1\nLine \"2\" \\ tab\there|1,1"]
    );

    let same_value = base.with_options("# still nine\ncountdown = 9\n").unwrap();
    change_configured_folder(vec![plugin("welcome", welcome()), same_value]);
    assert!(world.reload_options().is_ok());
    world.tick();
    assert_eq!(world.run(ana, "/visits"), ["1 visits"]);
    assert_eq!(
        world.run(ana, "/show"),
        ["true|7|500|9|-12|1.5|Line 1\nLine \"2\" \\ tab\there|1,2"]
    );
}

#[test]
fn untrusted_plugin_option_descriptions_are_checked() {
    let options_wasm = |bytes: &str, length: usize| {
        handmade(&format!(
            r#"(data (i32.const 64) "{bytes}")
            (func (export "xo1:event:start"))
            (func (export "xo1:options") (call $send (i32.const 64) (i32.const {length})))"#
        ))
    };

    let wrong_verdict = options_wasm(r"\02\00", 2);
    assert!(matches!(
        Plugin::load("wrong", &wrong_verdict),
        Err(PluginError::UnknownMessage)
    ));

    let bad_name = options_wasm(r"\02\06\01\03Bad\02ok\00\01", 12);
    assert!(matches!(
        Plugin::load("bad", &bad_name),
        Err(PluginError::InvalidOptions(_))
    ));

    let empty_name = options_wasm(r"\02\06\01\00\02ok\00\01", 9);
    assert!(matches!(
        Plugin::load("empty_name", &empty_name),
        Err(PluginError::InvalidOptions(_))
    ));

    let long_name_bytes = format!(r"\02\06\01\41{}\02ok\00\01", "a".repeat(65));
    let long_name = options_wasm(&long_name_bytes, 4 + 65 + 5);
    assert!(matches!(
        Plugin::load("long_name", &long_name),
        Err(PluginError::InvalidOptions(_))
    ));

    let duplicate = options_wasm(r"\02\06\02\01a\02ok\00\01\01a\02ok\00\00", 17);
    assert!(matches!(
        Plugin::load("dup", &duplicate),
        Err(PluginError::InvalidOptions(_))
    ));

    let nan_default = options_wasm(r"\02\06\01\01x\02ok\05\00\00\c0\7f", 13);
    assert!(matches!(
        Plugin::load("nan", &nan_default),
        Err(PluginError::InvalidOptions(_))
    ));

    let long_comment_bytes = format!(r"\02\06\01\01x\81\04{}\00\01", "a".repeat(513));
    let long_comment = options_wasm(&long_comment_bytes, 7 + 513 + 2);
    assert!(matches!(
        Plugin::load("long_comment", &long_comment),
        Err(PluginError::InvalidOptions(_))
    ));

    let long_text_bytes = format!(r"\02\06\01\01x\02ok\06\81\20{}", "a".repeat(4_097));
    let long_text = options_wasm(&long_text_bytes, 11 + 4_097);
    assert!(matches!(
        Plugin::load("long_text", &long_text),
        Err(PluginError::InvalidOptions(_))
    ));

    let mut too_many_bytes = String::from(r"\02\06\81\01");
    for index in 0..129 {
        too_many_bytes.push_str(&format!(r"\04a{index:03}\01c\00\01"));
    }
    let too_many = options_wasm(&too_many_bytes, 4 + 129 * 9);
    assert!(matches!(
        Plugin::load("too_many", &too_many),
        Err(PluginError::InvalidOptions(_))
    ));
}

#[test]
fn plugin_options_files_are_created_and_kept() {
    let root = std::env::temp_dir().join(format!("meow-plugin-opts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let plugins_dir = root.join("plugins");
    let data_dir = root.join("plugin_data");
    std::fs::create_dir_all(&plugins_dir).unwrap();
    std::fs::write(plugins_dir.join("configured.wasm"), configured()).unwrap();

    let loaded = meow_server::read_plugins(&plugins_dir, &data_dir).unwrap();
    assert_eq!(loaded.iter().count(), 1);
    let file = data_dir.join("configured/config.toml");
    let created = std::fs::read_to_string(&file).unwrap();
    assert!(created.contains("# Seconds before a match begins\ncountdown = 5\n"));

    let edited = "# owned by server\ncountdown = 42\n";
    std::fs::write(&file, edited).unwrap();
    let reloaded = meow_server::read_plugins(&plugins_dir, &data_dir).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
    let mut world = server(GameMode::Creative, reloaded.iter().cloned());
    let ana = world.join("Ana");
    assert_eq!(
        world.run(ana, "/show"),
        ["true|7|500|42|-12|1.5|Line 1\nLine \"2\" \\ tab\there|1,1"]
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn starting_creates_the_plugins_folder() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("first_start");
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("plugins");
    for _ in 0..2 {
        let loaded = meow_server::read_plugins(&folder, &root.join("plugin_data")).unwrap();
        assert_eq!(loaded.iter().count(), 0);
        assert!(folder.is_dir());
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn unsupported_option_kind_fails_to_compile_with_clear_message() {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plugins");
    let source = r#"use meow::*;

options! {
    "Not allowed"
    huge: u64 = 5,
}
"#;
    let folder = written("bad_option_kind", source);

    let output = Command::new(env!("CARGO"))
        .args(["check", "--locked", "--target", "wasm32-wasip1"])
        .arg("--manifest-path")
        .arg(folder.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("bool, u8, u16, u32, i32, f32, String"),
        "{stderr}"
    );
}

#[test]
fn a_plugin_cannot_take_memory_or_logs_without_a_limit() {
    let table = handmade(
        r#"(table 1000000 funcref)
        (func (export "xo1:event:start"))"#,
    );
    assert!(Plugin::load("table", &table).is_err());

    let noisy = handmade(
        r#"(data (i32.const 16) "\40\00\00\00\02\00\00\00")
        (data (i32.const 64) "hi")
        (func (export "xo1:event:start"))
        (func (export "_initialize")
            (loop $again
                (drop (call $write (i32.const 1) (i32.const 16) (i32.const 1) (i32.const 8)))
                (br $again)))"#,
    );
    let error = Plugin::load("noisy", &noisy).err().unwrap().to_string();
    assert!(error.contains("too much in one tick"), "{error}");

    let long = "a".repeat(257);
    let wordy = handmade(&format!(
        r#"(func (export "xo1:event:start"))
        (func (export "xo1:command:{long}") (call $send (i32.const 64) (i32.const 5)))
        (data (i32.const 64) "\02\04\00\00\00")"#
    ));
    assert!(matches!(
        Plugin::load("wordy", &wordy),
        Err(PluginError::InvalidCommand(_))
    ));
}

#[test]
fn a_plugin_that_never_reads_its_answers_is_stopped() {
    let text = "a".repeat(4_000);
    let hoarder = |times: u32| {
        let code = handmade(&format!(
            r#"(data (i32.const 64) "\02\06\01\01x\02ok\06\a0\1f{text}")
            (data (i32.const 8192) "\01\09")
            (func (export "xo1:options") (call $send (i32.const 64) (i32.const 4011)))
            (func (export "xo1:event:chat") (local $left i32)
                (local.set $left (i32.const {times}))
                (loop $again
                    (call $send (i32.const 8192) (i32.const 2))
                    (local.set $left (i32.sub (local.get $left) (i32.const 1)))
                    (br_if $again (local.get $left))))"#
        ));
        let plugin = plugin("hoarder", &code);
        let defaults = plugin.default_options().unwrap();
        plugin.with_options(&defaults).unwrap()
    };
    let says = |times| {
        let mut server = server(GameMode::Creative, [hoarder(times)]);
        let ana = server.join("Ana");
        server.say(ana, "hello");
        server.messages(ana).join(" ")
    };
    assert!(says(20).contains("hello"));
    assert!(says(100).contains("stopped working"));
}

const PATIENT: &str = r#"use meow::*;

#[derive(Default)]
struct Memory {
    is_started: bool,
    woken: u32,
}

#[event]
fn start(memory: &mut Memory) {
    memory.is_started = true;
}

#[command("Tells if it started")]
fn ready(memory: &mut Memory) -> String {
    format!("{} {}", memory.is_started, memory.woken)
}

#[command("Makes and cancels many timers")]
fn many() {
    for _ in 0..2000 {
        after(minutes(5), || {}).cancel();
    }
    after(2, |memory: &mut Memory| memory.woken += 1);
}
"#;

fn patient() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("patient", PATIENT), "patient"))
}

#[test]
fn cancelled_timers_leave_their_place() {
    let mut server = server(GameMode::Creative, [plugin("patient", patient())]);
    let ana = server.join("Ana");
    assert!(server.run(ana, "/many").is_empty());
    server.ticks(20);
    assert_eq!(server.run(ana, "/ready"), ["true 1"]);
}

static PATIENT_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

struct PatientFolder;

impl Module for PatientFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = PATIENT_FOLDER
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn a_reloaded_plugin_starts_before_anything_else() {
    let modules = Plugins::default().add_to(Modules::default().with(|| PatientFolder));
    let mut server = match TestServer::with_modules(GameMode::Creative, &modules) {
        Ok(server) => server,
        Err(err) => unreachable!("{err}"),
    };
    server.start();
    let ana = server.join("Ana");
    *PATIENT_FOLDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = vec![plugin("patient", patient())];
    assert!(server.reload_options().is_ok());
    assert_eq!(server.run(ana, "/ready"), ["true 0"]);
}

const SAVED_A: &str = r#"use meow::*;

static COINS: Saved<i64> = ranked("coins");
static LIVES: Saved<i64> = saved("lives");
static TITLE: Saved<String> = saved("title");
static VIP: Saved<bool> = saved("vip");
static BAD_UPPER: Saved<i64> = saved("Bad");
static BAD_EMPTY: Saved<i64> = saved("");
static BAD_CROSS: Saved<i64> = saved("b:coins");
static BAD_LONG: Saved<i64> =
    saved("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");

#[derive(Default)]
struct Seen {
    calls: u32,
    failed_ran: u32,
    answers: u32,
}

#[command("Adds coins")]
fn add_coins(player: Player, amount: i32) {
    COINS
        .add(player, i64::from(amount))
        .then_with(move |total, seen: &mut Seen| {
            seen.calls += 1;
            player.message(format!("coins:{total}:{}", seen.calls));
        });
}

#[command("Adds coins without reading")]
fn quiet_add(player: Player, amount: i32) {
    COINS.add(player, i64::from(amount));
}

#[command("Pays coins")]
fn buy(player: Player, price: u32) {
    COINS.take(player, price).then(move |is_paid| {
        player.message(format!("paid:{is_paid}"));
    });
}

#[command("Reads saved values")]
fn check_saved(player: Player) {
    COINS.get(player).then(move |coins| {
        player.message(format!("coins_get:{coins}"));
    });
    TITLE.get(player).then(move |title| {
        player.message(format!("title_get:{title}"));
    });
    VIP.get(player).then(move |vip| {
        player.message(format!("vip_get:{vip}"));
    });
    LIVES.get(player).then(move |lives| {
        player.message(format!("lives_get:{lives}"));
    });
}

#[command("Sets title and vip")]
fn set_meta(player: Player, title: String) {
    let is_vip = title == "King";
    TITLE.set(player, title).then(move |()| {
        player.message("title_set");
    });
    VIP.set(player, is_vip).then(move |()| {
        player.message("vip_set");
    });
}

#[command("Removes coins")]
fn clear_coins(player: Player) {
    COINS.remove(player).then(move |()| {
        player.message("removed");
    });
}

#[command("Lists top coins")]
fn top_coins(player: Player, count: u8) {
    COINS.top(count).then(move |best| {
        let text = best
            .into_iter()
            .map(|place| format!("{}={}", place.name, place.value))
            .collect::<Vec<_>>()
            .join(",");
        player.message(format!("top:{text}"));
    });
}

#[command("Adds server visits")]
fn server_add(player: Player, amount: i32) {
    COINS
        .add(SERVER, i64::from(amount))
        .then(move |total| {
            player.message(format!("server:{total}"));
        });
}

#[command("Reads server visits")]
fn server_get(player: Player) {
    COINS.get(SERVER).then(move |total| {
        player.message(format!("server_get:{total}"));
    });
}

#[command("Tries invalid requests")]
fn bad_saved(player: Player, seen: &mut Seen) {
    let _ = seen;
    BAD_UPPER.add(player, 1).then_with(|_, seen: &mut Seen| {
        seen.failed_ran += 1;
    });
    BAD_EMPTY.get(player).then_with(|_, seen: &mut Seen| {
        seen.failed_ran += 1;
    });
    BAD_CROSS.get(player).then_with(|_, seen: &mut Seen| {
        seen.failed_ran += 1;
    });
    BAD_LONG.set(player, 1).then_with(|_, seen: &mut Seen| {
        seen.failed_ran += 1;
    });
    LIVES.top(5).then_with(|_, seen: &mut Seen| {
        seen.failed_ran += 1;
    });
    TITLE
        .set(player, "x".repeat(4_097))
        .then_with(|_, seen: &mut Seen| {
            seen.failed_ran += 1;
        });
}

#[command("Sends 129 requests at once")]
fn flood_saved(player: Player) {
    for _ in 0..129 {
        COINS.add(player, 1).then_with(|_, seen: &mut Seen| {
            seen.answers += 1;
        });
    }
}

#[command("Reports counters")]
fn saved_stats(seen: &mut Seen) -> String {
    format!(
        "calls:{} failed_ran:{} answers:{}",
        seen.calls, seen.failed_ran, seen.answers
    )
}

#[command("Adds and crashes")]
fn add_and_crash(player: Player) {
    COINS.add(player, 10).then_with(|_, seen: &mut Seen| {
        seen.calls += 1;
    });
    core::arch::wasm32::unreachable();
}

#[event]
fn leave(player: Player) {
    COINS.add(player, 1).then_with(|_, seen: &mut Seen| {
        seen.answers += 1;
    });
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "judge_add" {
        COINS.add(player, 3).then(move |total| {
            player.message(format!("judge:{total}"));
        });
    }
    allow()
}
"#;

const SAVED_B: &str = r#"use meow::*;

static COINS: Saved<i64> = ranked("coins");
static FROM_A: Saved<i64> = saved("a:coins");

#[command("Adds b coins")]
fn b_add(player: Player, amount: i32) {
    COINS.add(player, i64::from(amount)).then(move |total| {
        player.message(format!("b_coins:{total}"));
    });
}

#[command("Reads b coins")]
fn b_get(player: Player) {
    COINS.get(player).then(move |total| {
        player.message(format!("b_get:{total}"));
    });
}

#[command("Tries reading a coins")]
fn peek_a(player: Player) {
    FROM_A.get(player).then(move |total| {
        player.message(format!("peek:{total}"));
    });
}
"#;

fn saved_a() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("a", SAVED_A), "a"))
}

fn saved_b() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("b", SAVED_B), "b"))
}

#[test]
fn saved_data_adds_takes_gets_sets_removes_ranks_and_isolates_plugins() {
    let mut server = server(
        GameMode::Survival,
        [plugin("a", saved_a()), plugin("b", saved_b())],
    );
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    let cleo = server.join("Cleo");
    server.messages(ana);
    server.messages(ben);
    server.messages(cleo);

    server.ticks(20);
    assert!(server.run(ana, "/check-saved").is_empty());
    assert_eq!(
        server.messages(ana),
        ["coins_get:0", "title_get:", "vip_get:false", "lives_get:0"]
    );

    server.ticks(20);
    assert!(server.run(ana, "/add-coins 15").is_empty());
    assert_eq!(server.messages(ana), ["coins:15:1"]);
    assert!(server.run(ana, "/quiet-add 5").is_empty());
    assert!(server.messages(ana).is_empty());

    server.ticks(20);
    assert!(server.run(ana, "/buy 30").is_empty());
    assert_eq!(server.messages(ana), ["paid:false"]);
    assert!(server.run(ana, "/buy 12").is_empty());
    assert_eq!(server.messages(ana), ["paid:true"]);

    server.ticks(20);
    assert!(server.run(ana, "/set-meta King").is_empty());
    assert_eq!(server.messages(ana), ["title_set", "vip_set"]);
    assert!(server.run(ana, "/check-saved").is_empty());
    assert_eq!(
        server.messages(ana),
        [
            "coins_get:8",
            "title_get:King",
            "vip_get:true",
            "lives_get:0"
        ]
    );

    server.ticks(20);
    assert!(server.run(ana, "/server-add 4").is_empty());
    assert!(server.run(ben, "/server-add 6").is_empty());
    assert!(server.run(ana, "/server-get").is_empty());
    assert_eq!(server.messages(ana), ["server:4", "server_get:10"]);
    assert_eq!(server.messages(ben), ["server:10"]);

    server.ticks(20);
    assert!(server.run(ben, "/add-coins 30").is_empty());
    assert!(server.run(cleo, "/add-coins 20").is_empty());
    assert!(server.run(ana, "/top-coins 2").is_empty());
    assert_eq!(server.messages(ana), ["top:Ben=30,Cleo=20"]);
    server.ticks(20);
    assert!(server.run(ana, "/top-coins 255").is_empty());
    assert_eq!(server.messages(ana), ["top:Ben=30,Cleo=20,Ana=8"]);

    server.ticks(20);
    assert!(server.run(ana, "/clear-coins").is_empty());
    assert_eq!(server.messages(ana), ["removed"]);
    assert!(server.run(ana, "/check-saved").is_empty());
    assert_eq!(
        server.messages(ana),
        [
            "coins_get:0",
            "title_get:King",
            "vip_get:true",
            "lives_get:0"
        ]
    );

    server.ticks(20);
    server.messages(ben);
    assert!(server.run(ben, "/b-get").is_empty());
    assert_eq!(server.messages(ben), ["b_get:0"]);
    assert!(server.run(ben, "/b-add 9").is_empty());
    assert_eq!(server.messages(ben), ["b_coins:9"]);
    assert!(server.run(ben, "/peek-a").is_empty());
    assert!(server.messages(ben).is_empty());

    server.ticks(20);
    assert!(server.run(ana, "/bad-saved").is_empty());
    server.leave(cleo);
    server.ticks(2);
    assert_eq!(
        server.run(ana, "/saved-stats"),
        ["calls:3 failed_ran:0 answers:1"]
    );

    server.messages(ana);
    server.say(ana, "judge_add");
    server.ticks(2);
    assert!(server.messages(ana).contains(&"judge:3".to_owned()));
}

#[test]
fn saved_data_limits_at_128_and_drops_answers_after_restart() {
    let mut server = server(GameMode::Survival, [plugin("a", saved_a())]);
    let ana = server.join("Ana");
    server.messages(ana);

    assert!(server.run(ana, "/flood-saved").is_empty());
    assert_eq!(
        server.run(ana, "/saved-stats"),
        ["calls:0 failed_ran:0 answers:128"]
    );
    assert!(server.run(ana, "/add-coins 1").is_empty());
    assert_eq!(server.messages(ana), ["coins:129:1"]);

    assert_eq!(server.run(ana, "/add-and-crash").len(), 1);
    server.tick();
    assert_eq!(
        server.run(ana, "/saved-stats"),
        ["calls:0 failed_ran:0 answers:0"]
    );
    assert!(server.run(ana, "/check-saved").is_empty());
    assert_eq!(
        server.messages(ana),
        [
            "coins_get:139",
            "title_get:",
            "vip_get:false",
            "lives_get:0"
        ]
    );
}

#[test]
fn two_worlds_add_to_the_same_saved_key() {
    let a_plugin = plugin("a", saved_a());
    let default_modules = Plugins::from_iter([a_plugin.clone()]).add_to(Modules::default());
    let mut server =
        TestServer::with_modules(GameMode::Survival, &complete(default_modules, |_| true)).unwrap();
    let sky_modules = Plugins::from_iter([a_plugin]).add_to(Modules::default());
    assert!(
        server
            .add_world_with("sky", GameMode::Survival, |level| {
                sky_modules.install_in(level)
            })
            .is_ok()
    );
    server.start();
    let ana = server.join("Ana");
    server.messages(ana);

    assert!(server.run(ana, "/server-add 5").is_empty());
    assert_eq!(server.messages(ana), ["server:5"]);

    server.console("world tp sky Ana");
    server.ticks(5);
    assert_eq!(server.whereabouts(ana), Some("sky"));
    server.messages(ana);

    assert!(server.run(ana, "/server-add 7").is_empty());
    assert_eq!(server.messages(ana), ["server:12"]);
}

#[test]
fn saved_data_survives_a_new_server() {
    let path = std::env::temp_dir().join(format!("meow-plugin-saved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    let a_plugin = plugin("a", saved_a());
    {
        let mut server = server(GameMode::Survival, [a_plugin.clone()]);
        server.keep_data_in(meow_storage::SavedData::open(&path).unwrap());
        let ana = server.join("Ana");
        server.messages(ana);
        assert!(server.run(ana, "/add-coins 42").is_empty());
        assert!(server.run(ana, "/set-meta King").is_empty());
        assert!(server.run(ana, "/server-add 7").is_empty());
        assert_eq!(
            server.messages(ana),
            ["coins:42:1", "title_set", "vip_set", "server:7"]
        );
    }
    let mut server = server(GameMode::Survival, [a_plugin]);
    server.keep_data_in(meow_storage::SavedData::open(&path).unwrap());
    let ana = server.join("Ana");
    server.messages(ana);
    assert!(server.run(ana, "/check-saved").is_empty());
    assert!(server.run(ana, "/server-get").is_empty());
    assert_eq!(
        server.messages(ana),
        [
            "coins_get:42",
            "title_get:King",
            "vip_get:true",
            "lives_get:0",
            "server_get:7",
        ]
    );
    drop(server);
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn saved_data_is_written_when_nobody_waits_for_it() {
    let quiet = handmade(
        r#"(data (i32.const 64) "\00\15\01\01\04hits\00\01\0a")
        (global $is_done (mut i32) (i32.const 0))
        (func (export "xo1:event:join")
            (if (i32.eqz (global.get $is_done))
                (then (call $send (i32.const 64) (i32.const 12))))
            (global.set $is_done (i32.const 1)))"#,
    );
    let mut server = server(GameMode::Survival, [plugin("quiet", &quiet)]);
    server.join("Ana");
    server.tick();
    let stored = server
        .ledger()
        .read(&[(meow_player::Owner::Server, "quiet:hits".into())])
        .unwrap();
    assert_eq!(
        stored[0].clone().unwrap().unwrap().value,
        meow_player::DataValue::Number(5)
    );
}

const DUELIST: &str = r#"use meow::*;

#[command("Equips armour, effects and food")]
fn kit_up(player: Player) {
    player.set_armour(Armour::Head, "iron_helmet");
    player.set_armour(
        Armour::Chest,
        Item::new("iron_chestplate").enchant("protection", 2),
    );
    player.set_armour(Armour::Legs, "iron_leggings");
    player.set_armour(Armour::Feet, "iron_boots");
    player.add_effect(Effect::Regeneration, 2, seconds(5), true);
    player.add_effect(Effect::Speed, 1, seconds(10), false);
    player.set_food(19);
}

#[command("Clears effects and helmet")]
fn clear_fx(player: Player) {
    player.clear_effects();
    player.set_armour(Armour::Head, None);
}

#[command("Counts and takes arrows")]
fn spend_arrows(player: Player, amount: u32) -> String {
    let before = player.count_item("arrow");
    let taken = player.take_item("arrow", amount);
    let after = player.count_item("arrow");
    format!("{before}:{taken}:{after}")
}

#[command("Starts an ender pearl cooldown")]
fn cooldown_item(player: Player, ticks: u32) -> String {
    let before = player.is_cooling_down("ender_pearl");
    player.cool_down("ender_pearl", ticks);
    let after = player.is_cooling_down("ender_pearl");
    format!("{before}:{after}")
}

#[command("Hurts and pushes a player")]
fn strike_player(player: Player, amount: f32) {
    player.hurt(amount);
    player.push([0.5, 0.4, 0.0]);
}

#[command("Throws projectiles")]
fn shoot(player: Player, kind: String) {
    match kind.as_str() {
        "arrow" => player.throw(Projectile::arrow(), 2.0),
        "snowball" => player.throw(Projectile::new("snowball").gravity(0.03).drag(0.01), 1.5),
        "flood" => {
            for _ in 0..70 {
                player.throw(Projectile::snowball(), 1.5);
            }
        }
        _ => {}
    }
}

#[command("Reads look direction")]
fn look(player: Player) -> String {
    match player.look_direction() {
        Some([x, y, z]) => format!("{x:.2},{y:.2},{z:.2}"),
        None => "none".to_owned(),
    }
}

#[command("Configures combat rules and scoreboards")]
fn setup_arena() {
    set_combat(
        Combat::new()
            .delay(4)
            .push(0.5, 0.3)
            .reach(4.5)
            .fall_damage(false)
            .falls(5.0, 2.0)
            .instant_respawn(true)
            .keep_items(true),
    );
    show_health_below_names("HP");
    show_scores_in_list("Duels won");
}

#[command("Triggers an explosion")]
fn blast(x: f32, y: f32, z: f32, power: f32) {
    explode([x, y, z], power);
}

#[command("Triggers many explosions")]
fn blast_flood() {
    for step in 0..12 {
        explode([0.5 + step as f32 * 4.0, 64.0, 10.0], 1.5);
    }
}

#[command("Sets player score")]
fn award(player: Player, score: i32) {
    player.set_score(score);
}

#[command("Tries bad values through the kit")]
fn bad_combat(player: Player) -> String {
    player.set_armour(Armour::Head, "unicorn");
    player.set_food(255);
    player.hurt(-5.0);
    player.hurt(f32::NAN);
    player.hurt(f32::INFINITY);
    player.push([f32::INFINITY, 0.0, 0.0]);
    player.push([500.0, 0.0, 0.0]);
    player.throw(Projectile::new("bad name"), 1.5);
    player.throw(Projectile::arrow().gravity(f32::NAN), 1.5);
    player.throw(Projectile::arrow(), 50.0);
    player.throw(Projectile::arrow(), -1.0);
    explode([0.5, 64.0, 0.5], -1.0);
    explode([0.5, 64.0, 0.5], f32::NAN);
    explode([0.5, 64.0, 0.5], 100.0);
    set_combat(Combat::new().reach(f32::NAN));
    set_combat(Combat::new().falls(-1.0, 1.0));
    set_combat(Combat::new().push(f32::INFINITY, 0.4));
    let count = player.count_item("unicorn");
    let taken = player.take_item("unicorn", 1);
    player.cool_down("unicorn", 10);
    let cool = player.is_cooling_down("unicorn");
    format!("{count}:{taken}:{cool}")
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "judge_check" {
        let taken = player.take_item("arrow", 1);
        let count = player.count_item("arrow");
        let cool = player.is_cooling_down("ender_pearl");
        let dir = player.look_direction().is_some();
        return deny(format!("{taken}:{count}:{cool}:{dir}"));
    }
    allow()
}

#[event]
fn hurt(player: Player) -> Answer {
    if player.held_item().is_some_and(|item| item.is("shield")) {
        return deny("shielded");
    }
    allow()
}
"#;

fn duelist() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("duelist", DUELIST), "duelist"))
}

#[test]
fn plugin_armour_effects_food_inventory_and_cooldowns_work() {
    let mut server = server(GameMode::Survival, [plugin("duelist", duelist())]);
    let ana = server.join("Ana");
    assert!(server.hold(ana, "arrow", 5));
    server.tick();

    assert!(server.run(ana, "/kit-up").is_empty());
    let session = server.player(ana).unwrap();
    let armour = session.inventory().armour();
    assert_eq!(
        server.level().item_name(&armour[0].stack),
        Some("minecraft:iron_helmet")
    );
    assert_eq!(
        server.level().item_name(&armour[1].stack),
        Some("minecraft:iron_chestplate")
    );
    assert_eq!(
        armour[1].stack.enchantment_level(Enchantment::Protection),
        2
    );
    assert_eq!(
        server.level().item_name(&armour[2].stack),
        Some("minecraft:iron_leggings")
    );
    assert_eq!(
        server.level().item_name(&armour[3].stack),
        Some("minecraft:iron_boots")
    );
    assert_eq!(session.effect_level(Effect::Regeneration), 2);
    assert_eq!(session.effect_level(Effect::Speed), 1);
    let shows = |effect| session.effect(effect).unwrap().has_particles;
    assert!(shows(Effect::Regeneration) && !shows(Effect::Speed));
    assert_eq!(session.food(), 19);

    assert!(server.run(ana, "/clear-fx").is_empty());
    let session = server.player(ana).unwrap();
    assert_eq!(session.effect_level(Effect::Regeneration), 0);
    assert_eq!(session.effect_level(Effect::Speed), 0);
    assert_eq!(session.inventory().armour()[0].stack.count, 0);

    assert_eq!(server.run(ana, "/spend-arrows 2"), ["5:true:3"]);
    assert_eq!(server.run(ana, "/spend-arrows 10"), ["3:false:3"]);

    assert_eq!(server.run(ana, "/cooldown-item 60"), ["false:true"]);
    assert_eq!(server.run(ana, "/cooldown-item 2"), ["true:true"]);
    server.ticks(3);
    assert_eq!(server.run(ana, "/cooldown-item 0"), ["false:false"]);

    assert_eq!(server.run(ana, "/cooldown-item 60"), ["false:true"]);
    server.messages(ana);
    server.say(ana, "judge_check");
    assert_eq!(server.messages(ana), ["false:0:false:true"]);
    assert_eq!(server.run(ana, "/spend-arrows 0"), ["3:true:3"]);
}

#[test]
fn plugin_combat_hurt_push_throw_explode_scores_and_aim_work() {
    let mut server = server(GameMode::Survival, [plugin("duelist", duelist())]);
    let ana = server.join("Ana");
    let leo = server.join("Leo");
    server.walk_to(leo, [0.5, 64.0, 5.0]);
    server.ticks(3);
    server.packets(ana);
    server.packets(leo);

    assert!(server.run(ana, "/strike-player 4.0").is_empty());
    let ana_packets = server.packets(ana);
    assert_eq!(server.player(ana).unwrap().health(), 16.0);
    assert!(ana_packets.iter().any(|packet| {
        matches!(packet, GamePacket::SetActorMotion(motion) if motion.velocity == [0.5, 0.4, 0.0])
    }));
    assert!(ana_packets.iter().any(|packet| {
        matches!(packet, GamePacket::ActorEvent(event) if event.event == ACTOR_EVENT_HURT)
    }));

    assert!(server.hold(ana, "shield", 1));
    assert!(server.run(ana, "/strike-player 4.0").is_empty());
    assert_eq!(server.player(ana).unwrap().health(), 16.0);

    server.input(ana, |input| {
        input.pitch = 0.0;
        input.yaw = 0.0;
    });
    let looked = server.run(ana, "/look");
    let parts: Vec<f32> = looked[0].split(',').map(|s| s.parse().unwrap()).collect();
    assert!(parts[0].abs() < 0.01 && parts[1].abs() < 0.01 && (parts[2] - 1.0).abs() < 0.01);

    server.packets(leo);
    assert!(server.run(ana, "/shoot snowball").is_empty());
    server.tick();
    assert!(server.packets(leo).iter().any(|packet| {
        matches!(
            packet,
            GamePacket::AddActor(actor)
                if actor.kind == "minecraft:snowball" && actor.runtime_id >= FIRST_PROJECTILE_ID
        )
    }));

    assert!(server.run(ana, "/shoot arrow").is_empty());
    server.tick();
    assert!(server.packets(leo).iter().any(|packet| {
        matches!(
            packet,
            GamePacket::AddActor(actor)
                if actor.kind == "minecraft:arrow" && actor.runtime_id >= FIRST_PROJECTILE_ID
        )
    }));

    server.packets(leo);
    assert!(server.run(ana, "/shoot flood").is_empty());
    server.tick();
    let thrown = server
        .packets(leo)
        .iter()
        .filter(|packet| {
            matches!(
                packet,
                GamePacket::AddActor(actor) if actor.runtime_id >= FIRST_PROJECTILE_ID
            )
        })
        .count();
    assert_eq!(thrown, 64);

    assert!(server.run(ana, "/setup-arena").is_empty());
    assert!(server.run(ana, "/award 5").is_empty());
    server.packets(ana);
    server.tick();
    let score_packets = server.packets(ana);
    assert!(score_packets.iter().any(|packet| {
        matches!(
            packet,
            GamePacket::SetDisplayObjective(obj)
                if obj.slot == BELOW_NAME_SLOT && obj.title == "HP"
        )
    }));
    assert!(score_packets.iter().any(|packet| {
        matches!(
            packet,
            GamePacket::SetDisplayObjective(obj)
                if obj.slot == PLAYER_LIST_SLOT && obj.title == "Duels won"
        )
    }));
    assert!(score_packets.iter().any(|packet| {
        matches!(
            packet,
            GamePacket::SetScore(changes)
                if changes.iter().any(|change| matches!(
                    change,
                    ScoreChange::SetPlayer { objective: "meow_list", score: 5, .. }
                ))
        )
    }));

    server.fall(ana, 10.0);
    assert_eq!(server.player(ana).unwrap().health(), 16.0);

    assert!(server.hold(leo, "apple", 2));
    server.console("kill Leo");
    server.tick();
    assert!(server.player(leo).unwrap().is_alive());
    assert_eq!(
        server
            .player(leo)
            .unwrap()
            .inventory()
            .held()
            .map(|s| s.count),
        Some(2)
    );

    server.walk_to(leo, [0.5, 64.0, 5.0]);
    server.ticks(100);
    server.console("fill 0 64 6 0 64 6 white_wool");
    server.tick();
    assert_eq!(server.block_at([0, 64, 6]), Some("minecraft:white_wool"));
    server.packets(leo);
    assert!(server.run(ana, "/blast 2.5 64.5 6.5 2.0").is_empty());
    server.tick();
    assert_eq!(server.block_at([0, 64, 6]), Some("minecraft:air"));
    assert!(server.player(leo).unwrap().health() < 20.0);
    let blast_packets = server.packets(leo);
    assert!(
        blast_packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::SetActorMotion(_)))
    );
    assert!(blast_packets.iter().any(|packet| {
        matches!(packet, GamePacket::PlaySound(sound) if sound.name == "random.explode")
    }));

    server.packets(ana);
    assert!(server.run(ana, "/blast-flood").is_empty());
    let booms = server
        .packets(ana)
        .iter()
        .filter(|packet| {
            matches!(packet, GamePacket::PlaySound(sound) if sound.name == "random.explode")
        })
        .count();
    assert_eq!(booms, 8);
}

#[test]
fn bad_combat_and_arena_values_from_plugins_are_ignored() {
    let mut arena = server(GameMode::Survival, [plugin("duelist", duelist())]);
    let ana = arena.join("Ana");
    arena.tick();
    assert!(arena.run(ana, "/setup-arena").is_empty());
    assert!(arena.run(ana, "/kit-up").is_empty());
    let health_before = arena.player(ana).unwrap().health();
    arena.packets(ana);

    assert_eq!(arena.run(ana, "/bad-combat"), ["0:false:false"]);
    arena.tick();
    arena.fall(ana, 10.0);
    assert_eq!(arena.player(ana).unwrap().food(), 19);
    assert_eq!(arena.player(ana).unwrap().health(), health_before);
    let head = &arena.player(ana).unwrap().inventory().armour()[0].stack;
    assert_eq!(arena.level().item_name(head), Some("minecraft:iron_helmet"));
    assert!(!arena.packets(ana).iter().any(|packet| {
        matches!(
            packet,
            GamePacket::SetActorMotion(_) | GamePacket::AddActor(_) | GamePacket::PlaySound(_)
        )
    }));

    let long_label = format!(r"\00\20\81\02{}", "a".repeat(257));
    let handmade_bad = handmade(&format!(
        r#"(data (i32.const 64) "\00\16\01\63\01\0biron_helmet\01\00\00\00")
        (data (i32.const 128) "\00\19\01\ff")
        (data (i32.const 192) "\00\1a\01\00\00\c0\7f\00\00\00\00\00\00\00\00")
        (data (i32.const 256) "\00\1b\01\00\00\80\c0")
        (data (i32.const 320) "\00\1f\00\00\00\3f\00\00\80\42\00\00\00\3f\00\00\c8\42")
        (data (i32.const 384) "\00\22\01\01\0a\01\00\00\c0\7f\cd\cc\cc\3e\01\00\00\40\40\01\00\01\00\00\40\40\00\00\80\3f\01\01\01\01")
        (data (i32.const 448) "\00\17\01\07unicorn\02\64")
        (data (i32.const 512) "{long_label}")
        (func (export "xo1:event:join")
            (call $send (i32.const 64) (i32.const 20))
            (call $send (i32.const 128) (i32.const 4))
            (call $send (i32.const 192) (i32.const 15))
            (call $send (i32.const 256) (i32.const 7))
            (call $send (i32.const 320) (i32.const 18))
            (call $send (i32.const 384) (i32.const 34))
            (call $send (i32.const 448) (i32.const 13))
            (call $send (i32.const 512) (i32.const 261)))"#
    ));
    let mut world = server(GameMode::Survival, [plugin("bad", &handmade_bad)]);
    let ana = world.join("Ana");
    world.tick();
    assert_eq!(world.block_at([0, 63, 0]), Some("minecraft:stone"));
    let session = world.player(ana).unwrap();
    assert_eq!(session.health(), 20.0);
    assert_eq!(session.food(), 20);
    assert!(
        session
            .inventory()
            .armour()
            .iter()
            .all(|p| p.stack.count == 0)
    );
    assert!(!world.packets(ana).iter().any(|packet| {
        matches!(
            packet,
            GamePacket::SetActorMotion(_)
                | GamePacket::PlaySound(_)
                | GamePacket::SetDisplayObjective(_)
        )
    }));
    world.fall(ana, 10.0);
    assert_eq!(world.player(ana).unwrap().health(), 14.0);
}

const ARSENAL: &str = r#"use meow::*;

#[event]
fn use_item(player: Player, item: String) {
    if item == "blaze_rod" && player.take_item("blaze_rod", 1) {
        player.throw(Projectile::new("small_fireball"), 1.5);
    }
}

#[event]
fn release_item(player: Player, item: String, ticks: u32) {
    if item == "bow" && player.take_item("arrow", 1) {
        player.throw(Projectile::arrow(), ticks.min(20) as f32 * 0.15);
    }
}

#[event]
fn consume(player: Player, item: String) {
    if item == "golden_apple" {
        player.add_effect(Effect::Regeneration, 2, seconds(5), true);
    }
}

#[event]
fn click_player(player: Player, other: Player) {
    player.message(format!("you clicked {}", other.name()));
}

#[event]
fn projectile_hit(
    projectile: String,
    thrower: Option<Player>,
    player: Option<Player>,
    block: Option<Block>,
    velocity: [f32; 3],
) {
    let Some(thrower) = thrower else {
        return;
    };
    if let Some(player) = player {
        thrower.message(format!("{projectile} hit {}", player.name()));
        player.push([velocity[0] * 0.2, 0.4, velocity[2] * 0.2]);
    }
    if let Some(block) = block {
        thrower.message(format!("{projectile} hit {}", block.name()));
    }
}
"#;

fn arsenal() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("arsenal", ARSENAL), "arsenal"))
}

#[test]
fn a_plugin_makes_its_own_weapons() {
    let mut server = server(GameMode::Survival, [plugin("arsenal", arsenal())]);
    let ana = server.join("Ana");
    let leo = server.join("Leo");
    server.ticks(100);
    for step in 1..=20_u8 {
        server.walk_to(leo, [0.5, 64.0, 0.5 + 0.25 * f32::from(step)]);
        server.tick();
    }
    server.messages(ana);

    server.click_player(ana, leo);
    server.tick();
    assert_eq!(server.messages(ana), ["you clicked Leo"]);

    assert!(server.hold(ana, "blaze_rod", 2));
    server.tick();
    server.click_air(ana);
    server.ticks(20);
    assert_eq!(server.messages(ana), ["small_fireball hit Leo"]);
    let held = server.player(ana).unwrap().inventory().held();
    assert_eq!(held.map(|stack| stack.count), Some(1));
    assert!(server.packets(leo).iter().any(|packet| {
        matches!(packet, GamePacket::SetActorMotion(motion)
            if motion.runtime_id == leo && motion.velocity[2] > 0.0)
    }));

    server.input(ana, |input| input.pitch = 90.0);
    server.click_air(ana);
    server.ticks(20);
    let ground = server.messages(ana);
    assert_eq!(ground.len(), 1);
    assert!(ground[0].starts_with("small_fireball hit ") && ground[0] != "small_fireball hit Leo");
    server.input(ana, |input| input.pitch = 0.0);

    server.console("give Ana arrow 3");
    assert!(server.hold(ana, "bow", 1));
    server.tick();
    server.click_air(ana);
    server.ticks(20);
    server.send(
        ana,
        GamePacket::InventoryTransaction(meow_protocol::InventoryTransaction::ReleaseItem),
    );
    server.ticks(10);
    assert_eq!(server.messages(ana).last().unwrap(), "arrow hit Leo");

    assert!(server.hold(ana, "golden_apple", 1));
    server.tick();
    server.click_air(ana);
    server.ticks(32);
    server.click_air(ana);
    server.tick();
    let effect = server
        .player(ana)
        .unwrap()
        .effect_level(Effect::Regeneration);
    assert_eq!(effect, 2);
}

const GUARD: &str = r#"use std::collections::BTreeSet;
use meow::*;

#[derive(Default)]
struct Guard {
    protected: Vec<[i32; 3]>,
}

#[event]
fn start(guard: &mut Guard) {
    guard.protected.push([2, 65, 2]);
    guard.protected.push([2, 64, 5]);
}

#[command("Protects a block")]
fn protect(x: i32, y: i32, z: i32, guard: &mut Guard) {
    guard.protected.push([x, y, z]);
}

#[command("Checks block_at positions")]
fn check_block(x: i32, y: i32, z: i32) -> String {
    match block_at([x, y, z]) {
        Some(block) => format!("{}:{:?}", block.name(), block.positions()),
        None => "none".to_owned(),
    }
}

#[event]
fn break_block(player: Player, block: Block, guard: &mut Guard) -> Answer {
    let positions = block.positions();
    let unique: BTreeSet<[i32; 3]> = positions.iter().copied().collect();
    if positions.first() != Some(&block.position()) || unique.len() != positions.len() {
        return deny("bad positions");
    }
    if positions
        .iter()
        .any(|position| guard.protected.contains(position))
    {
        return deny("protected");
    }
    player.message(format!("broke:{}", positions.len()));
    allow()
}

#[event]
fn place_block(block: Block, guard: &mut Guard) -> Answer {
    let positions = block.positions();
    let unique: BTreeSet<[i32; 3]> = positions.iter().copied().collect();
    if positions.first() != Some(&block.position()) || unique.len() != positions.len() {
        return deny("bad positions");
    }
    if positions
        .iter()
        .any(|position| guard.protected.contains(position))
    {
        return deny("protected");
    }
    allow()
}

#[event]
fn click_block(player: Player, block: Block) -> Answer {
    player.message(format!("click:{:?}", block.positions()));
    allow()
}

#[event]
fn projectile_hit(thrower: Option<Player>, block: Option<Block>) {
    if let (Some(thrower), Some(block)) = (thrower, block) {
        thrower.message(format!("hit:{:?}", block.positions()));
    }
}
"#;

fn guard() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("guard", GUARD), "guard"))
}

#[test]
fn block_positions_protect_multiblock_parts_and_attached_blocks() {
    let mut server = server(GameMode::Creative, [plugin("guard", guard())]);
    let ana = server.join("Ana");
    server.tick();

    assert!(server.hold(ana, "wooden_door", 1));
    server.ticks(20);
    server.messages(ana);
    server.click_block(ana, [2, 63, 2]);
    server.tick();
    assert_eq!(server.block_at([2, 64, 2]), Some("minecraft:air"));
    assert_eq!(server.block_at([2, 65, 2]), Some("minecraft:air"));
    assert!(server.messages(ana).contains(&"protected".to_owned()));

    assert!(server.hold(ana, "bed", 1));
    server.ticks(20);
    server.messages(ana);
    server.click_block(ana, [2, 63, 4]);
    server.tick();
    assert_eq!(server.block_at([2, 64, 4]), Some("minecraft:air"));
    assert_eq!(server.block_at([2, 64, 5]), Some("minecraft:air"));
    assert!(server.messages(ana).contains(&"protected".to_owned()));

    assert!(server.hold(ana, "wooden_door", 1));
    server.click_block(ana, [4, 63, 2]);
    server.tick();
    assert_eq!(server.block_at([4, 64, 2]), Some("minecraft:wooden_door"));
    assert_eq!(server.block_at([4, 65, 2]), Some("minecraft:wooden_door"));
    assert!(server.run(ana, "/protect 4 65 2").is_empty());
    server.ticks(20);
    server.messages(ana);
    server.break_block(ana, [4, 64, 2]);
    server.tick();
    assert!(server.messages(ana).contains(&"protected".to_owned()));
    assert_eq!(server.block_at([4, 64, 2]), Some("minecraft:wooden_door"));
    assert_eq!(server.block_at([4, 65, 2]), Some("minecraft:wooden_door"));

    assert!(server.hold(ana, "bed", 1));
    server.click_block(ana, [6, 63, 2]);
    server.tick();
    assert_eq!(server.block_at([6, 64, 2]), Some("minecraft:bed"));
    assert_eq!(server.block_at([6, 64, 3]), Some("minecraft:bed"));
    assert!(server.run(ana, "/protect 6 64 3").is_empty());
    server.ticks(20);
    server.messages(ana);
    server.break_block(ana, [6, 64, 2]);
    server.tick();
    assert!(server.messages(ana).contains(&"protected".to_owned()));
    assert_eq!(server.block_at([6, 64, 2]), Some("minecraft:bed"));
    assert_eq!(server.block_at([6, 64, 3]), Some("minecraft:bed"));

    server.console("fill 8 64 2 8 64 2 stone");
    server.console("fill 8 64 -2 8 64 -2 stone");
    assert!(server.hold(ana, "torch", 2));
    server.click_block(ana, [8, 64, 2]);
    server.click_face(ana, [8, 64, -2], 5);
    server.tick();
    assert_eq!(server.block_at([8, 65, 2]), Some("minecraft:torch"));
    assert_eq!(server.block_at([9, 64, -2]), Some("minecraft:torch"));
    assert!(server.run(ana, "/protect 8 65 2").is_empty());
    assert!(server.run(ana, "/protect 9 64 -2").is_empty());

    server.ticks(20);
    server.messages(ana);
    server.break_block(ana, [8, 64, 2]);
    server.tick();
    assert!(server.messages(ana).contains(&"protected".to_owned()));
    assert_eq!(server.block_at([8, 64, 2]), Some("minecraft:stone"));
    assert_eq!(server.block_at([8, 65, 2]), Some("minecraft:torch"));

    server.ticks(20);
    server.messages(ana);
    server.break_block(ana, [8, 64, -2]);
    server.tick();
    assert!(server.messages(ana).contains(&"protected".to_owned()));
    assert_eq!(server.block_at([8, 64, -2]), Some("minecraft:stone"));
    assert_eq!(server.block_at([9, 64, -2]), Some("minecraft:torch"));

    assert_eq!(
        server.run(ana, "/check-block 8 64 2"),
        ["stone:[[8, 64, 2]]"]
    );
    server.console("fill 4 64 -2 4 64 -2 chest");
    server.tick();
    server.ticks(20);
    server.messages(ana);
    server.click_block(ana, [4, 64, -2]);
    server.tick();
    assert!(
        server
            .messages(ana)
            .contains(&"click:[[4, 64, -2]]".to_owned())
    );
    server.close_window(ana);
    server.tick();

    assert!(server.hold(ana, "snowball", 1));
    server.tick();
    server.input(ana, |input| input.pitch = 90.0);
    server.ticks(20);
    server.messages(ana);
    server.click_air(ana);
    server.ticks(20);
    assert!(
        server
            .messages(ana)
            .iter()
            .any(|msg| msg == "hit:[[0, 63, 0]]")
    );
}

#[test]
fn break_block_refuses_more_than_64_positions_only_when_heard() {
    let mut world = server(GameMode::Creative, [plugin("guard", guard())]);
    let ana = world.join("Ana");
    world.console("fill 3 64 -4 3 127 -4 white_carpet");
    world.tick();
    world.messages(ana);
    world.break_block(ana, [3, 64, -4]);
    world.tick();
    assert_eq!(world.block_at([3, 64, -4]), Some("minecraft:air"));
    assert!(world.messages(ana).contains(&"broke:64".to_owned()));

    world.console("fill 5 64 -4 5 128 -4 white_carpet");
    world.tick();
    world.messages(ana);
    world.break_block(ana, [5, 64, -4]);
    world.tick();
    assert_eq!(world.block_at([5, 64, -4]), Some("minecraft:white_carpet"));
    assert_eq!(world.block_at([5, 128, -4]), Some("minecraft:white_carpet"));
    assert!(!world.messages(ana).is_empty());

    let mut plain = server(GameMode::Creative, [plugin("patient", patient())]);
    let ana = plain.join("Ana");
    plain.console("fill 5 64 -4 5 128 -4 white_carpet");
    plain.tick();
    plain.break_block(ana, [5, 64, -4]);
    plain.tick();
    assert_eq!(plain.block_at([5, 64, -4]), Some("minecraft:air"));
}

const CUSTOM_WORLD: &str = r#"use meow::*;

#[event]
fn prepare() {
    turn_off(Feature::Projectiles);
    add_item(
        CustomItem::new("play:token")
            .name("Token")
            .icon("token")
            .max_stack(8),
    );
    add_block(
        CustomBlock::new("play:pad")
            .name("Pad")
            .texture("pad")
            .seconds_to_break(0.5)
            .property("play:on", [false, true])
            .when("play:on", true, |look| look.light(15).texture("pad_on")),
    );
    broadcast("from_prepare");
    set_block([0, 64, 0], "snow");
}

#[event]
fn click_block(player: Player, block: Block) -> Answer {
    if block.is("play:pad")
        && let Some(on) = block.flag("play:on")
    {
        set_block(block.position(), block.with("play:on", !on));
    }
    if block.is("oak_log")
        && let Some(axis) = block.text("pillar_axis")
    {
        player.message(format!("axis:{axis}"));
        set_block(block.position(), block.with("pillar_axis", "x"));
    }
    allow()
}

#[command("Reads and flips a block property")]
fn flip(x: i32, y: i32, z: i32) -> String {
    let Some(block) = block_at([x, y, z]) else {
        return "none".to_owned();
    };
    if let Some(growth) = block.number("growth") {
        set_block([x, y, z], block.with("growth", growth + 2));
        return format!("growth:{growth}");
    }
    if let Some(on) = block.flag("play:on") {
        set_block([x, y, z], block.with("play:on", !on));
        return format!("on:{on}");
    }
    "other".to_owned()
}

#[command("Tries bad property updates")]
fn bad_props(x: i32, y: i32, z: i32) {
    if let Some(block) = block_at([x, y, z]) {
        set_block([x, y, z], block.with("missing", true));
        set_block([x, y, z], block.with("growth", 999));
        set_block([x, y, z], block.with("pillar_axis", "invalid"));
    }
}

#[command("Tries prepare orders during play")]
fn late_prepare() {
    turn_off(Feature::Combat);
    add_item(CustomItem::new("late:gem"));
    add_block(CustomBlock::new("late:box"));
}
"#;

fn custom_world() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("custom_world", CUSTOM_WORLD), "custom_world"))
}

#[test]
fn prepare_adds_content_turns_off_features_and_handles_vanilla_properties() {
    let mut server = server(GameMode::Survival, [plugin("custom_world", custom_world())]);
    let ana = server.join("Ana");
    server.tick();
    assert_eq!(server.block_at([0, 64, 0]), Some("minecraft:air"));

    assert!(server.hold(ana, "snowball", 1));
    server.click_air(ana);
    server.ticks(3);
    assert!(
        !server
            .packets(ana)
            .iter()
            .any(|packet| matches!(packet, GamePacket::AddActor(_)))
    );

    server.console("fill 4 64 0 4 64 0 oak_log");
    server.tick();
    server.messages(ana);
    server.click_block(ana, [4, 64, 0]);
    server.tick();
    assert_eq!(server.messages(ana), ["axis:y"]);
    let log = server.level().world().block([4, 64, 0]).unwrap();
    let axis = server
        .level()
        .terrain()
        .properties(log)
        .get("pillar_axis")
        .cloned();
    assert_eq!(axis, Some(meow_player::PropertyValue::Text("x".to_owned())));

    server.console("fill 5 64 0 5 64 0 wheat");
    server.tick();
    assert_eq!(server.run(ana, "/flip 5 64 0"), ["growth:0"]);
    let wheat = server.level().world().block([5, 64, 0]).unwrap();
    assert_eq!(server.level().block_property(wheat, "growth"), Some(2));
    assert!(server.run(ana, "/bad-props 5 64 0").is_empty());
    assert_eq!(
        server
            .level()
            .block_property(server.level().world().block([5, 64, 0]).unwrap(), "growth"),
        Some(2)
    );

    assert!(server.hold(ana, "play:pad", 1));
    server.click_block(ana, [6, GROUND, 0]);
    assert_eq!(server.block_at([6, GROUND + 1, 0]), Some("play:pad"));
    assert_eq!(
        server.run(ana, &format!("/flip 6 {} 0", GROUND + 1)),
        ["on:false"]
    );
    let pad = server.level().world().block([6, GROUND + 1, 0]).unwrap();
    assert_eq!(server.level().block_property(pad, "play:on"), Some(1));

    assert!(server.run(ana, "/late-prepare").is_empty());
    assert!(server.level().item("late:gem", 1).is_none());
    assert!(server.level().block("late:box").is_none());
}

#[test]
fn bad_prepare_items_blocks_and_too_many_are_refused() {
    let cases = [
        (
            "bad_item_name",
            r#"use meow::*;
#[event]
fn prepare() {
    add_item(CustomItem::new("gem"));
}
"#,
            "gem",
        ),
        (
            "vanilla_item_name",
            r#"use meow::*;
#[event]
fn prepare() {
    add_item(CustomItem::new("minecraft:gem"));
}
"#,
            "minecraft:gem",
        ),
        (
            "bad_item_stack",
            r#"use meow::*;
#[event]
fn prepare() {
    add_item(CustomItem::new("ruby:gem").max_stack(65));
}
"#,
            "ruby:gem",
        ),
        (
            "bad_block_name",
            r#"use meow::*;
#[event]
fn prepare() {
    add_block(CustomBlock::new("lamp"));
}
"#,
            "lamp",
        ),
        (
            "bad_block_seconds",
            r#"use meow::*;
#[event]
fn prepare() {
    add_block(CustomBlock::new("ruby:lamp").seconds_to_break(f32::NAN));
}
"#,
            "ruby:lamp",
        ),
        (
            "bad_block_light",
            r#"use meow::*;
#[event]
fn prepare() {
    add_block(CustomBlock::new("ruby:lamp").light(16));
}
"#,
            "ruby:lamp",
        ),
        (
            "bad_block_when",
            r#"use meow::*;
#[event]
fn prepare() {
    add_block(
        CustomBlock::new("ruby:lamp")
            .property("ruby:lit", [0, 1])
            .when("ruby:lit", 2, |look| look),
    );
}
"#,
            "ruby:lamp",
        ),
        (
            "too_many_items",
            r#"use meow::*;
#[event]
fn prepare() {
    for number in 0..1025 {
        add_item(CustomItem::new(format!("many:i{number}")));
    }
}
"#,
            "many:i1024",
        ),
        (
            "too_many_blocks",
            r#"use meow::*;
#[event]
fn prepare() {
    for number in 0..1025 {
        add_block(CustomBlock::new(format!("many:b{number}")));
    }
}
"#,
            "many:b1024",
        ),
    ];
    for (name, source, expected_item) in cases {
        let code = build(&written(name, source), name);
        let error = Plugin::load(name, &code).err().unwrap().to_string();
        assert!(
            error.contains(name) && error.contains(expected_item),
            "{name}: {error}"
        );
    }
}

#[test]
fn orders_outside_prepare_do_nothing_and_do_not_break_the_world() {
    let source = r#"use meow::*;

#[command("Tries setup orders outside prepare")]
fn cheat() {
    turn_off(Feature::Projectiles);
    add_item(CustomItem::new("cheat:gem"));
    add_block(CustomBlock::new("cheat:box"));
}
"#;
    let code = build(&written("outside_prepare", source), "outside_prepare");
    let mut server = server(GameMode::Survival, [plugin("outside_prepare", &code)]);
    let ana = server.join("Ana");
    assert!(server.run(ana, "/cheat").is_empty());
    server.tick();
    assert!(server.level().item("cheat:gem", 1).is_none());
    assert!(server.level().block("cheat:box").is_none());
    assert!(server.hold(ana, "snowball", 1));
    server.click_air(ana);
    server.ticks(3);
    assert!(
        server
            .packets(ana)
            .iter()
            .any(|packet| matches!(packet, GamePacket::AddActor(_)))
    );
}

fn with_custom_section(wasm: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    push_leb_u32(&mut payload, u32::try_from(name.len()).unwrap());
    payload.extend_from_slice(name.as_bytes());
    payload.extend_from_slice(data);
    let mut out = wasm.to_vec();
    out.push(0);
    push_leb_u32(&mut out, u32::try_from(payload.len()).unwrap());
    out.extend_from_slice(&payload);
    out
}

fn push_leb_u32(out: &mut Vec<u8>, mut value: u32) {
    loop {
        let mut byte = u8::try_from(value & 0x7f).unwrap();
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

#[test]
fn bad_resource_packs_in_plugins_are_refused() {
    let base = handmade(r#"(func (export "xo1:event:start"))"#);
    let damaged = with_custom_section(&base, "xo1:pack", b"not a zip");
    let err = Plugin::load("badpack", &damaged).err().unwrap().to_string();
    assert!(err.contains("badpack") && err.contains("zip"), "{err}");

    let pack = include_bytes!("../examples/ruby/ruby.mcpack");
    let once = with_custom_section(&base, "xo1:pack", pack);
    let loaded = Plugin::load("goodpack", &once).unwrap();
    let mut setup = Plugins::from_iter([loaded])
        .add_to(Modules::default())
        .prepare()
        .unwrap();
    assert!(setup.are_packs_required());
    assert_eq!(setup.take_packs().len(), 1);

    let twice = with_custom_section(&once, "xo1:pack", pack);
    let err = Plugin::load("twopacks", &twice).err().unwrap().to_string();
    assert!(err.contains("twopacks"), "{err}");
}

#[test]
fn reload_refuses_prepare_and_pack_changes_and_reloads_when_unchanged() {
    let make = |name: &str, prepare_body: &str, reply: &str| {
        let source = format!(
            r#"use meow::*;
#[event]
fn prepare() {{
    {prepare_body}
}}
#[command("Says something")]
fn say_version() -> &'static str {{
    "{reply}"
}}
"#
        );
        build(&written(name, &source), name)
    };
    let root = std::env::temp_dir().join(format!("meow-plugin-reload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let plugins_dir = root.join("plugins");
    let data_dir = root.join("plugin_data");
    std::fs::create_dir_all(&plugins_dir).unwrap();

    let v1 = make(
        "itemed",
        r#"add_item(CustomItem::new("rel:gem").name("Gem"));"#,
        "v1",
    );
    std::fs::write(plugins_dir.join("itemed.wasm"), &v1).unwrap();
    let opened = meow_server::read_plugins(&plugins_dir, &data_dir).unwrap();

    let v2_same = make(
        "itemed",
        r#"add_item(CustomItem::new("rel:gem").name("Gem"));"#,
        "v2",
    );
    std::fs::write(plugins_dir.join("itemed.wasm"), &v2_same).unwrap();
    let reloaded = meow_server::reload_plugins(&plugins_dir, &data_dir, &opened).unwrap();
    assert_eq!(reloaded.iter().count(), 1);

    let plain = build(
        &written(
            "plain_extra",
            r#"use meow::*;
#[command("Extra command")]
fn extra() -> &'static str {
    "ok"
}
"#,
        ),
        "plain_extra",
    );
    std::fs::write(plugins_dir.join("plain_extra.wasm"), &plain).unwrap();
    assert!(meow_server::reload_plugins(&plugins_dir, &data_dir, &opened).is_ok());

    let v3_changed = make(
        "itemed",
        r#"add_item(CustomItem::new("rel:gem").name("Ruby"));"#,
        "v3",
    );
    std::fs::write(plugins_dir.join("itemed.wasm"), &v3_changed).unwrap();
    let err = meow_server::reload_plugins(&plugins_dir, &data_dir, &opened)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("itemed") && err.contains("opened again"),
        "{err}"
    );

    std::fs::write(plugins_dir.join("itemed.wasm"), &v2_same).unwrap();
    let new_with_item = build(
        &written(
            "late_item",
            r#"use meow::*;
options! {
    "Note"
    note: String = "hi",
}
#[event]
fn prepare() {
    add_item(CustomItem::new("rel:extra"));
}
"#,
        ),
        "late_item",
    );
    std::fs::write(plugins_dir.join("late_item.wasm"), &new_with_item).unwrap();
    let err = meow_server::reload_plugins(&plugins_dir, &data_dir, &opened)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("late_item") && err.contains("opened again"),
        "{err}"
    );
    assert!(!data_dir.join("late_item").exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn two_plugins_can_build_in_the_same_far_place() {
    let builder = |name: &str, block: &str| {
        let source = format!(
            r#"use meow::*;
#[command("Builds")]
fn {name}() {{
    fill([400, 70, 400], [402, 70, 402], "{block}");
}}
"#
        );
        plugin(name, &build(&written(name, &source), name))
    };
    let plugins = [
        builder("first_one", "stone"),
        builder("second_one", "gold_block"),
    ];
    let mut server = server(GameMode::Creative, plugins);
    let ana = server.join("Ana");
    server.run(ana, "/first-one");
    server.run(ana, "/second-one");
    server.ticks(5);
    server.console("tp Ana 400 80 400");
    server.ticks(5);
    assert_eq!(
        server.block_at([401, 70, 401]),
        Some("minecraft:gold_block")
    );
}

const HUNTER: &str = r#"use meow::*;

const SKIN: [u8; 64 * 64 * 4] = [0x80; 64 * 64 * 4];

#[derive(Default)]
struct Hunt {
    bot: Option<Player>,
    target: Option<Player>,
    swings: u32,
    hits: u32,
    last_amount: f32,
    ticks: u32,
}

#[command("Spawns a hunter bot")]
fn spawn_hunter(player: Player, hunt: &mut Hunt) -> String {
    let bot = Bot::new("Bot")
        .name_tag("Vantorio")
        .skin(&SKIN)
        .at([10.5, 64.0, 0.5])
        .facing(90.0)
        .delay(2)
        .spawn();
    hunt.bot = bot;
    hunt.target = Some(player);
    let Some(bot) = bot else {
        return "none".to_owned();
    };
    let bot_rot = bot.rotation();
    let player_rot = player.rotation();
    format!(
        "{}:{}:{bot_rot:?}:{player_rot:?}",
        bot.is_bot(),
        player.is_bot()
    )
}

#[command("Spawns a slim bot")]
fn spawn_slim() -> String {
    let bot = Bot::new("Slim")
        .slim_skin(&SKIN)
        .at([12.5, 64.0, 0.5])
        .spawn();
    format!("{}", bot.is_some_and(|bot| bot.is_bot()))
}

#[command("Pauses or resumes hunger")]
fn pause_food(player: Player, paused: u8) {
    player.pause_hunger(paused == 1);
}

#[command("Removes the hunter bot")]
fn remove_hunter(hunt: &mut Hunt) {
    if let Some(bot) = hunt.bot.take() {
        bot.remove_bot();
    }
}

#[command("Reports hunter counts")]
fn hunt_stats(hunt: &mut Hunt) -> String {
    format!(
        "{}:{}:{}:{}",
        hunt.ticks, hunt.swings, hunt.hits, hunt.last_amount
    )
}

#[event]
fn tick(hunt: &mut Hunt) {
    hunt.ticks += 1;
    let (Some(bot), Some(target)) = (hunt.bot, hunt.target) else {
        return;
    };
    let (Some(bp), Some(tp)) = (bot.position(), target.position()) else {
        return;
    };
    let dx = tp.x - bp.x;
    let dz = tp.z - bp.z;
    let yaw = (-dx).atan2(dz).to_degrees();
    let dist_sq = dx * dx + dz * dz;
    if dist_sq > 4.0 {
        bot.steer(Steering {
            forward: 1.0,
            sprint: true,
            yaw,
            ..Steering::default()
        });
    } else {
        bot.steer(Steering {
            yaw,
            ..Steering::default()
        });
        bot.swing();
    }
}

#[event]
fn swing(player: Player, hunt: &mut Hunt) {
    if Some(player) == hunt.bot {
        hunt.swings += 1;
    }
}

#[event]
fn hurt(attacker: Option<Player>, hunt: &mut Hunt) -> Answer {
    if attacker.is_some() && attacker == hunt.bot {
        return allow().with_damage(0.5).without_critical();
    }
    allow()
}

#[event]
fn was_hurt(player: Player, attacker: Option<Player>, amount: f32, hunt: &mut Hunt) {
    if attacker.is_some() && attacker == hunt.bot {
        hunt.hits += 1;
        hunt.last_amount = amount;
        player.message(format!("was_hurt:{amount}"));
    }
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "judge_spawn" {
        let spawned = Bot::new("Judge").spawn().is_some();
        return deny(format!(
            "spawn:{spawned}:bot:{}:rot:{}",
            player.is_bot(),
            player.rotation().is_some()
        ));
    }
    if message == "judge_allow" {
        return allow()
            .with_damage(0.5)
            .without_critical()
            .keep_items()
            .respawn_at([1.0, 64.0, 1.0]);
    }
    allow()
}
"#;

fn hunter() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("hunter", HUNTER), "hunter"))
}

#[test]
fn a_bot_walks_to_the_player_and_hits_them() {
    let mut server = server(GameMode::Survival, [plugin("hunter", hunter())]);
    let ana = server.join("Ana");
    server.input(ana, |input| {
        input.pitch = 15.0;
        input.yaw = -45.0;
    });
    server.tick();

    let spawn_reply = server.run(ana, "/spawn-hunter");
    assert_eq!(
        spawn_reply,
        ["true:false:Some([0.0, 90.0]):Some([15.0, -45.0])"]
    );
    let bot_id = FIRST_PUPPET_ID;
    let bot_profile = server.level().profile(bot_id).unwrap();
    assert_eq!(bot_profile.name, "Bot");
    assert!(!bot_profile.skin.slim_arms);
    assert_eq!(bot_profile.skin.image.width, 64);
    assert_eq!(bot_profile.skin.image.height, 64);

    assert_eq!(server.run(ana, "/spawn-slim"), ["true"]);
    let slim_profile = server.level().profile(FIRST_PUPPET_ID + 1).unwrap();
    assert!(slim_profile.skin.slim_arms);

    assert!(server.run(ana, "/pause-food 1").is_empty());
    assert!(server.player(ana).unwrap().is_hunger_paused());
    assert!(server.run(ana, "/pause-food 0").is_empty());
    assert!(!server.player(ana).unwrap().is_hunger_paused());

    server.messages(ana);
    server.say(ana, "judge_spawn");
    assert_eq!(server.messages(ana), ["spawn:false:bot:false:rot:true"]);
    assert!(server.player(FIRST_PUPPET_ID + 2).is_none());

    server.say(ana, "judge_allow");
    assert_eq!(server.messages(ana), ["<Ana> judge_allow"]);

    server.packets(ana);
    server.ticks(60);

    let ana_health = server.player(ana).unwrap().health();
    assert!(ana_health < 20.0);
    assert!((ana_health - 19.5).abs() < 0.01);
    assert!(server.messages(ana).contains(&"was_hurt:0.5".to_owned()));

    let stats = server.run(ana, "/hunt-stats");
    let parts: Vec<&str> = stats[0].split(':').collect();
    let ticks: u32 = parts[0].parse().unwrap();
    let swings: u32 = parts[1].parse().unwrap();
    let hits: u32 = parts[2].parse().unwrap();
    let last_amount: f32 = parts[3].parse().unwrap();
    assert!(ticks >= 60);
    assert!(swings >= 1);
    assert!(hits >= 1);
    assert!((last_amount - 0.5).abs() < 0.01);

    assert!(server.run(ana, "/remove-hunter").is_empty());
    server.tick();
    assert!(server.player(bot_id).is_none());
}

const DYING_RULES: &str = r#"use meow::*;

#[event]
fn hurt(attacker: Option<Player>) -> Answer {
    let Some(attacker) = attacker else {
        return allow();
    };
    match attacker.name().as_str() {
        "Halfer" => allow().with_damage(0.5),
        "SoftCrit" => allow().without_critical(),
        "Both" => allow().with_damage(1.5).without_critical(),
        "BadDmg" => allow().with_damage(-3.0),
        "NanDmg" => allow().with_damage(f32::NAN),
        _ => allow(),
    }
}

#[event]
fn dying(player: Player, killer: Option<Player>) -> Answer {
    let _ = Bot::new("Blocked").spawn();
    let killer_name = killer.map_or_else(|| "none".to_owned(), |who| who.name());
    broadcast(format!("dying:{}:{killer_name}", player.name()));
    match player.name().as_str() {
        "Spared" => deny("spared"),
        "BadPlace" => allow().keep_items().respawn_at([f32::NAN, 64.0, 0.0]),
        "HighPlace" => allow().respawn_at([0.0, 5000.0, 0.0]),
        "KeepOnly" => allow().keep_items(),
        "Bot" => allow().keep_items().respawn_at([8.5, 64.0, 8.5]),
        _ => allow().keep_items().respawn_at([15.5, 64.0, 15.5]),
    }
}

#[command("Spawns a bot to test dying")]
fn spawn_mortal() {
    let bot = Bot::new("Bot").at([2.5, 64.0, 2.5]).spawn();
    if let Some(bot) = bot {
        bot.give("apple");
    }
}
"#;

fn dying_rules() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("dying_rules", DYING_RULES), "dying_rules"))
}

#[test]
fn hurt_and_dying_answers_change_damage_criticals_items_and_respawn() {
    let mut server = server(GameMode::Survival, [plugin("dying_rules", dying_rules())]);
    let ana = server.join("Ana");
    let halfer = server.join("Halfer");
    let soft = server.join("SoftCrit");
    let both = server.join("Both");
    let bad = server.join("BadDmg");
    let nan = server.join("NanDmg");
    let spared = server.join("Spared");
    let bad_place = server.join("BadPlace");
    let high_place = server.join("HighPlace");
    server.tick();

    let crit_attack = |server: &mut TestServer, attacker: PlayerId, victim: PlayerId| {
        let [x, y, z] = server.player(victim).unwrap().position();
        server.walk_to(attacker, [x, y + 1.5, z + 1.5]);
        server.walk_to(attacker, [x, y + 0.5, z + 1.5]);
        server.packets(victim);
        server.attack(attacker, victim);
        server.tick();
        server.packets(victim).into_iter().any(|packet| {
            matches!(packet, GamePacket::Animate(anim) if anim.action == ANIMATE_CRITICAL_HIT)
        })
    };

    assert!(!crit_attack(&mut server, both, ana));
    assert!((server.player(ana).unwrap().health() - 18.5).abs() < 0.01);

    server.ticks(15);
    assert!(!crit_attack(&mut server, soft, ana));
    assert!(server.player(ana).unwrap().health() < 18.5);

    server.ticks(15);
    let before_halfer = server.player(ana).unwrap().health();
    assert!(crit_attack(&mut server, halfer, ana));
    assert!((before_halfer - server.player(ana).unwrap().health() - 0.5).abs() < 0.01);

    server.ticks(15);
    let before_bad = server.player(ana).unwrap().health();
    server.attack(bad, ana);
    server.tick();
    assert!(before_bad - server.player(ana).unwrap().health() >= 1.0);

    server.ticks(15);
    let before_nan = server.player(ana).unwrap().health();
    server.attack(nan, ana);
    server.tick();
    assert!(before_nan - server.player(ana).unwrap().health() >= 1.0);

    assert!(server.hold(ana, "apple", 3));
    server.ticks(15);
    while server.player(ana).unwrap().health() > 1.5 {
        server.attack(both, ana);
        server.ticks(15);
    }
    server.messages(ana);
    server.attack(both, ana);
    server.tick();
    let ana_session = server.player(ana).unwrap();
    assert!(ana_session.is_alive());
    assert_eq!(ana_session.position(), [15.5, 64.0, 15.5]);
    assert_eq!(ana_session.inventory().held().map(|s| s.count), Some(3));
    assert!(server.messages(ana).contains(&"dying:Ana:Both".to_owned()));

    server.messages(spared);
    server.console("kill Spared");
    server.tick();
    assert!(server.player(spared).unwrap().is_alive());
    assert_eq!(server.player(spared).unwrap().health(), 20.0);
    assert!(server.messages(spared).contains(&"spared".to_owned()));

    assert!(server.hold(bad_place, "apple", 2));
    server.console("kill BadPlace");
    server.tick();
    assert!(!server.player(bad_place).unwrap().is_alive());
    assert_eq!(
        server
            .player(bad_place)
            .unwrap()
            .inventory()
            .held()
            .map(|s| s.count),
        Some(2)
    );

    server.console("kill HighPlace");
    server.tick();
    assert!(!server.player(high_place).unwrap().is_alive());

    assert!(server.run(spared, "/spawn-mortal").is_empty());
    let bot_id = FIRST_PUPPET_ID;
    assert!(server.player(bot_id).is_some());
    server.console("kill Bot");
    server.tick();
    let bot_session = server.player(bot_id).unwrap();
    assert!(bot_session.is_alive());
    assert_eq!(bot_session.position(), [8.5, 64.0, 8.5]);
    assert_eq!(bot_session.inventory().held().map(|s| s.count), Some(1));
}

const OWNED_BOT: &str = r#"use meow::*;

#[derive(Default)]
struct Owned(Option<Player>);

#[event]
fn start(owned: &mut Owned) {
    owned.0 = Bot::new("OwnedBot").at([5.5, 64.0, 5.5]).spawn();
}

#[command("Checks owned bot")]
fn owned_pos(owned: &mut Owned) -> String {
    match owned.0.and_then(|bot| bot.position()) {
        Some(pos) => format!("{:.2},{:.2},{:.2}", pos.x, pos.y, pos.z),
        None => "none".to_owned(),
    }
}

#[command("Tries to crash the plugin")]
fn crash_me() {
    core::arch::wasm32::unreachable();
}
"#;

const MEDDLER: &str = r#"use meow::*;

#[command("Tries to steer, swing and remove everyone")]
fn meddle() -> String {
    let mut tried = 0;
    for who in players() {
        tried += 1;
        who.steer(Steering {
            forward: 1.0,
            sprint: true,
            yaw: 45.0,
            ..Steering::default()
        });
        who.swing();
        who.remove_bot();
    }
    tried.to_string()
}
"#;

const KEEPER: &str = r#"use meow::*;

#[event]
fn start() {
    Bot::new("KeeperBot").at([2.5, 64.0, 2.5]).spawn();
}
"#;

fn owned_bot() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("owned_bot", OWNED_BOT), "owned_bot"))
}

fn meddler() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("meddler", MEDDLER), "meddler"))
}

fn keeper() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("keeper", KEEPER), "keeper"))
}

#[test]
fn a_plugin_cannot_control_another_plugins_bot_or_a_real_player() {
    let mut server = server(
        GameMode::Survival,
        [plugin("owned", owned_bot()), plugin("meddler", meddler())],
    );
    let ana = server.join("Ana");
    server.tick();
    let bot_id = FIRST_PUPPET_ID;
    assert_eq!(server.run(ana, "/owned-pos"), ["5.50,64.00,5.50"]);

    server.packets(ana);
    assert_eq!(server.run(ana, "/meddle"), ["2"]);
    server.ticks(10);

    assert!(server.player(ana).is_some());
    assert!(server.player(bot_id).is_some());
    assert_eq!(server.run(ana, "/owned-pos"), ["5.50,64.00,5.50"]);
    assert!(!server.packets(ana).iter().any(|packet| {
        matches!(packet, GamePacket::Animate(anim) if anim.action == ANIMATE_SWING_ARM)
    }));
}

static BOT_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_bot_folder(plugins: Vec<Plugin>) {
    *BOT_FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct BotFolder;

impl Module for BotFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = BOT_FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn reload_restart_and_stop_remove_a_plugins_bots() {
    change_bot_folder(vec![
        plugin("owned", owned_bot()),
        plugin("keeper", keeper()),
    ]);
    let modules = Plugins::default().add_to(Modules::default().with(|| BotFolder));
    let mut server = match TestServer::with_modules(GameMode::Survival, &modules) {
        Ok(server) => server,
        Err(err) => unreachable!("{err}"),
    };
    server.start();
    let ana = server.join("Ana");
    server.tick();
    let owned_id = FIRST_PUPPET_ID;
    let keeper_id = FIRST_PUPPET_ID + 1;
    assert!(server.player(owned_id).is_some());
    assert!(server.player(keeper_id).is_some());

    server.packets(ana);
    change_bot_folder(vec![plugin("keeper", keeper())]);
    assert!(server.reload_options().is_ok());
    server.tick();
    assert!(server.player(owned_id).is_none());
    assert!(server.player(keeper_id).is_some());
    assert!(
        server
            .packets(ana)
            .iter()
            .any(|packet| matches!(packet, GamePacket::RemoveActor(_)))
    );

    let mut replaced_keeper = keeper().to_vec();
    replaced_keeper.extend_from_slice(&[0, 3, 2, b'v', b'2']);
    change_bot_folder(vec![plugin("keeper", &replaced_keeper)]);
    assert!(server.reload_options().is_ok());
    server.tick();
    assert!(server.player(keeper_id).is_none());
    assert!(server.player(FIRST_PUPPET_ID + 2).is_some());

    let mut server = TestServer::with_modules(
        GameMode::Survival,
        &Plugins::from_iter([plugin("owned", owned_bot())]).add_to(Modules::default()),
    )
    .unwrap();
    server.start();
    let ana = server.join("Ana");
    server.tick();
    assert!(server.player(FIRST_PUPPET_ID).is_some());
    assert_eq!(server.run(ana, "/crash-me").len(), 1);
    server.tick();
    assert!(server.player(FIRST_PUPPET_ID).is_none());
    assert!(server.player(FIRST_PUPPET_ID + 1).is_some());
}

const LIMITS_PLUGIN: &str = r#"use meow::*;

const SKIN: [u8; 64 * 64 * 4] = [0xaa; 64 * 64 * 4];

#[command("Spawns bots with bad or missing skins")]
fn spawn_skins() -> String {
    let empty = Bot::new("EmptySkin").skin(&[]).spawn().is_some();
    let short = Bot::new("ShortSkin").skin(&[1, 2, 3, 4]).spawn().is_some();
    let huge = Bot::new("HugeSkin")
        .slim_skin(&vec![9; 100_000])
        .spawn()
        .is_some();
    let plain = Bot::new("Plain").spawn().is_some();
    format!("{empty}:{short}:{huge}:{plain}")
}

#[command("Tries bad numbers when spawning bots")]
fn spawn_bad() -> String {
    let cases = [
        Bot::new("").spawn(),
        Bot::new("NanPos").at([f32::NAN, 64.0, 0.0]).spawn(),
        Bot::new("InfPos").at([f32::INFINITY, 64.0, 0.0]).spawn(),
        Bot::new("HighPos").at([0.0, 5000.0, 0.0]).spawn(),
        Bot::new("LowPos").at([0.0, -100.0, 0.0]).spawn(),
        Bot::new("FarPos").at([1e9, 64.0, 0.0]).spawn(),
        Bot::new("NanYaw").facing(f32::NAN).spawn(),
        Bot::new("InfYaw").facing(f32::NEG_INFINITY).spawn(),
    ];
    format!("{}", cases.into_iter().flatten().count())
}

#[command("Spawns bots until the limit")]
fn fill_bots() -> String {
    let mut spawned = 0;
    for i in 0..(MAX_BOTS + 10) {
        if Bot::new(format!("B{i}")).skin(&SKIN).spawn().is_some() {
            spawned += 1;
        }
    }
    spawned.to_string()
}

const MAX_BOTS: usize = 105;

#[command("Steers a bot with bad numbers")]
fn bad_steer() -> String {
    let Some(bot) = Bot::new("Steered").at([3.5, 64.0, 3.5]).spawn() else {
        return "none".to_owned();
    };
    bot.steer(Steering {
        forward: f32::NAN,
        sideways: f32::INFINITY,
        pitch: f32::NAN,
        yaw: f32::NEG_INFINITY,
        ..Steering::default()
    });
    format!("{:?}", bot.position())
}
"#;

fn limits_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("limits_plugin", LIMITS_PLUGIN), "limits_plugin"))
}

#[test]
fn bot_skins_bad_numbers_sharing_and_limit_are_enforced() {
    let mut world = server(GameMode::Survival, [plugin("limits", limits_plugin())]);
    let ana = world.join("Ana");
    assert_eq!(world.run(ana, "/spawn-bad"), ["0"]);
    assert_eq!(world.run(ana, "/spawn-skins"), ["true:true:true:true"]);
    for offset in 0..4 {
        let profile = world.level().profile(FIRST_PUPPET_ID + offset).unwrap();
        assert_eq!(*profile.skin, Skin::default());
    }
    assert!(world.run(ana, "/bad-steer")[0].contains("3.5"));
    world.ticks(5);
    assert_eq!(
        world.player(FIRST_PUPPET_ID + 4).unwrap().position(),
        [3.5, 64.0, 3.5]
    );

    let mut crowded = server(GameMode::Survival, [plugin("limits", limits_plugin())]);
    let ana = crowded.join("Ana");
    assert_eq!(crowded.run(ana, "/fill-bots"), [MAX_PUPPETS.to_string()]);
    let first_skin = &crowded.level().profile(FIRST_PUPPET_ID).unwrap().skin;
    let last_skin = &crowded
        .level()
        .profile(FIRST_PUPPET_ID + u64::try_from(MAX_PUPPETS - 1).unwrap())
        .unwrap()
        .skin;
    assert!(Arc::ptr_eq(first_skin, last_skin));
}

#[test]
fn endless_tick_and_untrusted_bot_wire_messages_are_handled_safely() {
    let endless_tick = handmade(r#"(func (export "xo1:event:tick") (loop $again (br $again)))"#);
    let mut world = server(GameMode::Creative, [plugin("endless_tick", &endless_tick)]);
    let ana = world.join("Ana");
    world.ticks(5);
    world.say(ana, "hello");
    assert!(world.messages(ana).contains(&"<Ana> hello".to_owned()));

    let long_name = format!(r"\01\0e\81\01{}\00\00\00\00\00\00\00\00", "a".repeat(129));
    let wire_bots = handmade(&format!(
        r#"(data (i32.const 64) "\01\0e\03Bot\00\02\05hello\00\00\00\00\00\00\00")
        (data (i32.const 128) "{long_name}")
        (func (export "xo1:event:start")
            (call $send (i32.const 128) (i32.const 141))
            (call $send (i32.const 64) (i32.const 21)))"#
    ));
    let mut wired = server(GameMode::Survival, [plugin("wire_bots", &wire_bots)]);
    wired.tick();
    assert!(wired.player(FIRST_PUPPET_ID).is_some());
    assert!(wired.player(FIRST_PUPPET_ID + 1).is_none());
    assert_eq!(
        *wired.level().profile(FIRST_PUPPET_ID).unwrap().skin,
        Skin::default()
    );
}

const SCENE_PLUGIN: &str = r#"use meow::*;

#[derive(Default)]
struct SceneState {
    shown: Option<Shown>,
}

#[command("Shows text, item, block and private displays")]
fn show_displays(player: Player, state: &mut SceneState) -> String {
    let text = Display::text("Hello").at([2.5, 65.0, 2.5]).show();
    let item = Display::item("diamond").at([3.5, 65.0, 2.5]).show();
    let block = Display::block("stone")
        .at([4.5, 65.0, 2.5])
        .scale(2.0)
        .show();
    let secret = Display::text("Secret")
        .at([2.5, 65.0, 3.5])
        .only_for(player)
        .show();
    state.shown = text;
    format!(
        "{}:{}:{}:{}",
        text.is_some(),
        item.is_some(),
        block.is_some(),
        secret.is_some()
    )
}

#[command("Updates and moves the shown display")]
fn edit_display(state: &mut SceneState) {
    if let Some(shown) = state.shown {
        shown.set_text("Updated");
        shown.move_to([6.5, 66.0, 2.5]);
    }
}

#[command("Removes the shown display")]
fn drop_display(state: &mut SceneState) {
    if let Some(shown) = state.shown.take() {
        shown.remove();
    }
}

#[command("Spawns displays with bad inputs")]
fn bad_displays() -> String {
    let cases = [
        Display::text("Zero").at([1.5, 65.0, 1.5]).scale(0.0).show(),
        Display::text("Neg").at([1.5, 65.0, 1.5]).scale(-1.0).show(),
        Display::text("Nan").at([1.5, 65.0, 1.5]).scale(f32::NAN).show(),
        Display::text("Inf")
            .at([1.5, 65.0, 1.5])
            .scale(f32::INFINITY)
            .show(),
        Display::text("Huge").at([1.5, 65.0, 1.5]).scale(100.0).show(),
        Display::text("NanPos")
            .at([f32::NAN, 65.0, 1.5])
            .show(),
        Display::text("HighPos").at([0.0, 5000.0, 0.0]).show(),
        Display::item("unicorn").at([1.5, 65.0, 1.5]).show(),
        Display::block("unicorn").at([1.5, 65.0, 1.5]).show(),
    ];
    cases.into_iter().flatten().count().to_string()
}

#[command("Ignores bad updates on an existing display")]
fn bad_display_edit(state: &mut SceneState) {
    if let Some(shown) = state.shown {
        shown.set_text("x".repeat(5_000));
        shown.move_to([f32::NAN, 65.0, 1.5]);
        shown.move_to([0.0, 5000.0, 0.0]);
    }
}

#[command("Fills displays until the limit")]
fn fill_displays() -> String {
    let mut shown = 0;
    for i in 0..260 {
        if Display::text(format!("D{i}"))
            .at([1.5, 65.0, 1.5])
            .show()
            .is_some()
        {
            shown += 1;
        }
    }
    shown.to_string()
}

#[command("Spawns one private display")]
fn secret_display(player: Player) -> String {
    Display::text("Private")
        .at([1.5, 65.0, 1.5])
        .only_for(player)
        .show()
        .is_some()
        .to_string()
}

#[command("Sets weather, time and particle")]
fn set_scene() -> String {
    set_weather(Weather::Rain);
    set_time(18_000);
    show_particle("minecraft:heart_particle", [1.5, 65.0, 1.5]);
    time().to_string()
}

#[command("Sets weather by name")]
fn weather_kind(kind: String) {
    let weather = match kind.as_str() {
        "rain" => Weather::Rain,
        "thunder" => Weather::Thunder,
        _ => Weather::Clear,
    };
    set_weather(weather);
}

#[command("Sends bad particle and explosion numbers")]
fn bad_scene() {
    show_particle("", [1.5, 65.0, 1.5]);
    show_particle("bad name", [1.5, 65.0, 1.5]);
    show_particle("minecraft:heart_particle", [f32::NAN, 64.0, 0.0]);
    show_particle("minecraft:heart_particle", [0.0, 5000.0, 0.0]);
    Explosion::new(f32::NAN).at([0.5, 64.0, 0.5]).explode();
    Explosion::new(-1.0).at([0.5, 64.0, 0.5]).explode();
    Explosion::new(100.0).at([0.5, 64.0, 0.5]).explode();
    Explosion::new(2.0).at([f32::INFINITY, 64.0, 0.5]).explode();
}

#[command("Triggers configured explosions")]
fn boom(player: Player, kind: String, x: f32, y: f32, z: f32) {
    let blast = Explosion::new(2.0).at([x, y, z]).by(player);
    match kind.as_str() {
        "no_blocks" => blast.without_blocks().explode(),
        "no_damage" => blast.without_damage().explode(),
        "cosmetic" => Explosion::new(2.0)
            .at([x, y, z])
            .without_blocks()
            .without_damage()
            .explode(),
        _ => blast.explode(),
    }
}

#[event]
fn was_hurt(player: Player, attacker: Option<Player>, amount: f32) {
    let who = attacker.map_or_else(|| "none".to_owned(), |who| who.name());
    broadcast(format!("was_hurt:{}:{who}:{}", player.name(), amount > 0.0));
}

#[event]
fn chat(message: String) -> Answer {
    if message == "judge_scene" {
        let shown = Display::text("Judge").at([1.5, 65.0, 1.5]).show().is_some();
        let now = time();
        set_time(20_000);
        set_weather(Weather::Thunder);
        show_particle("minecraft:heart_particle", [1.5, 65.0, 1.5]);
        return deny(format!("judge:{shown}:{now}"));
    }
    allow()
}
"#;

const DISPLAY_OWNER: &str = r#"use meow::*;

#[event]
fn start() {
    Display::text("Owned").at([2.5, 65.0, 2.5]).show();
}

#[command("Tries to crash the plugin")]
fn crash_owner() {
    core::arch::wasm32::unreachable();
}
"#;

const DISPLAY_KEEPER: &str = r#"use meow::*;

#[event]
fn start() {
    Display::text("Keeper").at([3.5, 65.0, 3.5]).show();
}
"#;

fn scene_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("scene_plugin", SCENE_PLUGIN), "scene_plugin"))
}

fn display_owner() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("display_owner", DISPLAY_OWNER), "display_owner"))
}

fn display_keeper() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("display_keeper", DISPLAY_KEEPER), "display_keeper"))
}

#[test]
fn plugin_displays_weather_time_particles_and_explosions_are_seen_in_packets() {
    let mut server = server(GameMode::Survival, [plugin("scene", scene_plugin())]);
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.walk_to(ben, [0.5, 64.0, 6.0]);
    server.ticks(3);
    server.packets(ana);
    server.packets(ben);

    assert_eq!(server.run(ana, "/show-displays"), ["true:true:true:true"]);
    server.tick();

    let ana_packets = server.packets(ana);
    let ben_packets = server.packets(ben);
    assert!(ana_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor)
            if actor.kind == "minecraft:falling_block"
                && actor.metadata.0.get(&METADATA_NAME)
                    == Some(&MetadataValue::String("Hello".to_owned()))
                && actor.metadata.0.get(&METADATA_ALWAYS_SHOW_NAME)
                    == Some(&MetadataValue::Byte(1))
    )));
    assert!(ana_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddItemActor(item)
            if server.level().item_name(&item.item.stack) == Some("minecraft:diamond")
    )));
    let stone = server.level().block("stone").unwrap().cast_signed();
    assert!(ana_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor)
            if actor.metadata.0.get(&METADATA_SCALE) == Some(&MetadataValue::Float(2.0))
                && actor.metadata.0.get(&METADATA_VARIANT) == Some(&MetadataValue::Int(stone))
    )));
    assert!(ana_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor)
            if actor.metadata.0.get(&METADATA_NAME)
                == Some(&MetadataValue::String("Secret".to_owned()))
    )));
    assert!(!ben_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor)
            if actor.metadata.0.get(&METADATA_NAME)
                == Some(&MetadataValue::String("Secret".to_owned()))
    )));

    assert!(server.run(ana, "/edit-display").is_empty());
    server.tick();
    let edit_packets = server.packets(ana);
    assert!(edit_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::SetActorData(data)
            if data.runtime_id == FIRST_DISPLAY_ID
                && data.metadata.0.get(&METADATA_NAME)
                    == Some(&MetadataValue::String("Updated".to_owned()))
    )));
    assert!(edit_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::MoveActorAbsolute(moved)
            if moved.runtime_id == FIRST_DISPLAY_ID && moved.position == [6.5, 66.0, 2.5]
    )));

    assert!(server.run(ana, "/bad-display-edit").is_empty());
    server.tick();
    assert!(server.packets(ana).is_empty());

    assert!(server.run(ana, "/drop-display").is_empty());
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::RemoveActor(removed)
            if removed.unique_id == FIRST_DISPLAY_ID.cast_signed()
    )));

    assert_eq!(server.run(ana, "/bad-displays"), ["0"]);
    assert_eq!(server.run(ana, "/set-scene"), ["18000"]);
    let scene_packets = server.packets(ana);
    assert!(scene_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::WorldEvent(event)
            if event.event == WORLD_EVENT_START_RAIN
    )));
    assert!(scene_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::WorldEvent(event)
            if event.event == WORLD_EVENT_STOP_THUNDER
    )));
    assert!(
        scene_packets
            .iter()
            .any(|packet| *packet == GamePacket::SetTime(18_000))
    );
    assert!(scene_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::SpawnParticle(particle)
            if particle.name == "minecraft:heart_particle"
                && particle.position == [1.5, 65.0, 1.5]
    )));

    assert!(server.run(ana, "/weather-kind thunder").is_empty());
    let thunder_packets = server.packets(ana);
    assert!(thunder_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::WorldEvent(event) if event.event == WORLD_EVENT_START_THUNDER
    )));
    assert!(server.run(ana, "/weather-kind clear").is_empty());
    let clear_packets = server.packets(ana);
    assert!(clear_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::WorldEvent(event) if event.event == WORLD_EVENT_STOP_RAIN
    )));

    server.packets(ana);
    assert!(server.run(ana, "/bad-scene").is_empty());
    server.tick();
    assert!(server.packets(ana).is_empty());

    server.messages(ana);
    server.say(ana, "judge_scene");
    assert_eq!(server.messages(ana), ["judge:false:18000"]);
    assert!(
        !server
            .packets(ana)
            .iter()
            .any(|packet| *packet == GamePacket::SetTime(20_000))
    );
    server.tick();
    let deferred_packets = server.packets(ana);
    assert!(
        deferred_packets
            .iter()
            .any(|packet| *packet == GamePacket::SetTime(20_000))
    );
    assert!(deferred_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::WorldEvent(event) if event.event == WORLD_EVENT_START_THUNDER
    )));
    assert!(deferred_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::SpawnParticle(particle)
            if particle.name == "minecraft:heart_particle"
    )));

    server.console("fill 0 64 6 0 64 6 white_wool");
    server.tick();
    server.messages(ana);
    server.packets(ben);
    assert!(server.run(ana, "/boom no_blocks 1.5 64.5 6.5").is_empty());
    server.tick();
    assert_eq!(server.block_at([0, 64, 6]), Some("minecraft:white_wool"));
    assert!(server.player(ben).unwrap().health() < 20.0);
    assert!(
        server
            .messages(ana)
            .contains(&"was_hurt:Ben:Ana:true".to_owned())
    );
    assert!(server.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::PlaySound(sound) if sound.name == "random.explode"
    )));

    server.ticks(15);
    let before_no_damage = server.player(ben).unwrap().health();
    server.messages(ana);
    server.packets(ben);
    assert!(server.run(ana, "/boom no_damage 1.5 64.5 6.5").is_empty());
    server.tick();
    assert_eq!(server.block_at([0, 64, 6]), Some("minecraft:air"));
    assert_eq!(server.player(ben).unwrap().health(), before_no_damage);
    assert!(server.messages(ana).is_empty());
    let no_damage_packets = server.packets(ben);
    assert!(no_damage_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::PlaySound(sound) if sound.name == "random.explode"
    )));
    assert!(
        !no_damage_packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::ActorEvent(_)))
    );
    assert!(
        !no_damage_packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::SetActorMotion(_)))
    );

    server.console("fill 0 64 6 0 64 6 white_wool");
    server.tick();
    server.packets(ben);
    assert!(server.run(ana, "/boom cosmetic 1.5 64.5 6.5").is_empty());
    server.tick();
    assert_eq!(server.block_at([0, 64, 6]), Some("minecraft:white_wool"));
    assert_eq!(server.player(ben).unwrap().health(), before_no_damage);
    assert!(server.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::SpawnParticle(particle)
            if particle.name == "minecraft:huge_explosion_emitter"
    )));
}

#[test]
fn plugin_displays_limit_at_256_and_isolate_between_plugins() {
    let meddler = handmade(
        r#"(data (i32.const 64) "\00\2c\80\80\80\80\80\80\01")
        (data (i32.const 96) "\00\2a\80\80\80\80\80\80\01\04hack")
        (data (i32.const 128) "\00\2b\80\80\80\80\80\80\01\00\00\00\00\00\00\00\00\00\00\00\00")
        (data (i32.const 160) "\00\2f\08bad name\00\00\00\00\00\00\80\42\00\00\00\00")
        (data (i32.const 192) "\00\30\00\00\00\00\00\00\80\42\00\00\00\00\00\00\c0\7f\00\01\01")
        (func (export "xo1:event:chat")
            (call $send (i32.const 64) (i32.const 9))
            (call $send (i32.const 96) (i32.const 14))
            (call $send (i32.const 128) (i32.const 21))
            (call $send (i32.const 160) (i32.const 23))
            (call $send (i32.const 192) (i32.const 21)))"#,
    );
    let mut server = server(
        GameMode::Survival,
        [
            plugin("owner", display_owner()),
            plugin("meddler", &meddler),
        ],
    );
    let ana = server.join("Ana");
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor) if actor.runtime_id == FIRST_DISPLAY_ID
    )));

    server.say(ana, "try meddle");
    server.tick();
    let packets = server.packets(ana);
    assert!(
        !packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::RemoveActor(_)))
    );
    assert!(
        !packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::SetActorData(_)))
    );
    assert!(
        !packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::MoveActorAbsolute(_)))
    );
    assert!(
        !packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::SpawnParticle(_)))
    );

    let mut crowded = server_with_scene();
    let ana = crowded.join("Ana");
    let ben = crowded.join("Ben");
    assert_eq!(crowded.run(ben, "/secret-display"), ["true"]);
    crowded.leave(ben);
    crowded.tick();
    assert_eq!(crowded.run(ana, "/fill-displays"), ["256"]);
}

fn server_with_scene() -> TestServer {
    server(GameMode::Survival, [plugin("scene", scene_plugin())])
}

static DISPLAY_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_display_folder(plugins: Vec<Plugin>) {
    *DISPLAY_FOLDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct DisplayFolder;

impl Module for DisplayFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = DISPLAY_FOLDER
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn reload_and_failure_remove_a_plugins_displays() {
    change_display_folder(vec![
        plugin("owner", display_owner()),
        plugin("keeper", display_keeper()),
    ]);
    let modules = Plugins::default().add_to(Modules::default().with(|| DisplayFolder));
    let mut server = match TestServer::with_modules(GameMode::Survival, &modules) {
        Ok(server) => server,
        Err(err) => unreachable!("{err}"),
    };
    server.start();
    let ana = server.join("Ana");
    server.tick();
    let packets = server.packets(ana);
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor) if actor.runtime_id == FIRST_DISPLAY_ID
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor) if actor.runtime_id == FIRST_DISPLAY_ID + 1
    )));

    change_display_folder(vec![plugin("keeper", display_keeper())]);
    assert!(server.reload_options().is_ok());
    server.tick();
    let packets = server.packets(ana);
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::RemoveActor(removed)
            if removed.unique_id == FIRST_DISPLAY_ID.cast_signed()
    )));
    assert!(!packets.iter().any(|packet| matches!(
        packet,
        GamePacket::RemoveActor(removed)
            if removed.unique_id == (FIRST_DISPLAY_ID + 1).cast_signed()
    )));

    let mut replaced_keeper = display_keeper().to_vec();
    replaced_keeper.extend_from_slice(&[0, 3, 2, b'v', b'2']);
    change_display_folder(vec![plugin("keeper", &replaced_keeper)]);
    assert!(server.reload_options().is_ok());
    server.tick();
    let packets = server.packets(ana);
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::RemoveActor(removed)
            if removed.unique_id == (FIRST_DISPLAY_ID + 1).cast_signed()
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor) if actor.runtime_id == FIRST_DISPLAY_ID + 2
    )));

    let mut server = TestServer::with_modules(
        GameMode::Survival,
        &Plugins::from_iter([plugin("owner", display_owner())]).add_to(Modules::default()),
    )
    .unwrap();
    server.start();
    let ana = server.join("Ana");
    server.tick();
    server.packets(ana);
    assert_eq!(server.run(ana, "/crash-owner").len(), 1);
    server.tick();
    let packets = server.packets(ana);
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::RemoveActor(removed)
            if removed.unique_id == FIRST_DISPLAY_ID.cast_signed()
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor) if actor.runtime_id == FIRST_DISPLAY_ID + 1
    )));
}

const PLAYER_CONTROLS_PLUGIN: &str = r#"use meow::*;

#[derive(Default)]
struct SavedPlayer {
    remembered: Option<Player>,
}

#[event]
fn join(player: Player, state: &mut SavedPlayer) {
    if player.name() == "Ana" {
        state.remembered = Some(player);
    }
}

#[command("Shows interface elements")]
fn ui_show(player: Player) {
    let bar = BossBar::new("Storm")
        .progress(0.5)
        .colour(BarColour::Red)
        .style(BarStyle::TenParts);
    player.show_boss_bar(&bar);
    player.show_toast("News", "Ready");
    player.show_popup("Pop");
    player.show_tip("Tip");
    player.title("Hi");
    player.title(Title::new("Round 2").subtitle("Last one wins"));
    player.title(&Title::new("Round 3").times(0, 20, 5));
    player.clear_title();
    player.sound("random.click");
    player.stop_sound("random.click");
    player.stop_all_sounds();
    player.shake_camera(ShakeKind::Positional, 1.5, 40);
    player.hide_hud(&[HudElement::Health, HudElement::Food]);
    player.fade(Fade::to([10, 20, 30]).times(10, 20, 30));
}

#[command("Hides interface elements")]
fn ui_hide(player: Player) {
    player.hide_boss_bar();
    player.show_hud();
}

#[command("Applies movement controls")]
fn move_setup(player: Player, allow: bool) {
    player.allow_flight(allow);
    player.set_walk_speed(0.3);
    player.set_fly_speed(0.2);
}

#[command("Freezes or unfreezes a player")]
fn hold_player(player: Player, frozen: bool) {
    if frozen {
        player.freeze();
    } else {
        player.unfreeze();
    }
}

#[command("Lifts a player")]
fn lift_up(player: Player) {
    player.lift([0.0, 1.2, 0.0]);
}

#[command("Sets respawn, transfers, kicks, or kills")]
fn fate(player: Player, action: String) {
    match action.as_str() {
        "respawn" => player.set_respawn([12.5, 64.0, -8.5]),
        "kill" => player.kill(),
        "transfer" => player.transfer("play.example.com", 19132),
        "kick" => player.kick("bye"),
        _ => {}
    }
}

#[command("Updates player state")]
fn set_state(player: Player, other: Player) {
    player.set_name_tag("Tag");
    player.set_list_name("Listed");
    player.hide_from(other);
    player.set_max_health(30.0);
    player.set_experience(7, 0.5);
    player.set_burning(true);
    player.add_effect(Effect::Speed, 2, 200, true);
    player.remove_effect(Effect::Speed);
    player.set_offhand(Item::new("shield"));
    player.damage_held(5);
}

#[command("Clears player state")]
fn clear_state(player: Player, other: Player) {
    player.clear_name_tag();
    player.clear_list_name();
    player.show_to(other);
    player.set_burning(false);
    player.set_offhand(None);
}

#[command("Ignites or extinguishes a player")]
fn fire_state(player: Player, lit: bool) {
    if lit {
        player.ignite(40);
    } else {
        player.extinguish();
    }
}

#[command("Tries bad numbers and texts")]
fn bad_controls(player: Player, other: Player) {
    player.show_boss_bar(&BossBar::new("NaN").progress(f32::NAN));
    player.show_boss_bar(&BossBar::new("Big").progress(2.0));
    player.show_boss_bar(&BossBar::new("Neg").progress(-0.5));
    player.show_boss_bar(&BossBar::new("x".repeat(300)));
    player.show_toast("x".repeat(300), "ok");
    player.show_toast("ok", "x".repeat(300));
    player.show_popup("x".repeat(300));
    player.show_tip("x".repeat(300));
    player.stop_sound("bad sound");
    player.stop_sound("");
    player.shake_camera(ShakeKind::Positional, f32::NAN, 20);
    player.shake_camera(ShakeKind::Positional, 0.0, 20);
    player.shake_camera(ShakeKind::Positional, 10.0, 20);
    player.shake_camera(ShakeKind::Positional, 1.0, 0);
    player.shake_camera(ShakeKind::Positional, 1.0, 20_000);
    player.hide_hud(&[]);
    player.fade(Fade::black().times(300, 0, 0));
    player.set_walk_speed(f32::NAN);
    player.set_walk_speed(-0.1);
    player.set_walk_speed(50.0);
    player.set_fly_speed(f32::INFINITY);
    player.set_fly_speed(-0.1);
    player.set_fly_speed(50.0);
    player.lift([f32::NAN, 1.0, 0.0]);
    player.lift([20.0, 0.0, 0.0]);
    player.set_respawn([f32::NAN, 64.0, 0.0]);
    player.set_respawn([0.0, 5000.0, 0.0]);
    player.transfer("", 19132);
    player.transfer("bad host", 19132);
    player.transfer("play.example.com", 0);
    player.kick("x".repeat(5_000));
    player.set_name_tag("x".repeat(300));
    player.set_list_name("x".repeat(300));
    player.hide_from(player);
    player.set_max_health(f32::NAN);
    player.set_max_health(0.0);
    player.set_max_health(5000.0);
    player.set_experience(30_000, 0.5);
    player.set_experience(5, f32::NAN);
    player.set_experience(5, 1.5);
    player.set_experience(5, -0.1);
    player.ignite(0);
    player.damage_held(0);
    player.damage_held(50_000);
    let _ = other;
}

#[command("Uses all player calls on the remembered player")]
fn poke_remembered(state: &mut SavedPlayer, other: Player) {
    let Some(target) = state.remembered else {
        return;
    };
    target.show_boss_bar(&BossBar::new("Gone"));
    target.hide_boss_bar();
    target.show_toast("A", "B");
    target.show_popup("A");
    target.show_tip("A");
    target.clear_title();
    target.stop_sound("random.click");
    target.stop_all_sounds();
    target.shake_camera(ShakeKind::Rotational, 1.0, 20);
    target.hide_hud(&[HudElement::Health]);
    target.show_hud();
    target.fade(Fade::black());
    target.freeze();
    target.unfreeze();
    target.allow_flight(true);
    target.set_walk_speed(0.2);
    target.set_fly_speed(0.2);
    target.lift([0.0, 1.0, 0.0]);
    target.set_respawn([1.0, 64.0, 1.0]);
    target.transfer("play.example.com", 19132);
    target.kick("bye");
    target.kill();
    target.set_name_tag("Gone");
    target.clear_name_tag();
    target.set_list_name("Gone");
    target.clear_list_name();
    target.hide_from(other);
    target.show_to(other);
    target.set_max_health(24.0);
    target.set_experience(3, 0.5);
    target.set_burning(true);
    target.ignite(20);
    target.extinguish();
    target.remove_effect(Effect::Speed);
    target.set_offhand("shield");
    target.damage_held(1);
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "defer_controls" {
        player.freeze();
        player.set_max_health(26.0);
        player.hide_hud(&[HudElement::Crosshair]);
        return deny("deferred");
    }
    allow()
}
"#;

const TRAP_OWNER: &str = r#"use meow::*;

#[command("Traps Ana from Ben")]
fn trap(player: Player, other: Player) {
    player.freeze();
    player.set_walk_speed(0.0);
    player.show_boss_bar(&BossBar::new("Trapped"));
    player.hide_hud(&[HudElement::Health, HudElement::Food]);
    player.hide_from(other);
}

#[command("Crashes the plugin")]
fn crash_trap() {
    core::arch::wasm32::unreachable();
}

#[event]
fn chat(message: String) -> Answer {
    if message == "crash_judge" {
        core::arch::wasm32::unreachable();
    }
    allow()
}
"#;

const TRAP_OTHER: &str = r#"use meow::*;

#[command("Traps Cleo from Dan")]
fn other_trap(player: Player, other: Player) {
    player.freeze();
    player.hide_hud(&[HudElement::HotBar]);
    player.hide_from(other);
}

#[command("Slows the player")]
fn other_slow(player: Player) {
    player.set_walk_speed(0.0625);
}
"#;

fn player_controls_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| {
        build(
            &written("player_controls_plugin", PLAYER_CONTROLS_PLUGIN),
            "player_controls_plugin",
        )
    })
}

fn trap_owner() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("trap_owner", TRAP_OWNER), "trap_owner"))
}

fn trap_other() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("trap_other", TRAP_OTHER), "trap_other"))
}

#[test]
fn player_interface_movement_and_state_controls_work() {
    let mut server = server(
        GameMode::Survival,
        [plugin("controls", player_controls_plugin())],
    );
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    let cleo = server.join("Cleo");
    let dan = server.join("Dan");
    server.tick();
    server.packets(ana);
    server.packets(ben);
    server.packets(cleo);

    assert!(server.run(ana, "/ui-show").is_empty());
    let packets = server.packets(ana);
    assert!(server.player(ana).unwrap().boss_bar().is_some());
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::BossEvent(boss)
            if boss.change == BossChange::Show
                && boss.title == "Storm"
                && boss.progress == 0.5
                && boss.colour == 2
                && boss.overlay == 2
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::ToastRequest(toast)
            if toast == &ToastRequest {
                title: "News".to_owned(),
                message: "Ready".to_owned(),
            }
    )));
    assert!(
        packets
            .iter()
            .any(|packet| *packet == GamePacket::Text(Text::Popup("Pop".to_owned())))
    );
    assert!(
        packets
            .iter()
            .any(|packet| *packet == GamePacket::Text(Text::Tip("Tip".to_owned())))
    );
    assert!(
        packets
            .iter()
            .any(|packet| *packet == GamePacket::SetTitle(SetTitle::Clear))
    );
    for title in [
        SetTitle::Subtitle("Last one wins".to_owned()),
        SetTitle::Title("Round 3".to_owned()),
    ] {
        assert!(packets.contains(&GamePacket::SetTitle(title)));
    }
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::StopSound(StopSound::Named(name)) if name == "random.click"
    )));
    assert!(
        packets
            .iter()
            .any(|packet| *packet == GamePacket::StopSound(StopSound::All))
    );
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::CameraShake(CameraShake::Add {
            intensity,
            seconds,
            kind: ProtocolShakeKind::Positional,
        }) if (*intensity - 1.5).abs() < 0.01 && (*seconds - 2.0).abs() < 0.01
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::SetHud(hud)
            if !hud.is_shown
                && hud.elements == [ProtocolHudElement::Health, ProtocolHudElement::Food]
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(instruction)
            if instruction.fade.is_some_and(|fade| fade.times == Some([0.5, 1.0, 1.5]))
    )));

    assert!(server.run(ana, "/ui-hide").is_empty());
    let packets = server.packets(ana);
    assert!(server.player(ana).unwrap().boss_bar().is_none());
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::BossEvent(boss) if boss.change == BossChange::Hide
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::SetHud(hud) if hud.is_shown
    )));

    assert!(server.run(ana, "/move-setup true").is_empty());
    let packets = server.packets(ana);
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::UpdateAbilities(abilities)
            if abilities.layers.first().is_some_and(|layer| {
                (layer.values & ABILITY_MAY_FLY) != 0 && (layer.fly_speed - 0.2).abs() < 0.001
            })
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::UpdateAttributes(update)
            if update.attributes.iter().any(|attribute| {
                attribute.name == ATTRIBUTE_MOVEMENT && (attribute.value - 0.3).abs() < 0.001
            })
    )));
    assert!(server.run(ana, "/move-setup false").is_empty());
    let packets = server.packets(ana);
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::UpdateAbilities(abilities)
            if abilities.layers.first().is_some_and(|layer| (layer.values & ABILITY_MAY_FLY) == 0)
    )));

    assert!(server.run(ana, "/hold-player true").is_empty());
    assert!(server.player(ana).unwrap().is_frozen());
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::SetActorData(data)
            if matches!(
                data.metadata.0.get(&METADATA_FLAGS),
                Some(MetadataValue::Long(flags)) if (flags & (1_i64 << ACTOR_FLAG_IMMOBILE)) != 0
            )
    )));
    server.walk_to(ana, [5.5, 64.0, 0.5]);
    server.tick();
    assert_eq!(server.player(ana).unwrap().position(), SPAWN);

    assert!(server.run(ana, "/hold-player false").is_empty());
    assert!(!server.player(ana).unwrap().is_frozen());
    server.walk_to(ana, [3.5, 64.0, 0.5]);
    server.tick();
    assert_eq!(server.player(ana).unwrap().position(), [3.5, 64.0, 0.5]);
    server.walk_to(ana, SPAWN);
    server.tick();

    server.packets(ana);
    assert!(server.run(ana, "/lift-up").is_empty());
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::SetActorMotion(motion) if motion.velocity == [0.0, 1.2, 0.0]
    )));
    server.fall(ana, 10.0);
    server.tick();
    assert_eq!(server.player(ana).unwrap().health(), 20.0);

    assert!(server.hold(ana, "diamond_sword", 1));
    server.packets(ben);
    server.packets(ana);
    assert!(server.run(ana, "/set-state Ben").is_empty());
    server.tick();
    let session = server.player(ana).unwrap();
    assert_eq!(session.max_health(), 30.0);
    assert_eq!(session.experience().level, 7);
    assert!((session.experience().progress - 0.5).abs() < 0.001);
    assert!(session.pose().burning);
    assert!(session.effect(Effect::Speed).is_none());
    assert_eq!(
        server
            .level()
            .item_name(&session.inventory().offhand().stack),
        Some("minecraft:shield")
    );
    assert_eq!(session.inventory().held().unwrap().damage(), 5);
    assert!(!server.level().sees(ben, ana));
    let ana_packets = server.packets(ana);
    assert!(ana_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::MobEffect(effect) if effect.change == EffectChange::Removed
    )));
    assert!(ana_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::PlayerList(PlayerList::Add(entries))
            if entries.iter().any(|entry| entry.name == "Listed")
    )));
    let ben_packets = server.packets(ben);
    assert!(ben_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::SetActorData(data)
            if data.metadata.0.get(&METADATA_NAME)
                == Some(&MetadataValue::String("Tag".to_owned()))
    )));
    assert!(
        ben_packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::RemoveActor(_)))
    );

    assert!(server.run(ana, "/clear-state Ben").is_empty());
    server.tick();
    let session = server.player(ana).unwrap();
    assert!(!session.pose().burning);
    assert_eq!(session.inventory().offhand().stack.count, 0);
    assert!(server.level().sees(ben, ana));
    let ben_packets = server.packets(ben);
    assert!(ben_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddPlayer(shown)
            if shown.metadata.0.get(&METADATA_NAME)
                == Some(&MetadataValue::String("Ana".to_owned()))
    )));
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::PlayerList(PlayerList::Add(entries))
            if entries.iter().any(|entry| entry.name == "Ana")
    )));

    server.ticks(60);
    assert!(server.run(ana, "/fire-state true").is_empty());
    assert!(server.player(ana).unwrap().pose().burning);
    assert!(server.run(ana, "/fire-state false").is_empty());
    assert!(!server.player(ana).unwrap().pose().burning);

    server.ticks(60);
    assert!(server.run(ana, "/fate respawn").is_empty());
    assert!(server.run(ana, "/fate kill").is_empty());
    assert!(!server.player(ana).unwrap().is_alive());
    server.respawn(ana);
    server.tick();
    assert!(server.player(ana).unwrap().is_alive());
    assert_eq!(server.player(ana).unwrap().position(), [12.5, 64.0, -8.5]);

    server.packets(cleo);
    assert!(server.run(cleo, "/fate transfer").is_empty());
    assert!(server.packets(cleo).iter().any(|packet| {
        *packet
            == GamePacket::Transfer(Transfer {
                address: "play.example.com".to_owned(),
                port: 19132,
            })
    }));

    assert!(server.run(dan, "/fate kick").is_empty());
    assert!(server.player(dan).is_none());
    assert_eq!(server.kicked(dan).unwrap().message, "bye");

    server.leave(ana);
    server.ticks(100);
    server.packets(ben);
    assert!(server.run(ben, "/poke-remembered").is_empty());
    server.tick();
    assert!(server.player(ana).is_none());
    assert!(server.packets(ben).is_empty());
}

#[test]
fn bad_player_control_inputs_and_judged_deferral_are_enforced() {
    let mut server = server(
        GameMode::Survival,
        [plugin("controls", player_controls_plugin())],
    );
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.tick();
    assert!(server.hold(ana, "diamond_sword", 1));
    server.tick();
    server.packets(ana);
    server.packets(ben);

    assert!(server.run(ana, "/bad-controls Ben").is_empty());
    server.tick();
    let session = server.player(ana).unwrap();
    assert!(session.boss_bar().is_none());
    assert!(!session.is_frozen());
    assert_eq!(session.max_health(), 20.0);
    assert_eq!(session.experience().level, 0);
    assert_eq!(session.inventory().held().unwrap().damage(), 0);
    assert!(server.level().sees(ben, ana));
    assert!(server.packets(ana).is_empty());
    assert!(server.packets(ben).is_empty());

    server.messages(ana);
    server.say(ana, "defer_controls");
    assert_eq!(server.messages(ana), ["deferred"]);
    assert!(!server.player(ana).unwrap().is_frozen());
    assert_eq!(server.player(ana).unwrap().max_health(), 20.0);
    assert!(server.packets(ana).is_empty());

    server.tick();
    assert!(server.player(ana).unwrap().is_frozen());
    assert_eq!(server.player(ana).unwrap().max_health(), 26.0);
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::SetHud(hud)
            if !hud.is_shown && hud.elements == [ProtocolHudElement::Crosshair]
    )));

    let untrusted = handmade(
        r#"(data (i32.const 64) "\00\3a\01\0e\06\06\06\06\06\06\06\06\06\06\06\06\06\06")
        (data (i32.const 96) "\00\54\01\ff\ff\ff\ff\0f")
        (data (i32.const 128) "\00\44\01\08bad host\50")
        (data (i32.const 160) "\00\3c\01\00\00\00\ac\02\00\00")
        (func (export "xo1:event:chat")
            (call $send (i32.const 64) (i32.const 18))
            (call $send (i32.const 96) (i32.const 8))
            (call $send (i32.const 128) (i32.const 13))
            (call $send (i32.const 160) (i32.const 10)))"#,
    );
    let mut wired = server_from_plugins([plugin("untrusted", &untrusted)]);
    let cleo = wired.join("Cleo");
    assert!(wired.hold(cleo, "diamond_sword", 1));
    wired.tick();
    wired.packets(cleo);
    wired.say(cleo, "test");
    wired.tick();
    assert_eq!(
        wired
            .player(cleo)
            .unwrap()
            .inventory()
            .held()
            .unwrap()
            .damage(),
        0
    );
    let seen = wired.packets(cleo);
    assert!(
        seen.iter()
            .all(|packet| matches!(packet, GamePacket::Text(_)))
    );
}

fn server_from_plugins(plugins: impl IntoIterator<Item = Plugin>) -> TestServer {
    server(GameMode::Survival, plugins)
}

static TRAP_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_trap_folder(plugins: Vec<Plugin>) {
    *TRAP_FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct TrapFolder;

impl Module for TrapFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = TRAP_FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn reload_and_failure_restore_frozen_hidden_and_hud_only_for_that_plugin() {
    change_trap_folder(vec![
        plugin("trapper", trap_owner()),
        plugin("other", trap_other()),
    ]);
    let modules = Plugins::default().add_to(Modules::default().with(|| TrapFolder));
    let mut server = match TestServer::with_modules(GameMode::Survival, &modules) {
        Ok(server) => server,
        Err(err) => unreachable!("{err}"),
    };
    server.start();
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    let cleo = server.join("Cleo");
    let dan = server.join("Dan");
    server.tick();

    assert!(server.run(ana, "/trap Ben").is_empty());
    assert!(server.run(cleo, "/other-trap Dan").is_empty());
    server.tick();
    assert!(server.player(ana).unwrap().is_frozen());
    assert!(server.player(cleo).unwrap().is_frozen());
    assert!(!server.level().sees(ben, ana));
    assert!(!server.level().sees(dan, cleo));
    let speed = |server: &TestServer, id| server.player(id).unwrap().walk_speed().to_bits();
    assert_eq!(speed(&server, ana), 0.0_f32.to_bits());
    assert!(server.run(ana, "/other-slow").is_empty());

    server.packets(ana);
    server.packets(ben);
    server.packets(cleo);
    server.packets(dan);
    change_trap_folder(vec![plugin("other", trap_other())]);
    assert!(server.reload_options().is_ok());
    server.tick();

    assert!(!server.player(ana).unwrap().is_frozen());
    assert_eq!(speed(&server, ana), 0.0625_f32.to_bits());
    assert!(server.player(ana).unwrap().boss_bar().is_none());
    assert!(server.level().sees(ben, ana));
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::SetHud(hud) if hud.is_shown
    )));
    assert!(server.player(cleo).unwrap().is_frozen());
    assert!(!server.level().sees(dan, cleo));
    assert!(
        !server
            .packets(cleo)
            .iter()
            .any(|packet| matches!(packet, GamePacket::SetHud(hud) if hud.is_shown))
    );

    let mut replaced_other = trap_other().to_vec();
    replaced_other.extend_from_slice(&[0, 3, 2, b'v', b'2']);
    change_trap_folder(vec![plugin("other", &replaced_other)]);
    assert!(server.reload_options().is_ok());
    server.tick();
    assert!(!server.player(cleo).unwrap().is_frozen());
    assert_eq!(speed(&server, ana), 0.1_f32.to_bits());
    assert!(server.level().sees(dan, cleo));
    assert!(server.packets(cleo).iter().any(|packet| matches!(
        packet,
        GamePacket::SetHud(hud) if hud.is_shown
    )));

    let mut crash_server = server_from_plugins([plugin("trapper", trap_owner())]);
    let ana = crash_server.join("Ana");
    let ben = crash_server.join("Ben");
    crash_server.tick();

    assert!(crash_server.run(ana, "/trap Ben").is_empty());
    crash_server.tick();
    assert!(crash_server.player(ana).unwrap().is_frozen());
    assert!(!crash_server.level().sees(ben, ana));
    crash_server.packets(ana);
    assert_eq!(crash_server.run(ana, "/crash-trap").len(), 1);
    crash_server.tick();
    assert!(!crash_server.player(ana).unwrap().is_frozen());
    assert!(crash_server.level().sees(ben, ana));
    assert!(crash_server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::SetHud(hud) if hud.is_shown
    )));

    assert!(crash_server.run(ana, "/trap Ben").is_empty());
    crash_server.tick();
    assert!(crash_server.player(ana).unwrap().is_frozen());
    assert!(!crash_server.level().sees(ben, ana));
    crash_server.packets(ana);
    crash_server.say(ana, "crash_judge");
    crash_server.tick();
    assert!(!crash_server.player(ana).unwrap().is_frozen());
    assert!(crash_server.level().sees(ben, ana));
    assert!(crash_server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::SetHud(hud) if hud.is_shown
    )));
}

const EXTRA_EVENTS: &str = r#"use meow::*;

#[derive(Default)]
struct Watch {
    moves_locked: bool,
    refuse_pickups: bool,
}

#[command("Toggles move_items lock")]
fn lock_moves(locked: bool, watch: &mut Watch) {
    watch.moves_locked = locked;
}

#[command("Toggles pick_up_item refusal")]
fn lock_pickups(locked: bool, watch: &mut Watch) {
    watch.refuse_pickups = locked;
}

#[event]
fn jump(player: Player) {
    player.message("jumped");
}

#[event]
fn land(player: Player, blocks: f32) {
    player.message(format!("landed:{}", blocks > 0.5));
}

#[event]
fn sneak(player: Player, is_sneaking: bool) {
    player.message(format!("sneak:{is_sneaking}"));
}

#[event]
fn hold_slot(player: Player, slot: u8) {
    player.message(format!("hold:{slot}"));
}

#[event]
fn broke_block(player: Player, block: Block) {
    let after = block_at(block.position())
        .map(|current| current.name().to_owned())
        .unwrap_or_default();
    player.message(format!("broke_after:{}:{after}", block.name()));
}

#[event]
fn placed_block(player: Player, block: Block) {
    let after = block_at(block.position())
        .map(|current| current.name().to_owned())
        .unwrap_or_default();
    player.message(format!("placed_after:{}:{after}", block.name()));
}

#[event]
fn pick_up_item(player: Player, item: String, watch: &mut Watch) -> Answer {
    if watch.refuse_pickups && item == "diamond" {
        return deny("keep away");
    }
    if item == "emerald" {
        let seen_block = block_at([0, 63, 0]).is_some();
        let seen_loaded = is_loaded([0, 63, 0]);
        player.message(format!("allow_pickup:{}:{seen_block}:{seen_loaded}", player.name()));
        return deny("deferred_only_if_denied");
    }
    allow()
}

#[event]
fn picked_up(player: Player, item: String, count: u32) {
    player.message(format!("picked:{item}:{count}"));
}

#[event]
fn craft(player: Player, item: String, count: u32) {
    player.message(format!("crafted:{item}:{count}"));
}

#[event]
fn move_items(player: Player, watch: &mut Watch) -> Answer {
    if watch.moves_locked {
        let seen_block = block_at([0, 63, 0]).is_some();
        let seen_loaded = is_loaded([0, 63, 0]);
        player.message(format!("move_deferred:{}:{seen_block}:{seen_loaded}", player.name()));
        return deny("locked");
    }
    allow()
}
"#;

fn extra_events() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("extra_events", EXTRA_EVENTS), "extra_events"))
}

#[test]
fn jump_land_sneak_hold_broke_placed_pickup_craft_and_move_events_work() {
    let mut server = server(GameMode::Survival, [plugin("extra", extra_events())]);
    server.start();
    let ana = server.join("Ana");
    server.tick();
    server.messages(ana);

    server.press(ana, INPUT_START_JUMPING);
    server.tick();
    assert_eq!(server.messages(ana), ["jumped"]);

    server.fall(ana, 4.0);
    server.tick();
    assert_eq!(server.messages(ana), ["landed:true"]);

    server.press(ana, INPUT_START_SNEAKING);
    server.tick();
    assert_eq!(server.messages(ana), ["sneak:true"]);
    server.press(ana, INPUT_STOP_SNEAKING);
    server.tick();
    assert_eq!(server.messages(ana), ["sneak:false"]);

    server.select(ana, 3);
    server.tick();
    assert_eq!(server.messages(ana), ["hold:3"]);

    assert!(server.hold(ana, "stone", 1));
    server.tick();
    server.messages(ana);
    server.click_block(ana, [2, 63, 0]);
    server.tick();
    assert_eq!(server.block_at([2, 64, 0]), Some("minecraft:stone"));
    assert_eq!(server.messages(ana), ["placed_after:stone:stone"]);

    dig(&mut server, ana, [2, 64, 0], 160);
    assert_eq!(server.block_at([2, 64, 0]), Some("minecraft:air"));
    assert!(
        server
            .messages(ana)
            .contains(&"broke_after:stone:air".to_owned())
    );

    server.ticks(60);
    assert!(server.run(ana, "/lock-pickups true").is_empty());
    assert!(server.hold(ana, "diamond", 1));
    server.drop_held(ana);
    server.ticks(45);
    let diamond_pos = server
        .level()
        .dropped_items()
        .iter()
        .next()
        .unwrap()
        .1
        .position();
    server.walk_to(ana, diamond_pos);
    server.ticks(105);
    assert!(server.messages(ana).is_empty());
    assert_eq!(server.level().dropped_items().iter().count(), 1);
    assert_eq!(
        server
            .player(ana)
            .unwrap()
            .inventory()
            .count_item(server.level().item("diamond", 1).unwrap().network_id),
        0
    );

    assert!(server.hold(ana, "apple", 1));
    server.drop_held(ana);
    server.ticks(45);
    let apple_id = server.level().item("apple", 1).unwrap().network_id;
    let apple_pos = server
        .level()
        .dropped_items()
        .iter()
        .find(|(_, item)| item.stack().network_id == apple_id)
        .unwrap()
        .1
        .position();
    server.walk_to(ana, apple_pos);
    server.tick();
    assert_eq!(server.messages(ana), ["picked:apple:1"]);

    server.ticks(60);
    assert!(server.hold(ana, "oak_log", 1));
    server.tick();
    server.messages(ana);
    server.open_inventory(ana);
    assert!(server.lay(ana, 0, "oak_log", 1));
    let planks = server.level().item("oak_planks", 1).unwrap();
    let (recipe_id, _) = server
        .level()
        .recipes()
        .iter()
        .find(|(_, recipe)| {
            recipe.results.len() == 1
                && recipe.results[0].network_id == planks.network_id
                && recipe.ingredients.len() == 1
        })
        .unwrap();
    assert!(server.move_items(
        ana,
        vec![
            StackAction::CraftRecipe {
                recipe_id,
                times: 1,
            },
            StackAction::Consume {
                count: 1,
                source: server.grid_slot(ana, 0),
            },
            StackAction::Take {
                count: 4,
                source: TestServer::created_slot(),
                destination: server.inventory_slot(ana, 5),
            },
        ],
    ));
    server.tick();
    assert_eq!(server.messages(ana), ["crafted:oak_planks:4"]);

    server.ticks(60);
    assert!(server.run(ana, "/lock-moves true").is_empty());
    server.messages(ana);
    let moved = server.move_items(
        ana,
        vec![StackAction::Take {
            count: 1,
            source: server.inventory_slot(ana, 5),
            destination: server.inventory_slot(ana, 6),
        }],
    );
    assert!(!moved);
    assert_eq!(server.messages(ana), ["locked"]);
    server.tick();
    assert_eq!(server.messages(ana), ["move_deferred:Ana:false:false"]);
}

#[test]
fn craft_fires_for_each_result_and_unheard_events_cost_nothing() {
    struct PairCrafter(Vec<meow_player::ItemStack>);

    impl Module for PairCrafter {
        type Player = ();

        fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
            setup.recipes(vec![Recipe::Shapeless {
                name: "pair".to_owned(),
                ingredients: vec![Ingredient::Item {
                    name: "minecraft:dirt".to_owned(),
                    data: None,
                }],
                results: vec![
                    Product::new("minecraft:apple", 1),
                    Product::new("minecraft:stick", 2),
                ],
                priority: 0,
            }]);
            Ok(())
        }

        fn started(&mut self, level: &mut Control<'_, Self>) {
            level.open_stations(&[Station::Inventory]);
            if let (Some(apple), Some(stick)) = (level.item("apple", 1), level.item("stick", 2)) {
                self.0 = vec![apple, stick];
            }
        }

        fn may_craft(
            &mut self,
            _player: &mut PlayerView<'_, ()>,
            _station: Station,
            craft: &meow_player::Craft,
            inputs: &[meow_player::ItemStack],
        ) -> Option<meow_player::Crafted> {
            let meow_player::Craft::Recipe { times: 1, .. } = *craft else {
                return None;
            };
            let cell = inputs.iter().position(|stack| stack.count > 0)?;
            Some(meow_player::Crafted {
                consumed: vec![(cell, 1)],
                results: self.0.clone(),
                levels: 0,
            })
        }
    }

    let modules = Plugins::from_iter([plugin("extra", extra_events())])
        .add_to(Modules::default().with(|| PairCrafter(Vec::new())));
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let ana = server.join("Ana");
    assert!(server.hold(ana, "dirt", 1));
    server.tick();
    server.messages(ana);
    server.open_inventory(ana);
    assert!(server.lay(ana, 0, "dirt", 1));
    let (recipe_id, _) = server.level().recipes().iter().next().unwrap();
    assert!(server.move_items(
        ana,
        vec![
            StackAction::CraftRecipe {
                recipe_id,
                times: 1,
            },
            StackAction::Consume {
                count: 1,
                source: server.grid_slot(ana, 0),
            },
            StackAction::Create { results_slot: 0 },
            StackAction::Take {
                count: 1,
                source: TestServer::created_slot(),
                destination: server.inventory_slot(ana, 5),
            },
            StackAction::Create { results_slot: 1 },
            StackAction::Take {
                count: 2,
                source: TestServer::created_slot(),
                destination: server.inventory_slot(ana, 6),
            },
        ],
    ));
    server.tick();
    assert_eq!(server.messages(ana), ["crafted:apple:1", "crafted:stick:2"]);

    let quiet = handmade(
        r#"(data (i32.const 64) "\02\01\02ok")
        (func (export "xo1:event:chat") (call $send (i32.const 64) (i32.const 5)))
        (func (export "xo1:event:tick"))"#,
    );
    let mut plain = TestServer::with_modules(
        GameMode::Survival,
        &complete(
            Plugins::from_iter([plugin("quiet", &quiet)]).add_to(Modules::default()),
            |_| true,
        ),
    )
    .unwrap();
    plain.start();
    let ben = plain.join("Ben");
    plain.press(ben, INPUT_START_JUMPING);
    plain.press(ben, INPUT_START_SNEAKING);
    plain.select(ben, 2);
    assert!(plain.hold(ben, "apple", 1));
    plain.drop_held(ben);
    plain.ticks(45);
    let pos = plain
        .level()
        .dropped_items()
        .iter()
        .next()
        .unwrap()
        .1
        .position();
    plain.walk_to(ben, pos);
    plain.ticks(5);
    assert_eq!(plain.level().dropped_items().iter().count(), 0);
    plain.messages(ben);
    plain.say(ben, "hi");
    assert_eq!(plain.messages(ben), ["ok"]);
}

const SHOP_PLUGIN: &str = r#"use meow::*;

#[derive(Default)]
struct Shop {
    buys: u32,
}

fn buy_gem(player: Player, shop: &mut Shop) {
    shop.buys += 1;
    player.give("diamond");
    player.message(format!("bought:{}", shop.buys));
}

#[command("Opens the shop chest")]
fn shop(player: Player, shop: &mut Shop) {
    let menu = ChestMenu::new("Shop")
        .rows(3)
        .slot(13, Item::new("diamond").named("Buy"), buy_gem)
        .slot(0, "emerald", |who: Player, shop: &mut Shop| {
            shop.buys += 10;
            who.message(format!("bonus:{}", shop.buys));
        });
    player.show_chest(menu);
}

#[command("Opens a big chest")]
fn big_shop(player: Player) {
    let menu = ChestMenu::new("Big")
        .rows(6)
        .slot(50, Item::new("gold_ingot").count(2), |who: Player| {
            who.give("gold_ingot");
            who.message("big_ok");
        });
    player.show_chest(menu);
}

#[command("Closes the chest")]
fn shut_shop(player: Player) {
    player.close_chest();
}

#[command("Shows a form menu")]
fn form_menu(player: Player) {
    player.show_menu(Menu::new("Form").button("Ok", |who: Player| who.message("form_ok")));
}

#[command("Reports shop buys")]
fn shop_stats(shop: &mut Shop) -> String {
    shop.buys.to_string()
}

#[command("Tries bad chests")]
fn bad_chests(player: Player, kind: String) {
    let menu = match kind.as_str() {
        "rows" => ChestMenu::new("Bad").rows(5).slot(0, "diamond", |_| {}),
        "slot" => ChestMenu::new("Bad").rows(3).slot(27, "diamond", |_| {}),
        "big_slot" => ChestMenu::new("Bad").rows(6).slot(54, "diamond", |_| {}),
        "title" => ChestMenu::new("a".repeat(257)).slot(0, "diamond", |_| {}),
        "item" => ChestMenu::new("Bad").slot(0, "unicorn", |_| {}),
        "zero" => ChestMenu::new("Bad").slot(0, Item::new("diamond").count(0), |_| {}),
        "many" => ChestMenu::new("Bad").slot(0, Item::new("diamond").count(65), |_| {}),
        _ => ChestMenu::new("Ok"),
    };
    player.show_chest(menu);
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "judge_chest" {
        let menu = ChestMenu::new("Deferred")
            .rows(3)
            .slot(4, "apple", |who: Player| who.message("deferred_click"));
        player.show_chest(menu);
        return deny("chest_later");
    }
    if message == "judge_close" {
        player.close_chest();
        return deny("close_later");
    }
    allow()
}
"#;

const OTHER_SHOP: &str = r#"use meow::*;

#[command("Tries closing someone else's chest")]
fn meddle_chest(player: Player) {
    player.close_chest();
}

#[command("Opens another chest")]
fn other_chest(player: Player) {
    player.show_chest(ChestMenu::new("Other").slot(4, "apple", |_| {}));
}
"#;

fn shop_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("shop_plugin", SHOP_PLUGIN), "shop_plugin"))
}

fn other_shop() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("other_shop", OTHER_SHOP), "other_shop"))
}

static CHEST_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_chest_folder(plugins: Vec<Plugin>) {
    *CHEST_FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct ChestFolder;

impl Module for ChestFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = CHEST_FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn chest_menus_run_slots_keep_items_close_and_isolate_plugins() {
    let mut server = server(
        GameMode::Survival,
        [plugin("shop", shop_plugin()), plugin("other", other_shop())],
    );
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.tick();
    server.messages(ana);

    assert!(server.run(ana, "/shop").is_empty());
    let (title, items) = server.player(ana).unwrap().chest_menu().unwrap();
    assert_eq!(title, "Shop");
    assert_eq!(items.len(), 27);
    let bought_item = server.chest_item(ana, 13).unwrap();
    assert_eq!(
        server.level().item_name(bought_item),
        Some("minecraft:diamond")
    );
    assert_eq!(bought_item.custom_name(), Some("Buy"));

    server.ticks(10);
    assert!(server.run(ana, "/meddle-chest").is_empty());
    assert!(server.player(ana).unwrap().chest_menu().is_some());

    server.click_chest(ana, 13);
    server.tick();
    server.click_chest(ana, 13);
    server.tick();
    server.click_chest(ana, 0);
    server.tick();
    assert_eq!(server.messages(ana), ["bought:1", "bought:2", "bonus:12"]);
    assert!(server.chest_item(ana, 13).is_some());
    assert_eq!(
        server
            .player(ana)
            .unwrap()
            .inventory()
            .count_item(server.level().item("diamond", 1).unwrap().network_id),
        2
    );

    assert!(server.run(ana, "/shut-shop").is_empty());
    server.tick();
    assert!(server.player(ana).unwrap().chest_menu().is_none());

    server.ticks(60);
    assert!(server.run(ana, "/big-shop").is_empty());
    let (title, items) = server.player(ana).unwrap().chest_menu().unwrap();
    assert_eq!(title, "Big");
    assert_eq!(items.len(), 54);
    server.ticks(10);
    server.click_chest(ana, 50);
    server.tick();
    assert_eq!(server.messages(ana), ["big_ok"]);

    assert!(server.run(ana, "/form-menu").is_empty());
    server.tick();
    assert!(server.player(ana).unwrap().chest_menu().is_none());
    assert_eq!(server.form(ana).unwrap()["title"], "Form");
    assert!(server.press_button(ana, "Ok"));
    assert_eq!(server.messages(ana), ["form_ok"]);

    server.ticks(60);
    for kind in ["rows", "slot", "big_slot", "title", "item", "zero", "many"] {
        assert!(server.run(ben, &format!("/bad-chests {kind}")).is_empty());
        assert!(server.player(ben).unwrap().chest_menu().is_none(), "{kind}");
    }

    let wire_bad = handmade(
        r#"(data (i32.const 64) "\00\55\01\01\02hi\04\00")
        (func (export "xo1:event:join") (call $send (i32.const 64) (i32.const 9)))"#,
    );
    let mut wired = server_from_plugins([plugin("wire_bad", &wire_bad)]);
    let cleo = wired.join("Cleo");
    wired.tick();
    assert!(wired.player(cleo).unwrap().chest_menu().is_none());

    server.messages(ben);
    server.say(ben, "judge_chest");
    assert_eq!(server.messages(ben), ["chest_later"]);
    assert!(server.player(ben).unwrap().chest_menu().is_none());
    server.tick();
    assert_eq!(
        server.player(ben).unwrap().chest_menu().unwrap().0,
        "Deferred"
    );
    server.ticks(60);
    server.say(ben, "judge_close");
    assert_eq!(server.messages(ben), ["close_later"]);
    assert!(server.player(ben).unwrap().chest_menu().is_some());
    server.tick();
    assert!(server.player(ben).unwrap().chest_menu().is_none());
}

#[test]
fn a_plugin_answers_and_closes_only_the_chests_it_opened() {
    change_chest_folder(vec![plugin("shop", shop_plugin())]);
    let modules = Plugins::default().add_to(Modules::default().with(|| ChestFolder));
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.tick();

    assert!(server.run(ana, "/shop").is_empty());
    server.ticks(10);

    assert!(server.reload_options().is_ok());
    server.click_chest(ana, 13);
    server.tick();
    assert_eq!(server.run(ana, "/shop-stats"), ["1"]);

    let mut replaced = shop_plugin().to_vec();
    replaced.extend_from_slice(&[0, 3, 2, b'v', b'2']);
    change_chest_folder(vec![plugin("shop", &replaced)]);
    assert!(server.reload_options().is_ok());
    server.tick();

    server.messages(ana);
    server.click_chest(ana, 13);
    server.tick();
    assert!(server.messages(ana).is_empty());
    assert_eq!(server.run(ana, "/shop-stats"), ["0"]);

    assert!(server.run(ana, "/shop").is_empty());
    server.ticks(10);
    server.click_chest(ana, 13);
    server.tick();
    assert_eq!(server.messages(ana), ["bought:1"]);
    assert_eq!(server.run(ana, "/shop-stats"), ["1"]);
    drop(server);
    close_only_own_chests();
}

fn close_only_own_chests() {
    let both = || vec![plugin("other", other_shop()), plugin("shop", shop_plugin())];
    change_chest_folder(both());
    let modules = Plugins::default().add_to(Modules::default().with(|| ChestFolder));
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.tick();
    let title = |server: &TestServer| {
        let menu = server.player(ana).unwrap().chest_menu();
        menu.map(|(title, _)| title.to_owned())
    };

    assert!(server.run(ana, "/shop").is_empty());
    server.ticks(10);
    assert!(server.run(ana, "/other-chest").is_empty());
    server.ticks(60);
    assert!(server.run(ana, "/shut-shop").is_empty());
    server.ticks(2);
    assert_eq!(title(&server).as_deref(), Some("Other"));

    change_chest_folder(vec![plugin("other", other_shop())]);
    assert!(server.reload_options().is_ok());
    server.tick();
    assert_eq!(title(&server).as_deref(), Some("Other"));

    change_chest_folder(both());
    assert!(server.reload_options().is_ok());
    server.ticks(60);
    assert!(server.run(ana, "/shop").is_empty());
    server.ticks(10);
    assert_eq!(title(&server).as_deref(), Some("Shop"));
    change_chest_folder(vec![plugin("other", other_shop())]);
    assert!(server.reload_options().is_ok());
    server.tick();
    assert_eq!(title(&server), None);
}

const WORLD_PLUGIN: &str = r#"use meow::*;

#[command("Writes a sign")]
fn sign_at(x: i32, y: i32, z: i32, text: String) {
    write_sign([x, y, z], text.replace('|', "\n"));
}

#[command("Puts an emerald in a chest")]
fn chest_put(x: i32, y: i32, z: i32, slot: u8, count: u16) {
    if count == 0 {
        set_chest_item([x, y, z], slot, None);
    } else {
        set_chest_item([x, y, z], slot, Item::new("emerald").count(count));
    }
}

#[command("Plays a sound in the world")]
fn sound_at(name: String, x: f32, y: f32, z: f32) {
    play_sound(name, [x, y, z]);
}

#[command("Protects a player")]
fn shield_player(player: Player, ticks: u32) {
    player.protect(ticks);
}

#[command("Sends a player to a world")]
fn move_world(player: Player, world: String) {
    player.send_to_world(world);
}

#[command("Keeps a zone loaded")]
fn keep_zone(x: i32, z: i32) {
    keep_loaded([x, 64, z], [x, 64, z]);
}

#[command("Checks whether a position is loaded")]
fn loaded_at(x: i32, y: i32, z: i32) -> String {
    is_loaded([x, y, z]).to_string()
}

#[command("Tries bad world calls")]
fn bad_world(player: Player) {
    write_sign([0, 64, 0], "a".repeat(300));
    write_sign([40_000_000, 64, 0], "far");
    set_chest_item([0, 64, 0], 54, "emerald");
    set_chest_item([0, 64, 0], 0, "unicorn");
    set_chest_item([0, 64, 0], 0, Item::new("emerald").count(0));
    set_chest_item([0, 64, 0], 0, Item::new("emerald").count(65));
    set_chest_item([40_000_000, 64, 0], 0, "emerald");
    play_sound("bad sound", [0.0, 64.0, 0.0]);
    play_sound("random.orb", [f32::NAN, 64.0, 0.0]);
    play_sound("random.orb", [0.0, 5000.0, 0.0]);
    player.send_to_world("");
    player.send_to_world("missing");
    player.send_to_world("a".repeat(200));
    keep_loaded([0, 400, 0], [0, 400, 0]);
    keep_loaded([0, -100, 0], [0, -100, 0]);
    keep_loaded([0, 64, 0], [100, 164, 100]);
    keep_loaded([40_000_000, 64, 0], [40_000_000, 64, 0]);
}

#[command("Keeps 18 separate zones")]
fn flood_zones() {
    for index in 0..18_i32 {
        let x = 2000 + index * 32;
        keep_loaded([x, 64, 2000], [x, 64, 2000]);
    }
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "judge_world" {
        write_sign([4, 64, 0], "Judged");
        set_chest_item([5, 64, 0], 0, "diamond");
        play_sound("random.orb", [0.5, 64.0, 0.5]);
        player.protect(40);
        keep_loaded([960, 64, 960], [960, 64, 960]);
        return deny(format!("loaded:{}", is_loaded([0, 63, 0])));
    }
    allow()
}
"#;

const SHARED_KEEPER: &str = r#"use meow::*;

#[event]
fn start() {
    keep_loaded([400, 64, 400], [400, 64, 400]);
}
"#;

const EXTRA_KEEPER: &str = r#"use meow::*;

#[event]
fn start() {
    keep_loaded([400, 64, 400], [400, 64, 400]);
    keep_loaded([800, 64, 800], [800, 64, 800]);
}

#[command("Checks loaded state")]
fn check_loaded(x: i32, z: i32) -> String {
    is_loaded([x, 64, z]).to_string()
}
"#;

fn world_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("world_plugin", WORLD_PLUGIN), "world_plugin"))
}

fn shared_keeper() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("shared_keeper", SHARED_KEEPER), "shared_keeper"))
}

fn extra_keeper() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("extra_keeper", EXTRA_KEEPER), "extra_keeper"))
}

static KEEP_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_keep_folder(plugins: Vec<Plugin>) {
    *KEEP_FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct KeepFolder;

impl Module for KeepFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = KEEP_FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn sign_chest_sound_protect_world_and_keep_loaded_work_with_limits() {
    let mut server = server(GameMode::Survival, [plugin("world", world_plugin())]);
    server.add_world("arena", GameMode::Survival).unwrap();
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.console("fill 4 64 0 4 64 0 standing_sign");
    server.console("fill 5 64 0 5 64 0 chest");
    server.tick();
    server.packets(ana);
    server.packets(ben);

    assert!(server.run(ana, "/sign-at 4 64 0 Red|Go").is_empty());
    assert_eq!(
        server.level().sign_text([4, 64, 0]),
        Some("Red\nGo".to_owned())
    );
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| {
        matches!(packet, GamePacket::BlockActorData(BlockActorData { position, .. }) if *position == [4, 64, 0])
    }));

    assert!(server.run(ana, "/chest-put 5 64 0 0 3").is_empty());
    let items = server.level().chest_items([5, 64, 0]).unwrap();
    let stack = items[0].as_ref().unwrap();
    assert_eq!(server.level().item_name(stack), Some("minecraft:emerald"));
    assert_eq!(stack.count, 3);
    assert!(server.run(ana, "/chest-put 5 64 0 0 0").is_empty());
    assert!(server.level().chest_items([5, 64, 0]).unwrap()[0].is_none());

    server.packets(ana);
    server.packets(ben);
    assert!(
        server
            .run(ana, "/sound-at random.orb 0.5 64.0 0.5")
            .is_empty()
    );
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::PlaySound(PlaySound { name, position, .. })
            if name == "random.orb" && *position == [0.5, 64.0, 0.5]
    )));
    assert!(server.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::PlaySound(PlaySound { name, .. }) if name == "random.orb"
    )));

    assert!(server.run(ana, "/shield-player 40").is_empty());
    server.attack(ben, ana);
    server.tick();
    assert_eq!(server.player(ana).unwrap().health(), 20.0);
    server.ticks(45);
    server.attack(ben, ana);
    server.tick();
    assert!(server.player(ana).unwrap().health() < 20.0);

    server.ticks(60);
    assert_eq!(server.run(ana, "/loaded-at 400 64 400"), ["false"]);
    assert!(server.run(ana, "/keep-zone 400 400").is_empty());
    server.tick();
    assert_eq!(server.run(ana, "/loaded-at 400 64 400"), ["true"]);
    server.ticks(u32::try_from(UNLOAD_INTERVAL_TICKS).unwrap() + 5);
    assert_eq!(server.run(ana, "/loaded-at 400 64 400"), ["true"]);

    server.packets(ana);
    server.packets(ben);
    assert!(server.run(ana, "/bad-world").is_empty());
    server.tick();
    assert_eq!(
        server.level().sign_text([4, 64, 0]),
        Some("Red\nGo".to_owned())
    );
    assert!(server.level().chest_items([5, 64, 0]).unwrap()[0].is_none());
    assert!(server.packets(ana).is_empty());
    assert_eq!(server.run(ana, "/loaded-at 0 400 0"), ["true"]);
    assert_eq!(server.run(ana, "/loaded-at 50 64 50"), ["false"]);

    server.messages(ben);
    server.packets(ben);
    server.say(ben, "judge_world");
    assert_eq!(server.messages(ben), ["loaded:false"]);
    assert_eq!(
        server.level().sign_text([4, 64, 0]),
        Some("Red\nGo".to_owned())
    );
    assert!(server.level().chest_items([5, 64, 0]).unwrap()[0].is_none());
    assert_eq!(server.run(ana, "/loaded-at 960 64 960"), ["false"]);
    server.tick();
    assert_eq!(
        server.level().sign_text([4, 64, 0]),
        Some("Judged".to_owned())
    );
    assert_eq!(
        server.level().item_name(
            server.level().chest_items([5, 64, 0]).unwrap()[0]
                .as_ref()
                .unwrap()
        ),
        Some("minecraft:diamond")
    );
    assert_eq!(server.run(ana, "/loaded-at 960 64 960"), ["true"]);
    assert!(server.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::PlaySound(PlaySound { name, .. }) if name == "random.orb"
    )));
    let ben_health = server.player(ben).unwrap().health();
    server.attack(ana, ben);
    server.tick();
    assert_eq!(server.player(ben).unwrap().health(), ben_health);

    assert!(server.run(ben, "/move-world arena").is_empty());
    server.ticks(5);
    assert_eq!(server.whereabouts(ben), Some("arena"));

    server.ticks(60);
    assert!(server.run(ana, "/flood-zones").is_empty());
    server.tick();
    assert_eq!(server.run(ana, "/loaded-at 2416 64 2000"), ["true"]);
    assert_eq!(server.run(ana, "/loaded-at 2448 64 2000"), ["false"]);
    assert_eq!(server.run(ana, "/loaded-at 2512 64 2000"), ["false"]);
}

#[test]
fn reload_releases_only_the_removed_plugins_kept_zones() {
    change_keep_folder(vec![
        plugin("shared", shared_keeper()),
        plugin("extra", extra_keeper()),
    ]);
    let modules = Plugins::default().add_to(Modules::default().with(|| KeepFolder));
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    server.tick();
    let ana = server.join("Ana");
    assert_eq!(server.run(ana, "/check-loaded 400 400"), ["true"]);
    assert_eq!(server.run(ana, "/check-loaded 800 800"), ["true"]);

    change_keep_folder(vec![plugin("shared", shared_keeper())]);
    assert!(server.reload_options().is_ok());
    server.ticks(u32::try_from(UNLOAD_INTERVAL_TICKS).unwrap() + 5);
    assert!(server.level().world().is_loaded([400 >> 4, 400 >> 4]));
    assert!(!server.level().world().is_loaded([800 >> 4, 800 >> 4]));
}

const WORLDS_PLUGIN: &str = r#"use meow::*;

#[derive(Default)]
struct MatchLog {
    told: Vec<String>,
    failed: Vec<String>,
}

#[event]
fn told(world: String, message: String, log: &mut MatchLog) {
    log.told.push(format!("{world}:{message}"));
}

#[event]
fn copy_failed(world: String, reason: String, log: &mut MatchLog) {
    log.failed.push(format!("{world}:{reason}"));
}

#[event]
fn join(player: Player, log: &mut MatchLog) {
    if is_copy() {
        player.message(format!(
            "copy_join:{}:{}",
            is_copy(),
            log.told.join(",")
        ));
    }
}

#[command("Checks whether this world is a copy")]
fn check_copy() -> String {
    format!("{}:{}", world_name(), is_copy())
}

#[command("Opens a copy, tells it, and sends the player")]
fn start_copy(player: Player, template: String) -> String {
    let Some(copy) = open_copy(template) else {
        return "none".to_owned();
    };
    tell_world(&copy, "kit:archer");
    player.send_to_world(&copy);
    copy
}

#[command("Opens a copy without sending players")]
fn ask_copy(template: String) -> String {
    open_copy(template).unwrap_or_else(|| "none".to_owned())
}

#[command("Closes a copy")]
fn end_copy(name: String) {
    close_copy(name);
}

#[command("Tells another world")]
fn send_word(world: String, text: String) {
    tell_world(world, text);
}

#[command("Floods copies and messages")]
fn flood_worlds() -> String {
    let mut opened = 0;
    for _ in 0..10 {
        if open_copy("arena").is_some() {
            opened += 1;
        }
    }
    for i in 0..70 {
        tell_world("world", format!("m{i}"));
    }
    tell_world("world", "x".repeat(4_097));
    tell_world("", "bad");
    opened.to_string()
}

#[command("Reports told and failed messages")]
fn world_log(log: &mut MatchLog) -> String {
    format!("told={};failed={}", log.told.join(","), log.failed.join(","))
}

#[event]
fn chat(message: String) -> Answer {
    if message == "judge_worlds" {
        let asked = open_copy("arena").is_some();
        let copy = is_copy();
        tell_world("world", "from_judge");
        return deny(format!("judge:{asked}:{copy}"));
    }
    allow()
}
"#;

const WORLDS_BYSTANDER: &str = r#"use meow::*;

#[derive(Default)]
struct Bystander {
    told: Vec<String>,
    failed: Vec<String>,
}

#[event]
fn told(world: String, message: String, state: &mut Bystander) {
    state.told.push(format!("{world}:{message}"));
}

#[event]
fn copy_failed(world: String, reason: String, state: &mut Bystander) {
    state.failed.push(format!("{world}:{reason}"));
}

#[command("Reports bystander log")]
fn bystander_log(state: &mut Bystander) -> String {
    format!(
        "told={};failed={}",
        state.told.join(","),
        state.failed.join(",")
    )
}
"#;

fn worlds_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("worlds_plugin", WORLDS_PLUGIN), "worlds_plugin"))
}

fn worlds_bystander() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| {
        build(
            &written("worlds_bystander", WORLDS_BYSTANDER),
            "worlds_bystander",
        )
    })
}

#[test]
fn copies_and_tell_world_isolate_plugins_enforce_limits_and_deliver_before_join() {
    let plugins = Plugins::from_iter([
        plugin("worlds", worlds_plugin()),
        plugin("bystander", worlds_bystander()),
    ]);
    let default_modules = plugins.clone().add_to(Modules::default());
    let mut server =
        TestServer::with_modules(GameMode::Survival, &complete(default_modules, |_| true)).unwrap();
    server
        .add_template(
            "arena",
            GameMode::Survival,
            plugins.clone().add_to(Modules::default()),
        )
        .unwrap();
    server
        .add_world_with("hub", GameMode::Survival, |level| {
            plugins.clone().add_to(Modules::default()).install_in(level)
        })
        .unwrap();
    server.add_world("plain", GameMode::Survival).unwrap();
    server.start();

    let ana = server.join("Ana");
    server.tick();
    server.messages(ana);

    assert_eq!(server.run(ana, "/check-copy"), ["world:false"]);

    let reply = server.run(ana, "/start-copy arena");
    assert_eq!(reply, ["arena#1"]);
    server.ticks(5);
    assert_eq!(server.whereabouts(ana), Some("arena#1"));
    assert_eq!(server.run(ana, "/check-copy"), ["arena#1:true"]);
    assert!(
        server
            .messages(ana)
            .contains(&"copy_join:true:world:kit:archer".to_owned())
    );
    assert_eq!(server.run(ana, "/bystander-log"), ["told=;failed="]);

    server.ticks(60);
    assert!(server.run(ana, "/send-word world won:Ana").is_empty());
    assert!(server.run(ana, "/end-copy world").is_empty());
    assert!(server.run(ana, "/end-copy arena").is_empty());
    server.ticks(2);
    assert!(server.world("arena#1").is_some());
    assert!(server.run(ana, "/end-copy arena#1").is_empty());
    server.ticks(5);
    assert_eq!(server.whereabouts(ana), Some("world"));
    assert!(server.world("arena#1").is_none());

    assert_eq!(
        server.run(ana, "/world-log"),
        ["told=arena#1:won:Ana;failed="]
    );
    assert_eq!(server.run(ana, "/bystander-log"), ["told=;failed="]);

    server.ticks(60);
    server.console("world tp hub Ana");
    server.ticks(5);
    assert_eq!(server.whereabouts(ana), Some("hub"));
    assert_eq!(server.run(ana, "/check-copy"), ["hub:false"]);
    assert_eq!(server.run(ana, "/ask-copy plain"), ["plain#2"]);
    server.ticks(5);
    let hub_log = server.run(ana, "/world-log");
    assert!(hub_log[0].contains("failed=plain#2:"), "{hub_log:?}");
    assert_eq!(server.run(ana, "/bystander-log"), ["told=;failed="]);

    server.ticks(60);
    server.console("world tp world Ana");
    server.ticks(5);
    assert_eq!(server.run(ana, "/ask-copy bad!"), ["none"]);
    assert_eq!(server.run(ana, "/flood-worlds"), ["8"]);
    server.tick();
    let default_log = server.run(ana, "/world-log");
    assert!(default_log[0].contains("world:m63"), "{default_log:?}");
    assert!(!default_log[0].contains("world:m64"), "{default_log:?}");
    assert!(!default_log[0].contains("xxxx"), "{default_log:?}");

    server.ticks(60);
    server.messages(ana);
    server.say(ana, "judge_worlds");
    assert_eq!(server.messages(ana), ["judge:false:false"]);
    server.tick();
    assert!(server.run(ana, "/world-log")[0].contains("world:from_judge"));
}

const SCENES_A: &str = r#"use meow::*;

#[derive(Default)]
struct SceneLog(Vec<String>);

#[event]
fn scene_ended(player: Player, log: &mut SceneLog) {
    log.0.push(player.name());
    player.message("a_scene_ended");
}

#[command("Plays a timed scene")]
fn play_tour(player: Player) {
    let scene = Scene::new()
        .fade(Fade::black().times(4, 4, 4))
        .cut(View::at([10.0, 80.0, 10.0]).looking_at([0.5, 64.0, 0.5]))
        .wait(2)
        .glide(View::at([-10.0, 75.0, 10.0]).turned(20.0, -45.0), 4)
        .travel(
            [
                View::at([0.0, 72.0, 10.0]).looking_at([0.0, 64.0, 0.0]),
                View::at([10.0, 72.0, 0.0]).looking_at([0.0, 64.0, 0.0]),
            ],
            4,
        );
    player.play_scene(scene);
}

#[command("Plays a staying scene")]
fn play_stay(player: Player, unlocked: bool) {
    let mut scene = Scene::new()
        .cut(View::at([4.5, 70.0, 4.5]).turned(45.0, 0.0))
        .stay();
    if unlocked {
        scene = scene.unlocked();
    }
    player.play_scene(scene);
}

#[command("Follows and watches a target")]
fn play_track(player: Player, target: Player, watch: bool) {
    let scene = if watch {
        Scene::new().watch(target).wait(20)
    } else {
        Scene::new().follow(target, [0.0, 2.0, -4.0]).wait(20)
    };
    player.play_scene(scene);
}

#[command("Releases camera")]
fn free_cam(player: Player) {
    player.release_camera();
}

#[command("Tries bad scenes")]
fn bad_scenes(player: Player) {
    player.play_scene(Scene::new());
    player.play_scene(Scene::new().cut(View::at([f32::NAN, 64.0, 0.0])));
    player.play_scene(Scene::new().cut(View::at([0.0, 5000.0, 0.0])));
    player.play_scene(Scene::new().cut(View::at([0.0, 70.0, 0.0]).looking_at([f32::INFINITY, 64.0, 0.0])));
    player.play_scene(Scene::new().cut(View::at([0.0, 70.0, 0.0]).turned(95.0, 0.0)));
    player.play_scene(Scene::new().cut(View::at([0.0, 70.0, 0.0]).turned(0.0, f32::NAN)));
    player.play_scene(Scene::new().glide(View::at([0.0, 70.0, 0.0]), 12_001));
    player.play_scene(Scene::new().travel([View::at([0.0, 70.0, 0.0])], 10));
    let many_views: Vec<View> = (0..65).map(|i| View::at([i as f32, 70.0, 0.0])).collect();
    player.play_scene(Scene::new().travel(many_views, 20));
    player.play_scene(Scene::new().follow(player, [f32::NAN, 0.0, 0.0]));
    player.play_scene(Scene::new().fade(Fade::black().times(300, 0, 0)));
    player.play_scene(Scene::new().wait(12_001));
    let mut big = Scene::new();
    for _ in 0..257 {
        big = big.wait(1);
    }
    player.play_scene(big);
}

#[command("Reports ended scenes")]
fn scene_log(log: &mut SceneLog) -> String {
    log.0.join(",")
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "judge_scene_play" {
        player.play_scene(Scene::new().cut(View::at([3.0, 72.0, 3.0])).stay());
        return deny("scene_later");
    }
    if message == "judge_scene_free" {
        player.release_camera();
        return deny("free_later");
    }
    allow()
}
"#;

const SCENES_B: &str = r#"use meow::*;

#[derive(Default)]
struct SceneB(Vec<String>);

#[event]
fn scene_ended(player: Player, log: &mut SceneB) {
    log.0.push(player.name());
}

#[command("Plays a staying scene from B")]
fn b_stay(player: Player) {
    player.play_scene(Scene::new().cut(View::at([8.0, 72.0, 8.0])).stay());
}

#[command("Tries releasing camera from B")]
fn b_free(player: Player) {
    player.release_camera();
}

#[command("Reports B ended scenes")]
fn b_scene_log(log: &mut SceneB) -> String {
    log.0.join(",")
}
"#;

fn scenes_a() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("scenes_a", SCENES_A), "scenes_a"))
}

fn scenes_b() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("scenes_b", SCENES_B), "scenes_b"))
}

static SCENE_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_scene_folder(plugins: Vec<Plugin>) {
    *SCENE_FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct SceneFolder;

impl Module for SceneFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = SCENE_FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn scenes_play_glide_travel_follow_watch_isolate_and_release_on_reload() {
    let mut server = server(
        GameMode::Survival,
        [
            plugin("scenes_a", scenes_a()),
            plugin("scenes_b", scenes_b()),
        ],
    );
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.ticks(10);
    server.packets(ana);
    server.packets(ben);

    assert!(server.run(ana, "/play-tour").is_empty());
    server.tick();
    let packets = server.packets(ana);
    let instructions: Vec<CameraInstruction> = packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::CameraInstruction(instruction) => Some((**instruction).clone()),
            _ => None,
        })
        .collect();
    assert!(instructions.iter().any(|ins| ins.fade.is_some()));
    assert!(instructions.iter().any(|ins| ins.set.is_some()));
    assert!(packets.contains(&GamePacket::InputLocks(
        INPUT_LOCK_CAMERA | INPUT_LOCK_MOVEMENT
    )));

    server.ticks(2);
    let glide_packets = server.packets(ana);
    assert!(glide_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins)
            if ins.set.is_some_and(|set| set.ease == Some((Easing::InOutSine, 0.2)))
    )));

    server.ticks(8);
    let end_packets = server.packets(ana);
    assert!(end_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.clear == Some(true)
    )));
    assert!(end_packets.contains(&GamePacket::InputLocks(0)));
    assert_eq!(server.run(ana, "/scene-log"), ["Ana"]);
    assert_eq!(server.run(ana, "/b-scene-log"), [""]);

    server.ticks(60);
    server.packets(ana);
    assert!(server.run(ana, "/play-stay true").is_empty());
    server.tick();
    let stay_packets = server.packets(ana);
    assert!(stay_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.set.is_some()
    )));
    assert!(!stay_packets.contains(&GamePacket::InputLocks(
        INPUT_LOCK_CAMERA | INPUT_LOCK_MOVEMENT
    )));
    assert!(server.run(ana, "/b-free").is_empty());
    assert!(server.packets(ana).is_empty());
    assert!(server.run(ana, "/free-cam").is_empty());
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.clear == Some(true)
    )));
    assert_eq!(server.run(ana, "/scene-log"), ["Ana"]);

    server.ticks(60);
    assert!(server.run(ana, "/play-track Ben false").is_empty());
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.set.is_some()
    )));
    server.walk_to(ben, [5.5, 64.0, 5.5]);
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.set.is_some()
    )));
    server.console("kill Ben");
    server.ticks(2);
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.clear == Some(true)
    )));
    assert_eq!(server.run(ana, "/scene-log"), ["Ana,Ana"]);
    server.respawn(ben);
    server.tick();

    server.ticks(60);
    server.packets(ana);
    assert!(server.run(ana, "/bad-scenes").is_empty());
    server.tick();
    assert!(server.packets(ana).is_empty());

    let wire_bad = handmade(
        r#"(data (i32.const 64) "\00\5f\01\00\01")
        (func (export "xo1:event:join") (call $send (i32.const 64) (i32.const 5)))"#,
    );
    let mut wired = server_from_plugins([plugin("wire_scene", &wire_bad)]);
    let cleo = wired.join("Cleo");
    wired.tick();
    assert!(
        !wired
            .packets(cleo)
            .iter()
            .any(|packet| matches!(packet, GamePacket::CameraInstruction(_)))
    );

    server.messages(ana);
    server.packets(ana);
    server.say(ana, "judge_scene_play");
    assert_eq!(server.messages(ana), ["scene_later"]);
    assert!(server.packets(ana).is_empty());
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.set.is_some()
    )));
    server.ticks(60);
    server.packets(ana);
    server.say(ana, "judge_scene_free");
    assert_eq!(server.messages(ana), ["free_later"]);
    assert!(server.packets(ana).is_empty());
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.clear == Some(true)
    )));

    change_scene_folder(vec![
        plugin("scenes_a", scenes_a()),
        plugin("scenes_b", scenes_b()),
    ]);
    let modules = Plugins::default().add_to(Modules::default().with(|| SceneFolder));
    let mut reloaded = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    reloaded.start();
    let ana = reloaded.join("Ana");
    let ben = reloaded.join("Ben");
    reloaded.tick();
    assert!(reloaded.run(ana, "/play-stay false").is_empty());
    assert!(reloaded.run(ben, "/b-stay").is_empty());
    reloaded.tick();
    assert!(reloaded.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.set.is_some()
    )));
    assert!(reloaded.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.set.is_some()
    )));

    let is_released = |server: &mut TestServer, id| {
        server.packets(id).iter().any(|packet| {
            matches!(
                packet,
                GamePacket::CameraInstruction(ins) if ins.clear == Some(true)
            )
        })
    };
    let both = reloaded.join("Both");
    reloaded.run(both, "/play-stay false");
    reloaded.run(both, "/b-stay");
    reloaded.run(both, "/free-cam");
    reloaded.tick();
    assert!(!is_released(&mut reloaded, both));

    change_scene_folder(vec![plugin("scenes_b", scenes_b())]);
    assert!(reloaded.reload_options().is_ok());
    reloaded.tick();
    assert!(reloaded.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.clear == Some(true)
    )));
    reloaded.ticks(60);
    assert!(!reloaded.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.clear == Some(true)
    )));
    assert!(!is_released(&mut reloaded, both));
    reloaded.run(both, "/b-free");
    assert!(is_released(&mut reloaded, both));
    assert!(reloaded.run(ben, "/b-free").is_empty());
    assert!(reloaded.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.clear == Some(true)
    )));
}

const REPLAY_A: &str = r#"use meow::*;

#[derive(Default)]
struct Reel {
    recording: Option<Recording>,
    replays: Vec<Replay>,
    playbacks: Vec<Playback>,
}

#[command("Starts recording")]
fn rec_start(reel: &mut Reel, ticks: u32) -> String {
    match Recording::start([-5, 63, -5], [5, 70, 5], ticks) {
        Some(recording) => {
            reel.recording = Some(recording);
            "ok".to_owned()
        }
        None => "none".to_owned(),
    }
}

#[command("Stops recording")]
fn rec_stop(reel: &mut Reel) -> String {
    let Some(recording) = reel.recording.take() else {
        return "none".to_owned();
    };
    match recording.stop() {
        Some(replay) => {
            reel.replays.push(replay);
            "ok".to_owned()
        }
        None => "none".to_owned(),
    }
}

#[command("Plays latest replay")]
fn rec_play(reel: &mut Reel) -> String {
    let Some(&replay) = reel.replays.last() else {
        return "none".to_owned();
    };
    match replay.play() {
        Some(playback) => {
            reel.playbacks.push(playback);
            "ok".to_owned()
        }
        None => "none".to_owned(),
    }
}

#[command("Controls latest playback")]
fn rec_ctrl(reel: &mut Reel, action: String, value: f32) -> String {
    let Some(&playback) = reel.playbacks.last() else {
        return "none".to_owned();
    };
    match action.as_str() {
        "tick" => playback.tick().map_or_else(|| "none".to_owned(), |t| t.to_string()),
        "speed" => {
            playback.set_speed(value);
            "ok".to_owned()
        }
        "jump" => {
            playback.jump(value as u32);
            "ok".to_owned()
        }
        "stop" => {
            playback.stop();
            "ok".to_owned()
        }
        "forget" => {
            if let Some(replay) = reel.replays.pop() {
                replay.forget();
            }
            "ok".to_owned()
        }
        _ => "bad".to_owned(),
    }
}

#[command("Tests replay limits and bad inputs")]
fn rec_limits() -> String {
    let bad_start = [
        Recording::start([-5, 63, -5], [5, 70, 5], 0),
        Recording::start([-5, 63, -5], [5, 70, 5], 80_000),
        Recording::start([40_000_000, 63, 0], [40_000_005, 70, 5], 20),
        Recording::start([5000, 63, 5000], [5005, 70, 5005], 20),
    ];
    let bad_count = bad_start.into_iter().flatten().count();
    let mut recs = Vec::new();
    for _ in 0..5 {
        if let Some(rec) = Recording::start([-5, 63, -5], [5, 70, 5], 20) {
            recs.push(rec);
        }
    }
    let mut replays = Vec::new();
    for rec in recs.iter().copied() {
        if let Some(rep) = rec.stop() {
            replays.push(rep);
        }
    }
    let fifth_rep = Recording::start([-5, 63, -5], [5, 70, 5], 20)
        .and_then(|rec| rec.stop())
        .is_some();
    let mut plays = Vec::new();
    for _ in 0..5 {
        if let Some(play) = replays[0].play() {
            plays.push(play);
        }
    }
    let (replays_made, plays_made) = (replays.len(), plays.len());
    plays[0].set_speed(f32::NAN);
    plays[0].set_speed(-1.0);
    plays[0].set_speed(50.0);
    let can_replay_after_forget = {
        let doomed = replays.pop().unwrap();
        doomed.forget();
        doomed.play().is_some()
    };
    for play in plays {
        play.stop();
    }
    for rep in replays {
        rep.forget();
    }
    format!(
        "{bad_count}:{}:{}:{}:{fifth_rep}:{can_replay_after_forget}",
        recs.len(),
        replays_made,
        plays_made
    )
}

#[event]
fn chat(message: String, reel: &mut Reel) -> Answer {
    if message == "judge_replay" {
        let started = Recording::start([-5, 63, -5], [5, 70, 5], 20).is_some();
        let stopped = reel.recording.is_some_and(|r| r.stop().is_some());
        let played = reel.replays.first().is_some_and(|r| r.play().is_some());
        let ticked = reel.playbacks.last().is_some_and(|p| p.tick().is_some());
        if let Some(&p) = reel.playbacks.last() {
            p.stop();
        }
        return deny(format!("judge:{started}:{stopped}:{played}:{ticked}"));
    }
    allow()
}
"#;

const REPLAY_B: &str = r#"use meow::*;

#[derive(Default)]
struct ReelB {
    recording: Option<Recording>,
    playback: Option<Playback>,
}

#[command("Records for B")]
fn b_record(state: &mut ReelB) {
    state.recording = Recording::start([-12, 63, -12], [-8, 68, -8], 40);
}

#[command("Starts B replay")]
fn b_replay(state: &mut ReelB) -> String {
    let replay = state.recording.take().and_then(Recording::stop);
    state.playback = replay.and_then(Replay::play);
    state.playback.is_some().to_string()
}

#[command("Checks B playback tick")]
fn b_tick(state: &mut ReelB) -> String {
    state
        .playback
        .and_then(Playback::tick)
        .map_or_else(|| "none".to_owned(), |t| t.to_string())
}
"#;

fn replay_a() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("replay_a", REPLAY_A), "replay_a"))
}

fn replay_b() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("replay_b", REPLAY_B), "replay_b"))
}

static REPLAY_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_replay_folder(plugins: Vec<Plugin>) {
    *REPLAY_FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct ReplayFolder;

impl Module for ReplayFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = REPLAY_FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn replays_record_play_isolate_enforce_limits_and_clean_up_on_reload() {
    let mut server = server(
        GameMode::Creative,
        [
            plugin("replay_a", replay_a()),
            plugin("replay_b", replay_b()),
        ],
    );
    let ana = server.join("Ana");
    server.tick();

    assert_eq!(server.run(ana, "/rec-start 40"), ["ok"]);
    server.walk_to(ana, [2.5, 64.0, 2.5]);
    server.tick();
    assert!(server.hold(ana, "gold_block", 1));
    server.click_block(ana, [2, 63, 1]);
    server.ticks(4);
    assert_eq!(server.block_at([2, 64, 1]), Some("minecraft:gold_block"));
    assert_eq!(server.run(ana, "/rec-stop"), ["ok"]);

    server.console("fill 2 64 1 2 64 1 air");
    server.tick();
    assert_eq!(server.block_at([2, 64, 1]), Some("minecraft:air"));

    server.packets(ana);
    assert_eq!(server.run(ana, "/rec-play"), ["ok"]);
    assert_eq!(server.run(ana, "/rec-ctrl tick 0"), ["0"]);
    server.ticks(2);
    assert_eq!(server.run(ana, "/rec-ctrl tick 0"), ["1"]);
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::AddPlayer(added) if added.runtime_id >= FIRST_DISPLAY_ID && added.name == "Ana"
    )));

    assert_eq!(server.run(ana, "/rec-ctrl speed 2.0"), ["ok"]);
    server.tick();
    assert_eq!(server.run(ana, "/rec-ctrl tick 0"), ["3"]);
    assert_eq!(server.run(ana, "/rec-ctrl jump 1"), ["ok"]);
    assert_eq!(server.run(ana, "/rec-ctrl tick 0"), ["1"]);
    server.tick();
    assert_eq!(server.block_at([2, 64, 1]), Some("minecraft:gold_block"));

    assert_eq!(server.run(ana, "/rec-ctrl stop 0"), ["ok"]);
    assert_eq!(server.run(ana, "/rec-ctrl tick 0"), ["none"]);
    assert_eq!(server.block_at([2, 64, 1]), Some("minecraft:air"));

    server.ticks(60);
    assert_eq!(server.run(ana, "/rec-play"), ["ok"]);
    server.messages(ana);
    server.say(ana, "judge_replay");
    assert_eq!(server.messages(ana), ["judge:false:false:false:false"]);
    assert_ne!(server.run(ana, "/rec-ctrl tick 0"), ["none"]);
    server.tick();
    assert_eq!(server.run(ana, "/rec-ctrl tick 0"), ["none"]);
    assert_eq!(server.run(ana, "/rec-ctrl forget 0"), ["ok"]);
    assert_eq!(server.run(ana, "/rec-play"), ["none"]);

    server.ticks(60);
    assert_eq!(server.run(ana, "/rec-limits"), ["0:4:4:4:false:false"]);

    let meddler = handmade(
        r#"(data (i32.const 64) "\01\17\01")
        (data (i32.const 96) "\01\18\01")
        (data (i32.const 128) "\00\64\01")
        (data (i32.const 160) "\01\19\01")
        (func (export "xo1:event:join")
            (call $send (i32.const 64) (i32.const 3))
            (call $send (i32.const 96) (i32.const 3))
            (call $send (i32.const 128) (i32.const 3))
            (call $send (i32.const 160) (i32.const 3)))"#,
    );
    change_replay_folder(vec![
        plugin("replay_a", replay_a()),
        plugin("replay_b", replay_b()),
        plugin("meddler", &meddler),
    ]);
    let modules = Plugins::default().add_to(Modules::default().with(|| ReplayFolder));
    let mut reloaded = TestServer::with_modules(GameMode::Creative, &modules).unwrap();
    reloaded.start();
    let ana = reloaded.join("Ana");
    let ben = reloaded.join("Ben");
    reloaded.tick();
    assert_eq!(reloaded.run(ana, "/rec-start 40"), ["ok"]);
    assert!(reloaded.run(ben, "/b-record").is_empty());
    assert!(reloaded.hold(ana, "diamond_block", 1));
    reloaded.click_block(ana, [2, 63, 2]);
    reloaded.ticks(15);
    assert_eq!(reloaded.run(ana, "/rec-stop"), ["ok"]);
    reloaded.console("fill 2 64 2 2 64 2 air");
    reloaded.tick();
    assert_eq!(reloaded.run(ana, "/rec-play"), ["ok"]);
    assert_eq!(reloaded.run(ben, "/b-replay"), ["true"]);
    reloaded.ticks(4);
    assert_eq!(
        reloaded.block_at([2, 64, 2]),
        Some("minecraft:diamond_block")
    );

    reloaded.packets(ana);
    change_replay_folder(vec![plugin("replay_b", replay_b())]);
    assert!(reloaded.reload_options().is_ok());
    reloaded.tick();
    assert_eq!(reloaded.block_at([2, 64, 2]), Some("minecraft:air"));
    assert!(reloaded.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::RemoveActor(removed) if removed.unique_id >= FIRST_DISPLAY_ID.cast_signed()
    )));
    assert_ne!(reloaded.run(ben, "/b-tick"), ["none"]);
}

const MAPS_A: &str = r#"use meow::*;

#[event]
fn start() {
    let mut pic = Picture::new(4, 4)
        .fill([10, 20, 30])
        .set(1, 1, [200, 50, 60])
        .rectangle(2, 2, 2, 2, [40, 180, 90]);
    draw_map("logo", pic);

    let mut many = Picture::new(20, 20);
    let mut idx = 0_u16;
    for y in 0..20_u8 {
        for x in 0..20_u8 {
            let r = (idx % 256) as u8;
            let g = ((idx * 7) % 256) as u8;
            let b = ((idx * 13) % 256) as u8;
            many = many.set(x, y, [r, g, b]);
            idx += 1;
        }
    }
    draw_map("quantized", many);
    pic = Picture::new(0, 10);
    draw_map("bad_zero", pic);
    draw_map("bad_big", Picture::new(129, 10));
    draw_map("", Picture::new(4, 4));
}

#[command("Gives a map item")]
fn give_map(player: Player, name: String) {
    player.give(Item::map(name));
}

#[command("Redraws logo")]
fn redraw_logo() {
    draw_map("logo", Picture::new(4, 4).fill([90, 80, 70]));
}

#[command("Erases a map")]
fn del_map(name: String) {
    erase_map(name);
}

#[command("Fills 33 maps")]
fn fill_maps() {
    for i in 0..33 {
        draw_map(format!("m{i}"), Picture::new(2, 2).fill([i as u8, 10, 20]));
    }
}
"#;

const MAPS_B: &str = r#"use meow::*;

#[event]
fn start() {
    draw_map("logo", Picture::new(4, 4).fill([1, 2, 3]));
}

#[command("Gives B map")]
fn b_give_map(player: Player, name: String) {
    player.give(Item::map(name));
}

#[command("Tries erasing A map")]
fn b_erase(name: String) {
    erase_map(name);
}
"#;

fn maps_a() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("maps_a", MAPS_A), "maps_a"))
}

fn maps_b() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("maps_b", MAPS_B), "maps_b"))
}

static MAP_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_map_folder(plugins: Vec<Plugin>) {
    *MAP_FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct MapFolder;

impl Module for MapFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = MAP_FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

fn map_packets_of(packets: Vec<GamePacket>) -> Vec<MapItemData> {
    packets
        .into_iter()
        .filter_map(|packet| match packet {
            GamePacket::MapItemData(map) => Some(*map),
            _ => None,
        })
        .collect()
}

#[test]
fn maps_draw_quantize_isolate_reject_bad_inputs_and_erase_on_reload() {
    let bad_wire = handmade(
        r#"(data (i32.const 64) "\00\65\03bad\04\04\01\0a\14\1e\02\00\00")
        (data (i32.const 96) "\00\65\04bad2\02\02\01\0a\14\1e\04\00\05\00\00")
        (func (export "xo1:event:join")
            (call $send (i32.const 64) (i32.const 15))
            (call $send (i32.const 96) (i32.const 17)))"#,
    );
    let mut server = server(
        GameMode::Survival,
        [
            plugin("maps_a", maps_a()),
            plugin("maps_b", maps_b()),
            plugin("bad_wire", &bad_wire),
        ],
    );
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.tick();
    server.packets(ana);
    server.packets(ben);

    assert!(server.run(ana, "/give-map missing").is_empty());
    assert!(server.run(ana, "/give-map bad_zero").is_empty());
    assert!(server.run(ana, "/give-map bad_big").is_empty());
    assert!(server.player(ana).unwrap().inventory().held().is_none());

    assert!(server.run(ana, "/give-map logo").is_empty());
    let held = server.player(ana).unwrap().inventory().held().unwrap();
    assert_eq!(server.level().item_name(held), Some("minecraft:filled_map"));
    server.tick();
    let maps = map_packets_of(server.packets(ana));
    assert_eq!(maps.len(), 1);
    assert_eq!(maps[0].width, 4);
    assert_eq!(maps[0].pixels[0], [10, 20, 30, 255]);
    assert_eq!(maps[0].pixels[5], [200, 50, 60, 255]);
    assert_eq!(maps[0].pixels[10], [40, 180, 90, 255]);
    assert_eq!(maps[0].pixels[15], [40, 180, 90, 255]);

    assert!(server.run(ben, "/b-give-map logo").is_empty());
    server.tick();
    let b_maps = map_packets_of(server.packets(ben));
    assert_eq!(b_maps.len(), 1);
    assert_eq!(b_maps[0].pixels[0], [1, 2, 3, 255]);
    assert_ne!(maps[0].id, b_maps[0].id);

    assert!(server.run(ana, "/redraw-logo").is_empty());
    server.tick();
    let updated = map_packets_of(server.packets(ana));
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].pixels[0], [90, 80, 70, 255]);
    assert!(server.run(ben, "/b-erase logo").is_empty());
    server.select(ana, 1);
    assert!(server.run(ana, "/give-map quantized").is_empty());
    server.tick();
    let q_maps = map_packets_of(server.packets(ana));
    assert_eq!(q_maps.len(), 1);
    assert_eq!((q_maps[0].width, q_maps[0].pixels.len()), (20, 400));

    server.ticks(60);
    assert!(server.run(ana, "/del-map logo").is_empty());
    assert!(server.run(ana, "/give-map logo").is_empty());
    assert!(server.player(ana).unwrap().inventory().slot(2).is_none());

    assert!(server.run(ana, "/fill-maps").is_empty());
    server.console("clear Ana");
    assert!(server.run(ana, "/give-map m0").is_empty());
    assert!(server.player(ana).unwrap().inventory().slot(0).is_some());
    assert!(server.run(ana, "/give-map m32").is_empty());
    assert!(server.player(ana).unwrap().inventory().slot(1).is_none());

    let mut maps_a_v2 = maps_a().to_vec();
    maps_a_v2.extend_from_slice(&[0, 3, 2, b'v', b'2']);
    let v2_source = MAPS_A.replace(
        r#"#[event]
fn start() {"#,
        r#"#[event]
fn start() {
    if false {"#,
    );
    let _ = v2_source;
    let empty_maps_a = build(
        &written(
            "maps_a_v2",
            r#"use meow::*;
#[command("Gives a map item")]
fn give_map(player: Player, name: String) {
    player.give(Item::map(name));
}
"#,
        ),
        "maps_a_v2",
    );
    change_map_folder(vec![plugin("maps_a", maps_a()), plugin("maps_b", maps_b())]);
    let modules = Plugins::default().add_to(Modules::default().with(|| MapFolder));
    let mut reloaded = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    reloaded.start();
    let ana = reloaded.join("Ana");
    reloaded.tick();
    assert!(reloaded.run(ana, "/give-map logo").is_empty());
    reloaded.tick();
    assert_eq!(map_packets_of(reloaded.packets(ana)).len(), 1);

    reloaded.console("clear Ana");
    change_map_folder(vec![
        plugin("maps_a", &empty_maps_a),
        plugin("maps_b", maps_b()),
    ]);
    assert!(reloaded.reload_options().is_ok());
    reloaded.tick();
    assert!(reloaded.run(ana, "/give-map logo").is_empty());
    assert!(reloaded.player(ana).unwrap().inventory().slot(0).is_none());
    assert!(reloaded.run(ana, "/b-give-map logo").is_empty());
    assert!(reloaded.player(ana).unwrap().inventory().slot(0).is_some());
    let _ = MAP_SIDE;
}

const SIGN_PLUGIN: &str = r#"use meow::*;

#[event]
fn wrote_sign(player: Player, block: Block) {
    let [x, y, z] = block.position();
    player.message(format!("wrote:{}:{}:{x},{y},{z}", player.name(), block.name()));
}
"#;

fn sign_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("sign_plugin", SIGN_PLUGIN), "sign_plugin"))
}

#[test]
fn wrote_sign_fires_with_player_and_block() {
    let mut server = server(GameMode::Survival, [plugin("signs", sign_plugin())]);
    let ana = server.join("Ana");
    server.console("fill 2 64 0 2 64 0 standing_sign");
    server.tick();
    server.messages(ana);

    server.click_block(ana, [2, 64, 0]);
    server.tick();
    let side = |text: &str| {
        NbtTag::Compound(BTreeMap::from([(
            "Text".to_owned(),
            NbtTag::String(text.to_owned()),
        )]))
    };
    let data = NbtTag::Compound(BTreeMap::from([
        ("FrontText".to_owned(), side("Hello Sign")),
        ("BackText".to_owned(), side("Hello Sign")),
    ]));
    server.send(
        ana,
        GamePacket::BlockActorData(BlockActorData {
            position: [2, 64, 0],
            data,
        }),
    );
    server.tick();
    assert_eq!(server.messages(ana), ["wrote:Ana:standing_sign:2,64,0"]);
}

const RICH_DISPLAYS_A: &str = r#"use meow::*;

#[derive(Default)]
struct DisplayLog {
    npc: Option<Shown>,
    touches: Vec<String>,
}

#[event]
fn touched(player: Player, display: Shown, is_hit: bool, log: &mut DisplayLog) {
    let matches_npc = log.npc == Some(display);
    log.touches
        .push(format!("{}:{matches_npc}:{is_hit}", player.name()));
}

#[command("Shows character, labelled item and labelled block")]
fn show_rich(player: Player, log: &mut DisplayLog) -> String {
    let npc = Display::character(player)
        .labelled("Shop")
        .watching(8.0)
        .at([4.5, 64.0, 4.5])
        .show();
    let item = Display::item("golden_apple")
        .labelled("Prize")
        .at([2.5, 65.0, 2.5])
        .show();
    let block = Display::block("gold_block")
        .labelled("Vault")
        .at([3.5, 65.0, 2.5])
        .show();
    log.npc = npc;
    format!("{}:{}:{}", npc.is_some(), item.is_some(), block.is_some())
}

#[command("Checks bad rich displays")]
fn bad_rich(player: Player) -> String {
    let cases = [
        Display::character(player).watching(-1.0).show(),
        Display::character(player).watching(f32::NAN).show(),
        Display::character(player).watching(f32::INFINITY).show(),
        Display::item("apple").labelled("x".repeat(5_000)).show(),
    ];
    cases.into_iter().flatten().count().to_string()
}

#[command("Tries character display for departed player")]
fn check_departed(_player: Player, target: Player) -> String {
    after(10, move || {
        let shown = Display::character(target).at([4.5, 64.0, 4.5]).show();
        broadcast(format!("gone_char:{}", shown.is_some()));
    });
    "armed".to_owned()
}

#[command("Reports A touch log")]
fn touch_log_a(log: &mut DisplayLog) -> String {
    log.touches.join(",")
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "judge_rich" {
        let c = Display::character(player).at([4.5, 64.0, 4.5]).show().is_some();
        return deny(format!("judge_char:{c}"));
    }
    allow()
}
"#;

const RICH_DISPLAYS_B: &str = r#"use meow::*;

#[derive(Default)]
struct TouchB(Vec<String>);

#[event]
fn touched(player: Player, is_hit: bool, log: &mut TouchB) {
    log.0.push(format!("{}:{is_hit}", player.name()));
}

#[command("Reports B touch log")]
fn touch_log_b(log: &mut TouchB) -> String {
    log.0.join(",")
}
"#;

fn rich_displays_a() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| {
        build(
            &written("rich_displays_a", RICH_DISPLAYS_A),
            "rich_displays_a",
        )
    })
}

fn rich_displays_b() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| {
        build(
            &written("rich_displays_b", RICH_DISPLAYS_B),
            "rich_displays_b",
        )
    })
}

static RICH_DISPLAY_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_rich_display_folder(plugins: Vec<Plugin>) {
    *RICH_DISPLAY_FOLDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct RichDisplayFolder;

impl Module for RichDisplayFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = RICH_DISPLAY_FOLDER
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn character_watching_labelled_displays_and_touched_work_and_isolate() {
    change_rich_display_folder(vec![
        plugin("rich_a", rich_displays_a()),
        plugin("rich_b", rich_displays_b()),
    ]);
    let modules = Plugins::default().add_to(Modules::default().with(|| RichDisplayFolder));
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.tick();
    server.messages(ana);
    server.messages(ben);
    server.packets(ana);

    assert_eq!(server.run(ana, "/show-rich"), ["true:true:true"]);
    server.tick();
    let packets = server.packets(ana);
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddPlayer(actor)
            if actor.runtime_id == FIRST_DISPLAY_ID
                && actor.name == "Shop"
                && actor.metadata.0.get(&METADATA_NAME)
                    == Some(&MetadataValue::String("Shop".to_owned()))
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddItemActor(item)
            if item.runtime_id == FIRST_DISPLAY_ID + 1
                && item.metadata.0.get(&METADATA_NAME)
                    == Some(&MetadataValue::String("Prize".to_owned()))
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor)
            if actor.runtime_id == FIRST_DISPLAY_ID + 2
                && actor.metadata.0.get(&METADATA_NAME)
                    == Some(&MetadataValue::String("Vault".to_owned()))
    )));

    server.walk_to(ana, [4.5, 64.0, 2.5]);
    server.ticks(3);
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::MoveActorAbsolute(moved)
            if moved.runtime_id == FIRST_DISPLAY_ID
                && (moved.rotation[1].abs() > 1.0 || moved.rotation[0].abs() > 1.0)
    )));

    server.click_player(ana, FIRST_DISPLAY_ID);
    server.tick();
    server.attack(ana, FIRST_DISPLAY_ID);
    server.tick();
    assert_eq!(
        server.run(ana, "/touch-log-a"),
        ["Ana:true:false,Ana:true:true"]
    );
    assert_eq!(server.run(ana, "/touch-log-b"), [""]);

    assert_eq!(server.run(ana, "/bad-rich"), ["0"]);
    assert_eq!(server.run(ana, "/check-departed Ben"), ["armed"]);
    server.leave(ben);
    server.messages(ana);
    server.ticks(15);
    assert_eq!(server.messages(ana), ["gone_char:false"]);

    server.ticks(60);
    server.say(ana, "judge_rich");
    assert_eq!(server.messages(ana), ["judge_char:false"]);

    server.packets(ana);
    change_rich_display_folder(vec![plugin("rich_b", rich_displays_b())]);
    assert!(server.reload_options().is_ok());
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::RemoveActor(removed)
            if removed.unique_id == FIRST_DISPLAY_ID.cast_signed()
    )));
}

const WORLD_FX_PLUGIN: &str = r#"use meow::*;

#[command("Strikes lightning, drops items, and shows dust")]
fn fx_run() {
    show_lightning([2.5, 64.0, 2.5]);
    drop_item([2.5, 64.0, 2.5], Item::new("emerald").count(3));
    drop_item([12.5, 64.0, 2.5], Item::new("diamond").count(2));
    show_dust([255, 10, 20], [1.5, 65.0, 1.5]);
}

#[command("Clears dropped items in a box")]
fn fx_clear() {
    clear_dropped_items([0, 63, 0], [5, 66, 5]);
}

#[command("Tests particle and dust shared limit")]
fn fx_flood() {
    for _ in 0..200 {
        show_dust([10, 20, 30], [1.5, 65.0, 1.5]);
    }
    for _ in 0..70 {
        show_particle("minecraft:heart_particle", [1.5, 65.0, 1.5]);
    }
}

#[command("Sends bad world effect inputs")]
fn fx_bad() {
    show_lightning([f32::NAN, 64.0, 0.0]);
    show_lightning([0.0, 5000.0, 0.0]);
    show_dust([1, 2, 3], [f32::INFINITY, 64.0, 0.0]);
    show_dust([1, 2, 3], [0.0, -200.0, 0.0]);
    drop_item([f32::NAN, 64.0, 0.0], "emerald");
    drop_item([2.5, 64.0, 2.5], "unicorn");
    drop_item([2.5, 64.0, 2.5], Item::new("emerald").count(0));
    drop_item([2.5, 64.0, 2.5], Item::new("emerald").count(65));
    drop_item([2.5, 64.0, 2.5], Item::new("diamond_sword").count(2));
    clear_dropped_items([0, -65, 0], [5, 66, 5]);
    clear_dropped_items([0, 64, 0], [5, 320, 5]);
    clear_dropped_items([0, 64, 0], [100, 164, 100]);
    clear_dropped_items([40_000_000, 64, 0], [40_000_005, 66, 5]);
}
"#;

const FIREWORK_A: &str = r#"use meow::*;

#[command("Launches a configured firework")]
fn fw_launch() {
    let burst = Burst::new(BurstShape::Star, &[Dye::Red])
        .fading_to(&[Dye::Blue])
        .twinkling()
        .with_trail();
    Firework::new()
        .flying_for(20)
        .burst(burst)
        .launch([2.5, 65.0, 2.5]);
}

#[command("Floods fireworks past 16")]
fn fw_flood() {
    for _ in 0..20 {
        Firework::new()
            .flying_for(20)
            .burst(Burst::new(BurstShape::SmallBall, &[Dye::Lime]))
            .launch([2.5, 65.0, 2.5]);
    }
}

#[command("Tries bad fireworks")]
fn fw_bad() {
    Firework::new().flying_for(0).launch([2.5, 65.0, 2.5]);
    Firework::new().flying_for(101).launch([2.5, 65.0, 2.5]);
    Firework::new().launch([f32::NAN, 65.0, 2.5]);
    Firework::new().launch([0.0, 5000.0, 2.5]);
    let mut too_many = Firework::new();
    for _ in 0..8 {
        too_many = too_many.burst(Burst::new(BurstShape::Star, &[Dye::Red]));
    }
    too_many.launch([2.5, 65.0, 2.5]);
    let dyes = [Dye::Red; 9];
    Firework::new()
        .burst(Burst::new(BurstShape::Star, &dyes))
        .launch([2.5, 65.0, 2.5]);
}

#[command("Gives dyed leather and non-leather items")]
fn give_dyed(player: Player) {
    player.set_armour(
        Armour::Head,
        Item::new("leather_helmet").dyed([40, 90, 220]),
    );
    player.give(Item::new("diamond_sword").dyed([40, 90, 220]));
}
"#;

const FIREWORK_B: &str = r#"use meow::*;

#[command("Launches one firework from B")]
fn fw_b() {
    Firework::new()
        .flying_for(20)
        .burst(Burst::new(BurstShape::Creeper, &[Dye::Yellow]))
        .launch([4.5, 65.0, 2.5]);
}
"#;

fn world_fx_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| {
        build(
            &written("world_fx_plugin", WORLD_FX_PLUGIN),
            "world_fx_plugin",
        )
    })
}

fn firework_a() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("firework_a", FIREWORK_A), "firework_a"))
}

fn firework_b() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("firework_b", FIREWORK_B), "firework_b"))
}

#[test]
fn lightning_dropped_items_dust_fireworks_and_dyed_armour_work_with_limits() {
    let bad_dye = handmade(
        r#"(data (i32.const 64) "\00\04\01\1azz\00\13\00\00\00")
        (data (i32.const 96) "\00\04\01\1c\00dye:zzzzzz:leather_helmet\01\00\00\00")
        (func (export "xo1:event:join") (call $send (i32.const 96) (i32.const 36)))"#,
    );
    let mut server = server(
        GameMode::Survival,
        [
            plugin("fx", world_fx_plugin()),
            plugin("fw_a", firework_a()),
            plugin("fw_b", firework_b()),
            plugin("bad_dye", &bad_dye),
        ],
    );
    let ana = server.join("Ana");
    server.tick();
    server.packets(ana);

    assert!(server.run(ana, "/fx-run").is_empty());
    server.tick();
    let packets = server.packets(ana);
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor)
            if actor.kind == "minecraft:lightning_bolt" && actor.runtime_id >= FIRST_LIGHTNING_ID
    )));
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::WorldEvent(event)
            if event.event == (WORLD_EVENT_PARTICLE | 33)
                && event.data == i32::from_be_bytes([255, 255, 10, 20])
    )));
    assert_eq!(server.level().dropped_items().iter().count(), 2);

    assert!(server.run(ana, "/fx-clear").is_empty());
    assert_eq!(server.level().dropped_items().iter().count(), 1);
    let remaining = server.level().dropped_items().iter().next().unwrap().1;
    assert_eq!(
        server.level().item_name(remaining.stack()),
        Some("minecraft:diamond")
    );

    assert!(server.run(ana, "/fx-bad").is_empty());
    server.tick();
    assert_eq!(server.level().dropped_items().iter().count(), 1);
    let shown = server.packets(ana);
    assert!(
        !shown.iter().any(|packet| matches!(
            packet,
            GamePacket::AddActor(_) | GamePacket::AddItemActor(_) | GamePacket::WorldEvent(_)
        )),
        "{shown:?}"
    );

    assert!(server.run(ana, "/fx-flood").is_empty());
    let flood_packets = server.packets(ana);
    let dust_count = flood_packets
        .iter()
        .filter(|packet| {
            matches!(
                packet,
                GamePacket::WorldEvent(event) if event.event == (WORLD_EVENT_PARTICLE | 33)
            )
        })
        .count();
    let particle_count = flood_packets
        .iter()
        .filter(|packet| matches!(packet, GamePacket::SpawnParticle(_)))
        .count();
    assert_eq!(dust_count, 200);
    assert_eq!(particle_count, 56);

    server.ticks(60);
    assert!(server.run(ana, "/fw-launch").is_empty());
    server.tick();
    let fw_packets = server.packets(ana);
    assert!(fw_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor) if actor.kind == "minecraft:fireworks_rocket"
    )));
    assert!(fw_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::PlaySound(sound) if sound.name == "firework.launch"
    )));
    server.ticks(21);
    let burst_packets = server.packets(ana);
    assert!(burst_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::ActorEvent(event) if event.event == ACTOR_EVENT_FIREWORK
    )));
    assert!(burst_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::PlaySound(sound) if sound.name == "firework.twinkle"
    )));

    assert!(server.run(ana, "/fw-bad").is_empty());
    server.tick();
    assert!(
        !server
            .packets(ana)
            .iter()
            .any(|packet| matches!(packet, GamePacket::AddActor(_)))
    );

    assert!(server.run(ana, "/fw-flood").is_empty());
    assert!(server.run(ana, "/fw-b").is_empty());
    server.tick();
    let rockets = server
        .packets(ana)
        .into_iter()
        .filter(|packet| {
            matches!(
                packet,
                GamePacket::AddActor(actor) if actor.kind == "minecraft:fireworks_rocket"
            )
        })
        .count();
    assert_eq!(rockets, 17);

    assert!(server.run(ana, "/give-dyed").is_empty());
    let session = server.player(ana).unwrap();
    let helmet = &session.inventory().armour()[0].stack;
    assert_eq!(
        server.level().item_name(helmet),
        Some("minecraft:leather_helmet")
    );
    assert_eq!(
        helmet
            .nbt
            .as_deref()
            .and_then(|nbt| nbt.get("customColor"))
            .and_then(NbtTag::as_i32),
        Some(i32::from_be_bytes([255, 40, 90, 220]))
    );
    let sword = session.inventory().slot(0).unwrap();
    assert_eq!(
        server.level().item_name(sword),
        Some("minecraft:diamond_sword")
    );
    assert!(
        sword
            .nbt
            .as_deref()
            .and_then(|nbt| nbt.get("customColor"))
            .is_none()
    );
}

const EXTRA_PLAYER_A: &str = r#"use meow::*;

#[derive(Default)]
struct SavedTarget(Option<Player>);

#[event]
fn join(player: Player, saved: &mut SavedTarget) {
    if player.name() == "Ben" {
        saved.0 = Some(player);
    }
}

#[command("Applies compass, lock, below name, and scene zoom/shake")]
fn player_extras(player: Player) {
    player.point_compass([100.5, 64.0, -20.5]);
    player.lock_input(&[InputLock::Jumping]);
    player.set_text_below_name("10 wins");
    player.play_scene(
        Scene::new()
            .unlocked()
            .zoom(30.0, 20)
            .shake(ShakeKind::Rotational, 0.6, 40)
            .wait(20),
    );
}

#[command("Unlocks and clears below name")]
fn player_clear(player: Player) {
    player.unlock_input();
    player.set_text_below_name("");
}

#[command("Reports aim and op status")]
fn inspect(player: Player) -> String {
    let aim = match player.aims_at(50.0) {
        Some(aim) => {
            if let Some(other) = aim.player {
                format!("player:{}:{}", other.name(), aim.distance > 0.0)
            } else if let Some(block) = aim.block {
                format!("block:{}:{}", block.name(), aim.distance > 0.0)
            } else {
                "none".to_owned()
            }
        }
        None => "none".to_owned(),
    };
    format!("{aim}:op={}", player.is_operator())
}

#[command("Checks departed player op status")]
fn departed_op(saved: &mut SavedTarget) -> String {
    saved
        .0
        .map_or(false, |player| player.is_operator())
        .to_string()
}

#[command("Tries bad player extra and zoom/shake inputs")]
fn bad_extras(player: Player) {
    player.point_compass([f32::NAN, 64.0, 0.0]);
    player.point_compass([0.0, 5000.0, 0.0]);
    player.lock_input(&[]);
    player.lock_input(&[InputLock::Jumping; 12]);
    player.set_text_below_name("x".repeat(300));
    let bad_aims = [
        player.aims_at(0.0).is_some(),
        player.aims_at(-1.0).is_some(),
        player.aims_at(f32::NAN).is_some(),
        player.aims_at(200.0).is_some(),
    ];
    if bad_aims.into_iter().any(|found| found) {
        player.message("bad_aim");
    }
    player.play_scene(Scene::new().zoom(10.0, 20));
    player.play_scene(Scene::new().zoom(150.0, 20));
    player.play_scene(Scene::new().zoom(f32::NAN, 20));
    player.play_scene(Scene::new().zoom(30.0, 20_000));
    player.play_scene(Scene::new().shake(ShakeKind::Positional, 0.0, 20));
    player.play_scene(Scene::new().shake(ShakeKind::Positional, 10.0, 20));
    player.play_scene(Scene::new().shake(ShakeKind::Positional, f32::NAN, 20));
    player.play_scene(Scene::new().shake(ShakeKind::Positional, 1.0, 0));
    player.play_scene(Scene::new().shake(ShakeKind::Positional, 1.0, 20_000));
}

#[event]
fn chat(player: Player, message: String) -> Answer {
    if message == "judge_extras" {
        let aim = player.aims_at(50.0).is_some();
        let op = player.is_operator();
        return deny(format!("judge:{aim}:{op}"));
    }
    allow()
}
"#;

const EXTRA_PLAYER_B: &str = r#"use meow::*;

#[command("Locks jump from B")]
fn lock_b(player: Player) {
    player.lock_input(&[InputLock::Jumping]);
}
"#;

fn extra_player_a() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("extra_player_a", EXTRA_PLAYER_A), "extra_player_a"))
}

fn extra_player_b() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("extra_player_b", EXTRA_PLAYER_B), "extra_player_b"))
}

static PLAYER_EXTRA_FOLDER: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_player_extra_folder(plugins: Vec<Plugin>) {
    *PLAYER_EXTRA_FOLDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct PlayerExtraFolder;

impl Module for PlayerExtraFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = PLAYER_EXTRA_FOLDER
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

#[test]
fn compass_input_locks_below_name_aim_op_and_scene_zoom_shake_work() {
    change_player_extra_folder(vec![
        plugin("extra_a", extra_player_a()),
        plugin("extra_b", extra_player_b()),
    ]);
    let modules = Plugins::default().add_to(Modules::default().with(|| PlayerExtraFolder));
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.level_mut().set_access(AccessList::default());
    server.start();
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.tick();
    server.packets(ana);
    server.packets(ben);

    assert!(server.run(ana, "/player-extras").is_empty());
    server.tick();
    let ana_packets = server.packets(ana);
    assert!(
        ana_packets
            .iter()
            .any(|packet| *packet == GamePacket::SetSpawnPosition([100, 64, -21]))
    );
    assert!(ana_packets.contains(&GamePacket::InputLocks(INPUT_LOCK_JUMP)));
    assert!(ana_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins)
            if ins.field_of_view.is_some_and(|fov| !fov.clears && (fov.degrees - 30.0).abs() < 0.01)
    )));
    assert!(ana_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::CameraShake(CameraShake::Add {
            intensity,
            seconds,
            kind: ProtocolShakeKind::Rotational,
        }) if (*intensity - 0.6).abs() < 0.01 && (*seconds - 2.0).abs() < 0.01
    )));
    assert!(server.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::SetActorData(data)
            if data.runtime_id == ana
                && data.metadata.0.get(&METADATA_TEXT_BELOW_NAME)
                    == Some(&MetadataValue::String("10 wins".to_owned()))
    )));

    server.ticks(40);
    let end_packets = server.packets(ana);
    assert!(end_packets.iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins)
            if ins.field_of_view.is_some_and(|fov| fov.clears)
    )));
    assert!(end_packets.contains(&GamePacket::CameraShake(CameraShake::Stop)));

    assert!(server.run(ana, "/player-clear").is_empty());
    server.tick();
    assert!(server.packets(ana).contains(&GamePacket::InputLocks(0)));
    assert!(server.packets(ben).iter().any(|packet| matches!(
        packet,
        GamePacket::SetActorData(data)
            if data.runtime_id == ana
                && data.metadata.0.get(&METADATA_TEXT_BELOW_NAME)
                    == Some(&MetadataValue::String(String::new()))
    )));

    server.ticks(60);
    server.walk_to(ana, [0.5, 64.0, 0.5]);
    server.walk_to(ben, [0.5, 64.0, 4.5]);
    server.input(ana, |input| {
        input.pitch = 0.0;
        input.yaw = 0.0;
        input.head_yaw = 0.0;
    });
    server.tick();
    assert_eq!(server.run(ana, "/inspect"), ["player:Ben:true:op=false"]);

    server.walk_to(ben, [10.5, 64.0, 10.5]);
    server.console("fill 0 65 3 0 65 3 gold_block");
    server.tick();
    assert_eq!(
        server.run(ana, "/inspect"),
        ["block:gold_block:true:op=false"]
    );

    server.input(ana, |input| {
        input.pitch = -90.0;
        input.yaw = 0.0;
        input.head_yaw = 0.0;
    });
    server.tick();
    assert_eq!(server.run(ana, "/inspect"), ["none:op=false"]);

    server.console("op Ana");
    server.tick();
    assert_eq!(server.run(ana, "/inspect"), ["none:op=true"]);
    server.messages(ana);
    server.say(ana, "judge_extras");
    assert_eq!(server.messages(ana), ["judge:false:true"]);
    server.console("deop Ana");
    server.tick();
    assert_eq!(server.run(ana, "/inspect"), ["none:op=false"]);

    server.ticks(60);
    server.packets(ana);
    server.packets(ben);
    server.messages(ana);
    assert!(server.run(ana, "/bad-extras").is_empty());
    server.tick();
    assert!(server.messages(ana).is_empty());
    assert!(server.packets(ana).is_empty());

    assert!(server.run(ana, "/player-extras").is_empty());
    assert!(server.run(ben, "/lock-b").is_empty());
    server.tick();
    server.packets(ana);
    server.packets(ben);
    change_player_extra_folder(vec![plugin("extra_b", extra_player_b())]);
    assert!(server.reload_options().is_ok());
    server.tick();
    assert!(server.packets(ana).contains(&GamePacket::InputLocks(0)));
    assert!(!server.packets(ben).contains(&GamePacket::InputLocks(0)));
    assert_eq!(
        server.run(ana, "/inspect"),
        ["%commands.generic.unknown|inspect"]
    );
    server.leave(ben);
    server.tick();
}

const BUILDINGS_A: &str = r#"use meow::*;

#[derive(Default)]
struct SavedBuild {
    saved: Option<Building>,
}

#[command("Copies, turns, mirrors, and pastes a building")]
fn build_demo(state: &mut SavedBuild) -> String {
    let Some(b) = Building::copy([0, 64, 0], [2, 65, 2]) else {
        return "none".to_owned();
    };
    b.paste([10, 64, 0]);
    b.turned(1).paste([20, 64, 0]);
    b.mirrored().paste([30, 64, 0]);
    b.turned(1).mirrored().paste([40, 64, 0]);
    state.saved = Some(b);
    "ok".to_owned()
}

#[command("Forgets saved building")]
fn build_forget(state: &mut SavedBuild) {
    if let Some(b) = state.saved.take() {
        b.forget();
    }
}

#[command("Tries pasting forgotten building")]
fn build_repaste(state: &mut SavedBuild) {
    if let Some(b) = state.saved {
        b.paste([50, 64, 0]);
    }
}

#[command("Tests 8-building limit and forget freeing a slot")]
fn build_limit() -> String {
    let mut kept = Vec::new();
    for _ in 0..10 {
        if let Some(b) = Building::copy([0, 64, 0], [1, 64, 1]) {
            kept.push(b);
        }
    }
    let first_count = kept.len();
    if let Some(b) = kept.pop() {
        b.forget();
    }
    let after_forget = Building::copy([0, 64, 0], [1, 64, 1]).is_some();
    for b in kept {
        b.forget();
    }
    format!("{first_count}:{after_forget}")
}

#[command("Tests fill budget shared with pasted buildings")]
fn build_budget() -> String {
    let Some(chunk_box) = Building::copy([-32, 64, -32], [31, 79, 31]) else {
        return "none".to_owned();
    };
    chunk_box.paste([-32, 90, -32]);
    chunk_box.paste([-32, 110, -32]);
    chunk_box.paste([-32, 130, -32]);
    chunk_box.paste([-32, 150, -32]);
    chunk_box.forget();
    "ok".to_owned()
}

#[command("Tests bad building inputs")]
fn build_bad(state: &mut SavedBuild) -> String {
    let bad = [
        Building::copy([0, -65, 0], [1, 64, 1]),
        Building::copy([0, 64, 0], [1, 320, 1]),
        Building::copy([0, 64, 0], [100, 164, 100]),
        Building::copy([40_000_000, 64, 0], [40_000_001, 65, 1]),
        Building::copy([5000, 64, 5000], [5001, 65, 5001]),
    ];
    if let Some(b) = state.saved {
        b.paste([0, 319, 0]);
        b.paste([40_000_000, 64, 0]);
    }
    bad.into_iter().flatten().count().to_string()
}

#[event]
fn chat(message: String) -> Answer {
    if message == "judge_build" {
        let copied = Building::copy([0, 64, 0], [1, 64, 1]).is_some();
        return deny(format!("judge:{copied}"));
    }
    allow()
}
"#;

const BUILDINGS_B: &str = r#"use meow::*;

#[command("Copies from B")]
fn build_b() -> String {
    Building::copy([0, 64, 0], [1, 64, 1]).is_some().to_string()
}
"#;

fn buildings_a() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("buildings_a", BUILDINGS_A), "buildings_a"))
}

fn buildings_b() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("buildings_b", BUILDINGS_B), "buildings_b"))
}

#[test]
fn buildings_copy_turn_mirror_paste_forget_and_enforce_limits() {
    let meddler = handmade(
        r#"(data (i32.const 64) "\00\6e\01\00\00\3c\40\00\00\00")
        (data (i32.const 96) "\00\6f\01")
        (func (export "xo1:event:chat")
            (call $send (i32.const 64) (i32.const 10))
            (call $send (i32.const 96) (i32.const 3)))"#,
    );
    let mut server = server(
        GameMode::Creative,
        [
            plugin("build_a", buildings_a()),
            plugin("build_b", buildings_b()),
            plugin("meddler", &meddler),
        ],
    );
    let ana = server.join("Ana");
    server.console("fill 0 64 0 0 64 0 gold_block");
    server.console("fill 2 64 0 2 64 0 diamond_block");
    server.console("fill 0 65 2 0 65 2 emerald_block");
    server.tick();

    assert_eq!(server.run(ana, "/build-demo"), ["ok"]);
    server.tick();
    assert_eq!(server.block_at([10, 64, 0]), Some("minecraft:gold_block"));
    assert_eq!(
        server.block_at([12, 64, 0]),
        Some("minecraft:diamond_block")
    );
    assert_eq!(
        server.block_at([10, 65, 2]),
        Some("minecraft:emerald_block")
    );

    assert_eq!(server.block_at([22, 64, 0]), Some("minecraft:gold_block"));
    assert_eq!(
        server.block_at([22, 64, 2]),
        Some("minecraft:diamond_block")
    );
    assert_eq!(
        server.block_at([20, 65, 0]),
        Some("minecraft:emerald_block")
    );

    assert_eq!(server.block_at([32, 64, 0]), Some("minecraft:gold_block"));
    assert_eq!(
        server.block_at([30, 64, 0]),
        Some("minecraft:diamond_block")
    );
    assert_eq!(
        server.block_at([32, 65, 2]),
        Some("minecraft:emerald_block")
    );

    assert_eq!(server.block_at([40, 64, 0]), Some("minecraft:gold_block"));
    assert_eq!(
        server.block_at([40, 64, 2]),
        Some("minecraft:diamond_block")
    );
    assert_eq!(
        server.block_at([42, 65, 0]),
        Some("minecraft:emerald_block")
    );

    server.say(ana, "try_meddle");
    server.tick();
    assert_eq!(server.block_at([60, 64, 0]), Some("minecraft:air"));

    assert_eq!(server.run(ana, "/build-bad"), ["0"]);
    server.tick();
    assert_eq!(server.block_at([0, 319, 0]), Some("minecraft:air"));

    server.ticks(60);
    assert_eq!(server.run(ana, "/build-limit"), ["7:true"]);
    assert_eq!(server.run(ana, "/build-b"), ["true"]);

    server.messages(ana);
    server.say(ana, "judge_build");
    assert_eq!(server.messages(ana), ["judge:false"]);

    server.ticks(60);
    assert!(server.run(ana, "/build-forget").is_empty());
    assert!(server.run(ana, "/build-repaste").is_empty());
    server.tick();
    assert_eq!(server.block_at([50, 64, 0]), Some("minecraft:air"));

    server.ticks(60);
    assert_eq!(server.run(ana, "/build-budget"), ["ok"]);
    server.ticks(40);
    assert_eq!(server.block_at([0, 90, 0]), Some("minecraft:gold_block"));
    assert_eq!(server.block_at([0, 130, 0]), Some("minecraft:gold_block"));
    assert_eq!(server.block_at([0, 150, 0]), Some("minecraft:air"));
}

const CAUSES_PLUGIN: &str = r#"use meow::*;

#[derive(Default)]
struct Causes(Vec<String>);

#[event]
fn hurt(cause: String, log: &mut Causes) -> Answer {
    log.0.push(format!("hurt:{cause}"));
    allow()
}

#[event]
fn was_hurt(cause: String, log: &mut Causes) {
    log.0.push(format!("was_hurt:{cause}"));
}

#[event]
fn death(cause: String, log: &mut Causes) {
    log.0.push(format!("death:{cause}"));
}

#[command("Ignites player")]
fn burn_me(player: Player) {
    player.ignite(40);
}

#[command("Reports causes")]
fn cause_log(log: &mut Causes) -> String {
    log.0.join(",")
}
"#;

fn causes_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("causes_plugin", CAUSES_PLUGIN), "causes_plugin"))
}

#[test]
fn hurt_was_hurt_and_death_report_snake_case_cause() {
    let mut server = server(GameMode::Survival, [plugin("causes", causes_plugin())]);
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.tick();

    server.fall(ana, 5.0);
    server.tick();
    server.ticks(15);
    server.attack(ben, ana);
    server.tick();
    server.ticks(15);
    assert!(server.run(ana, "/burn-me").is_empty());
    server.ticks(25);
    server.console("kill Ana");
    server.tick();

    assert_eq!(
        server.run(ana, "/cause-log"),
        ["hurt:fall,was_hurt:fall,hurt:attack,was_hurt:attack,hurt:fire,was_hurt:fire,death:other"]
    );
}

#[test]
fn demo_plugin_runs_new_and_existing_features() {
    let demo = build(
        &written("demo_example", include_str!("../examples/demo/src/lib.rs")),
        "demo_example",
    );
    let mut server = server(GameMode::Survival, [plugin("demo", &demo)]);
    let ana = server.join("Ana");
    server.tick();
    server.messages(ana);
    server.packets(ana);

    assert!(server.run(ana, "/demo rain").is_empty());
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::WorldEvent(event) if event.event == WORLD_EVENT_START_RAIN
    )));

    assert!(server.run(ana, "/demo armour").is_empty());
    assert_eq!(
        server
            .level()
            .item_name(&server.player(ana).unwrap().inventory().armour()[0].stack),
        Some("minecraft:leather_helmet")
    );

    assert!(server.run(ana, "/demo compass").is_empty());
    assert!(
        server
            .packets(ana)
            .iter()
            .any(|packet| matches!(packet, GamePacket::SetSpawnPosition(_)))
    );

    server.ticks(60);
    assert!(server.run(ana, "/demo nojump").is_empty());
    assert!(
        server
            .packets(ana)
            .contains(&GamePacket::InputLocks(INPUT_LOCK_JUMP))
    );

    assert!(server.run(ana, "/demo npc").is_empty());
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::AddPlayer(actor) if actor.name == "Shop"
    )));
    server.click_player(ana, FIRST_DISPLAY_ID);
    server.tick();
    assert_eq!(server.messages(ana), ["You clicked it"]);

    assert!(server.run(ana, "/demo firework").is_empty());
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::AddActor(actor) if actor.kind == "minecraft:fireworks_rocket"
    )));

    server.ticks(60);
    assert!(server.run(ana, "/demo dust").is_empty());
    assert_eq!(server.messages(ana), ["Red, green and blue dust"]);

    assert!(server.run(ana, "/demo coins").is_empty());
    server.tick();
    assert_eq!(server.messages(ana), ["5 coins, saved"]);

    assert!(server.run(ana, "/demo zoom").is_empty());
    server.tick();
    assert!(server.packets(ana).iter().any(|packet| matches!(
        packet,
        GamePacket::CameraInstruction(ins) if ins.field_of_view.is_some()
    )));

    server.ticks(60);
    assert!(server.run(ana, "/demo copy").is_empty());
    assert_eq!(server.messages(ana), ["Copied 12 blocks to the east"]);

    assert!(server.run(ana, "/demo face").is_empty());
    server.tick();
    assert_eq!(server.player(ana).unwrap().rotation()[1], 90.0);
}

const COPIER: &str = r#"use meow::*;

#[command("Copies the same corner again and again")]
fn copy_a_lot() -> String {
    let copies = (0..100).filter_map(|_| Building::copy([0, 64, 0], [15, 79, 15]));
    copies.map(Building::forget).count().to_string()
}
"#;

#[test]
fn copying_buildings_counts_as_filling_blocks() {
    let copier = build(&written("copier", COPIER), "copier");
    let mut server = server(GameMode::Survival, [plugin("copier", &copier)]);
    let ana = server.join("Ana");
    server.tick();
    assert_eq!(server.run(ana, "/copy-a-lot"), ["64"]);
    server.tick();
    assert_eq!(server.run(ana, "/copy-a-lot"), ["64"]);
}

struct PluginFolder(PathBuf);

impl PluginFolder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("meow-plugins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn plugins(&self) -> PathBuf {
        self.0.join("plugins")
    }

    fn options(&self) -> PathBuf {
        self.0.join("plugin_data")
    }

    fn write(&self, file: &str, bytes: &[u8]) {
        let plugins = self.plugins();
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(plugins.join(file), bytes).unwrap();
    }
}

impl Drop for PluginFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_empty_file_in_plugins_says_it_is_not_a_plugin() {
    let folder = PluginFolder::new("empty");
    folder.write("empty.wasm", b"");
    let start_err = read_plugins(&folder.plugins(), &folder.options())
        .err()
        .unwrap()
        .to_string();
    let reload_err = reload_plugins(&folder.plugins(), &folder.options(), &Plugins::default())
        .err()
        .unwrap()
        .to_string();
    assert!(start_err.contains("empty.wasm"), "{start_err}");
    assert!(
        start_err.contains("it is not a plugin: the file is empty"),
        "{start_err}"
    );
    assert_eq!(reload_err, start_err);
}

#[test]
fn a_non_wasm_file_in_plugins_says_it_is_not_a_plugin() {
    let folder = PluginFolder::new("non-wasm");
    folder.write("notes.wasm", b"not a plugin");
    let start_err = read_plugins(&folder.plugins(), &folder.options())
        .err()
        .unwrap()
        .to_string();
    let reload_err = reload_plugins(&folder.plugins(), &folder.options(), &Plugins::default())
        .err()
        .unwrap()
        .to_string();
    assert!(start_err.contains("notes.wasm"), "{start_err}");
    assert!(
        start_err.contains("it is not a plugin: the file is not WebAssembly"),
        "{start_err}"
    );
    assert_eq!(reload_err, start_err);
}

#[test]
fn a_foreign_wasm_file_in_plugins_says_it_is_not_a_plugin() {
    let folder = PluginFolder::new("foreign");
    let code = wat::parse_str(
        r#"(module (func (export "add") (param i32 i32) (result i32)
            (i32.add (local.get 0) (local.get 1))))"#,
    )
    .unwrap();
    folder.write("foreign.wasm", &code);
    let start_err = read_plugins(&folder.plugins(), &folder.options())
        .err()
        .unwrap()
        .to_string();
    let reload_err = reload_plugins(&folder.plugins(), &folder.options(), &Plugins::default())
        .err()
        .unwrap()
        .to_string();
    assert!(start_err.contains("foreign.wasm"), "{start_err}");
    assert!(
        start_err.contains("it is not a plugin: the file was not made with meow"),
        "{start_err}"
    );
    assert_eq!(reload_err, start_err);
}

const DECORATOR: &str = r#"use meow::*;

#[command("Changes what players see and how they fight")]
fn decorate(player: Player) {
    set_combat(Combat::new().delay(3));
    show_health_below_names("HP");
    show_scores_in_list("Duels won");
    player.sidebar("Match", ["Red 1"]);
    player.show_boss_bar(&BossBar::new("Match"));
    player.set_name_tag("Champion");
    player.set_list_name("Champion");
    player.set_text_below_name("Red");
}

#[command("Hides the boards")]
fn hide_boards() {
    hide_health_below_names();
    hide_scores_in_list();
}

#[command("Fails")]
fn break_down() {
    panic!("broken");
}
"#;

const REFEREE: &str = r#"use meow::*;

#[command("Sets other rules")]
fn referee(player: Player) {
    set_combat(Combat::new().delay(7));
    show_health_below_names("Hearts");
    player.sidebar("Round", ["Two"]);
    player.show_boss_bar(&BossBar::new("Round"));
    player.set_name_tag("Finalist");
    player.set_list_name("Finalist");
    player.set_text_below_name("Blue");
}
"#;

static DECORATORS: Mutex<Vec<Plugin>> = Mutex::new(Vec::new());

fn change_decorators(plugins: Vec<Plugin>) {
    *DECORATORS.lock().unwrap_or_else(PoisonError::into_inner) = plugins;
}

struct DecoratorFolder;

impl Module for DecoratorFolder {
    type Player = ();

    fn prepare(setup: &mut Setup) -> Result<(), SetupError> {
        setup.options_from(|| {
            let plugins = DECORATORS.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(plugins.iter().cloned().collect::<Plugins>())
        })
    }
}

fn hidden_objectives(packets: &[GamePacket]) -> Vec<&str> {
    let removed = packets.iter().filter_map(|packet| match packet {
        GamePacket::RemoveObjective(objective) => Some(*objective),
        _ => None,
    });
    let mut removed: Vec<&str> = removed.collect();
    removed.sort_unstable();
    removed
}

#[test]
fn a_plugin_that_goes_away_leaves_no_rules_boards_or_names() {
    let decorator = build(&written("decorator", DECORATOR), "decorator");
    let referee = build(&written("referee", REFEREE), "referee");
    let both = || vec![plugin("decorator", &decorator), plugin("referee", &referee)];
    change_decorators(both());
    let modules = Plugins::default().add_to(Modules::default().with(|| DecoratorFolder));
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.ticks(5);
    server.packets(ana);

    assert!(server.run(ana, "/decorate").is_empty());
    server.ticks(2);
    let rules = server.level().combat();
    assert!(rules.is_some());
    server.packets(ana);
    assert!(server.run(ana, "/hide-boards").is_empty());
    server.ticks(2);
    let boards = ["meow_health", "meow_list"];
    assert_eq!(hidden_objectives(&server.packets(ana)), boards);
    assert_eq!(server.level().combat(), rules);

    let all = ["meow", "meow_health", "meow_list"];
    let _ = server.run(ana, "/decorate");
    server.ticks(60);
    server.packets(ana);
    let _ = server.run(ana, "/break-down");
    server.ticks(2);
    assert_eq!(hidden_objectives(&server.packets(ana)), all);
    assert_eq!(server.level().combat(), None);

    let _ = server.run(ana, "/decorate");
    server.ticks(60);
    let _ = server.run(ana, "/referee");
    server.ticks(2);
    let rules = server.level().combat();
    let ben = server.join("Ben");
    server.ticks(20);
    server.packets(ana);
    server.packets(ben);
    let new_names = |packets: &[GamePacket]| {
        let is_name = |packet: &&GamePacket| {
            matches!(packet, GamePacket::PlayerList(_))
                || matches!(packet, GamePacket::SetActorData(data) if data.runtime_id == ana)
        };
        packets.iter().filter(is_name).count()
    };
    change_decorators(vec![plugin("referee", &referee)]);
    assert!(server.reload_options().is_ok());
    server.ticks(2);
    let packets = server.packets(ana);
    assert_eq!(hidden_objectives(&packets), ["meow_list"]);
    let title = |server: &TestServer| {
        let sidebar = server.player(ana).unwrap().sidebar();
        sidebar.map(|sidebar| sidebar.title().to_owned())
    };
    assert_eq!(title(&server).as_deref(), Some("Round"));
    assert!(server.player(ana).unwrap().boss_bar().is_some());
    assert_eq!(new_names(&server.packets(ben)), 0);
    assert_eq!(server.level().combat(), rules);

    change_decorators(Vec::new());
    assert!(server.reload_options().is_ok());
    server.ticks(2);
    assert_eq!(
        hidden_objectives(&server.packets(ana)),
        ["meow", "meow_health"]
    );
    assert_eq!(title(&server), None);
    assert!(server.player(ana).unwrap().boss_bar().is_none());
    assert_eq!(new_names(&server.packets(ben)), 2);
    assert_eq!(server.level().combat(), None);
}

const FILE_OWNER: &str = r##"use std::collections::BTreeMap;
use meow::*;

static KITS: Config = config_from("kits.yml", "# Kits of the arena\nred:\n  size: 2\n");
static SPOTS: Config = config("spots");
static WRONG: Config = config("Wrong.txt");

#[command("Adds one to a size")]
fn grow(team: String) -> String {
    let path = format!("{team}.size");
    let size = KITS.get::<i32>(&path).unwrap_or(0) + 1;
    KITS.set(&path, size);
    let now: i32 = KITS.get(&path).unwrap_or(-1);
    format!("{now} {:?}", KITS.names(""))
}

#[command("Keeps every kind of value")]
fn mark(player: Player) -> String {
    SPOTS.set("last.place", player.position());
    SPOTS.set("last.name", player.name());
    SPOTS.set("chance", 0.1_f32);
    SPOTS.set("open", true);
    SPOTS.set("items", vec!["bow", "arrow"]);
    SPOTS.set("prices", BTreeMap::from([("bow", 5_u32)]));
    SPOTS.set("old", 1);
    SPOTS.remove("old");
    WRONG.set("a", 1);
    let place: Option<Position> = SPOTS.get("last.place");
    let items: Vec<String> = SPOTS.get("items").unwrap_or_default();
    let prices: BTreeMap<String, u32> = SPOTS.get("prices").unwrap_or_default();
    let chance: Option<f32> = SPOTS.get("chance");
    let wrong: Option<i32> = SPOTS.get("last.name");
    format!(
        "{} {items:?} {prices:?} {chance:?} {wrong:?} {} {} {}",
        place.is_some() && place == player.position(),
        SPOTS.has("open"),
        SPOTS.has("old"),
        WRONG.has("a"),
    )
}

#[event]
fn chat(message: String) -> Answer {
    SPOTS.set("said", &message);
    allow_if(SPOTS.get("said") == Some(message))
}
"##;

#[test]
fn a_plugin_keeps_its_own_files_and_every_world_sees_them() {
    let folder = PluginFolder::new("configs");
    folder.write(
        "keeper.wasm",
        &build(&written("keeper", FILE_OWNER), "keeper"),
    );
    let opened = read_plugins(&folder.plugins(), &folder.options()).unwrap();
    let configs = opened.configs().clone();
    let mut world = server(GameMode::Creative, opened.iter().cloned());
    let mut other = server(GameMode::Creative, opened.iter().cloned());
    let (ana, luis) = (world.join("Ana"), other.join("Luis"));
    assert_eq!(world.run(ana, "/grow red"), ["3 [\"red\"]"]);
    assert_eq!(other.run(luis, "/grow red"), ["4 [\"red\"]"]);
    assert_eq!(world.run(ana, "/grow blue"), ["1 [\"red\", \"blue\"]"]);
    assert_eq!(
        world.run(ana, "/mark"),
        [r#"true ["bow", "arrow"] {"bow": 5} Some(0.1) None true false false"#]
    );
    world.messages(ana);
    world.say(ana, "hello");
    assert!(
        world
            .messages(ana)
            .iter()
            .any(|text| text.contains("hello"))
    );

    let unsaved = configs.unsaved();
    let files: Vec<&str> = unsaved.iter().map(|it| it.file.name.as_str()).collect();
    assert_eq!(files, ["kits.yml", "spots.toml"]);
    let own = folder.options().join("keeper");
    std::fs::create_dir_all(&own).unwrap();
    for config in &unsaved {
        std::fs::write(own.join(&config.file.name), config.text().unwrap()).unwrap();
        configs.mark_saved(config);
    }
    let spots = std::fs::read_to_string(own.join("spots.toml")).unwrap();
    assert!(spots.contains("chance = 0.1\n"), "{spots}");

    std::fs::write(own.join("kits.yml"), "red:\n  size: 40\n").unwrap();
    let reloaded = reload_plugins(&folder.plugins(), &folder.options(), &opened).unwrap();
    assert_eq!(reloaded.iter().count(), 1);
    assert_eq!(world.run(ana, "/grow red"), ["41 [\"red\"]"]);

    std::fs::write(own.join("spots.toml"), "chance = ").unwrap();
    let refused = reload_plugins(&folder.plugins(), &folder.options(), &opened);
    let told = refused.err().unwrap().to_string();
    assert!(told.contains("spots.toml"), "{told}");
    assert_eq!(world.run(ana, "/grow red"), ["42 [\"red\"]"]);
}

const CHOOSER: &str = r##"use meow::*;

#[derive(Choice, Debug)]
enum Order {
    TeamRed,
    Blue,
    Off,
}

mod shop {
    #[derive(meow::Choice, Debug)]
    pub enum Order {
        Open,
        Close,
    }
}

#[command("Joins a team")]
fn team(order: Order, is_quiet: Option<bool>) -> String {
    format!("{order:?} {is_quiet:?}")
}

#[command("Opens the shop")]
fn my_shop(order: Option<shop::Order>) -> String {
    format!("{order:?}")
}
"##;

#[test]
fn the_game_completes_the_choices_of_a_plugin() {
    let code = build(&written("chooser", CHOOSER), "chooser");
    let mut server = server(GameMode::Creative, [plugin("chooser", &code)]);
    let ana = server.join("Ana");
    let told = server
        .packets(ana)
        .into_iter()
        .find_map(|packet| match packet {
            GamePacket::AvailableCommands(commands) => Some(commands),
            _ => None,
        });
    let commands = told.unwrap();
    let kind = |command: &str| {
        let command = commands.iter().find(|it| it.name == command).unwrap();
        command.overloads[0][0].kind.clone()
    };
    let choices = |name: &str, values: &[&str]| CommandParameterType::OneOf {
        name: name.to_owned(),
        values: values.iter().map(|value| (*value).to_owned()).collect(),
    };
    assert_eq!(
        kind("team"),
        choices("team-order", &["team_red", "blue", "off"])
    );
    assert_eq!(
        kind("my-shop"),
        choices("my-shop-order", &["open", "close"])
    );

    assert_eq!(
        server.run(ana, "/team team_red true"),
        ["TeamRed Some(true)"]
    );
    assert_eq!(server.run(ana, "/team BLUE"), ["Blue None"]);
    assert_eq!(server.run(ana, "/my-shop close"), ["Some(Close)"]);
    assert_eq!(server.run(ana, "/my-shop"), ["None"]);
    let refused = server.run(ana, "/team green");
    assert!(!refused.concat().contains("Some"), "{refused:?}");
}

#[test]
fn plugins_receive_only_valid_form_answers() {
    let section = include_str!("../docs/plugins.md")
        .split_once("## Ask a player for match settings")
        .unwrap()
        .1;
    let source = section
        .split_once("```rust")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let path = written("lantern_form", source);
    let code = build(&path, "lantern_form");
    let mut server = server(GameMode::Survival, [plugin("lantern", &code)]);
    let ana = server.join("Ana");
    let oversized = format!(r#"["{}",3,true,1]"#, "a".repeat(1025));
    for answer in [
        "[]",
        "[0,3,true,1]",
        "[\"A\",2,true,1]",
        "[\"A\",7,true,1]",
        "[\"A\",3,0,1]",
        "[\"A\",3,true,2]",
        &oversized,
    ] {
        server.run(ana, "/lantern-race");
        assert_eq!(server.form(ana).unwrap()["type"], "custom_form");
        server.answer_form(ana, answer);
        assert!(
            server
                .messages(ana)
                .iter()
                .all(|text| !text.contains("laps"))
        );
    }
    server.run(ana, "/lantern-race");
    server.answer_form(ana, "[\"A\",3,true,1]");
    assert!(
        server
            .messages(ana)
            .iter()
            .any(|text| text.contains("A: 3 laps, night: true, trail: 1"))
    );
}

#[test]
fn plugins_can_close_another_open_form() {
    let source = r#"
use meow::*;

#[command("Opens a form")]
fn waiting(player: Player) {
    player.show_menu(Menu::new("Ready?").button("Yes", |who: Player| who.message("Ready")));
}

#[command("Closes forms")]
fn dismiss(player: Player) {
    player.close_forms();
}
"#;
    let path = written("dismiss_form", source);
    let code = build(&path, "dismiss_form");
    let mut server = server(GameMode::Survival, [plugin("dismiss", &code)]);
    let ana = server.join("Ana");
    server.run(ana, "/waiting");
    assert!(server.form(ana).is_some());
    server.run(ana, "/dismiss");
    assert!(server.form(ana).is_none());
    assert!(server.packets(ana).contains(&GamePacket::CloseForms));
    assert!(!server.press_button(ana, "Yes"));
    assert!(!server.messages(ana).iter().any(|text| text == "Ready"));
}

#[test]
fn plugin_item_lore_reaches_the_inventory() {
    let section = include_str!("../docs/plugins.md")
        .split_once("## Add item descriptions")
        .unwrap()
        .1;
    let source = section
        .split_once("```rust")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let path = written("trail_lore", source);
    let code = build(&path, "trail_lore");
    let mut server = server(GameMode::Survival, [plugin("lore", &code)]);
    let ana = server.join("Ana");
    server.run(ana, "/trail-guide");
    let stack = server.player(ana).unwrap().inventory().held().unwrap();
    assert_eq!(
        stack.lore_lines().collect::<Vec<_>>(),
        ["Follow the markers.", "Finish at the bridge."]
    );
}

#[test]
fn plugin_item_locks_stop_drops_and_respect_slot_moves() {
    let section = include_str!("../docs/plugins.md")
        .split_once("## Keep kit items in the inventory")
        .unwrap()
        .1;
    let source = section
        .split_once("```rust")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let code = build(&written("race_lock", source), "race_lock");
    let mut server = server(GameMode::Survival, [plugin("lock", &code)]);
    let ana = server.join("Ana");
    server.run(ana, "/race-kit");
    assert_eq!(
        server
            .player(ana)
            .unwrap()
            .inventory()
            .held()
            .unwrap()
            .lock_mode(),
        Some(meow_protocol::ItemLock::Slot)
    );
    server.drop_held(ana);
    assert!(server.player(ana).unwrap().inventory().held().is_some());
    for (slot, allowed) in [(0, false), (1, true)] {
        let source = server.inventory_slot(ana, slot);
        let destination = server.inventory_slot(ana, 2);
        assert_eq!(
            server.move_items(
                ana,
                vec![StackAction::Swap {
                    source,
                    destination
                }]
            ),
            allowed
        );
    }
    server.console("fill 2 65 3 2 65 3 stone");
    assert!(server.hold(ana, "frame", 1));
    server.click_face(ana, [2, 65, 3], 2);
    server.ticks(20);
    assert!(server.level().world().block_data([2, 65, 2]).is_some());
    server.select(ana, 0);
    server.click_face(ana, [2, 65, 2], 2);
    assert!(server.level().framed_item([2, 65, 2]).is_none());
    assert!(server.player(ana).unwrap().inventory().held().is_some());
}

#[test]
fn adventure_items_allow_only_the_blocks_listed_by_the_plugin() {
    let section = include_str!("../docs/plugins.md")
        .split_once("## Give tools for an adventure course")
        .unwrap()
        .1;
    let source = section
        .split_once("```rust")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let code = build(&written("bridge_kit", source), "bridge_kit");
    let mut server = server(GameMode::Survival, [plugin("bridge", &code)]);
    let ana = server.join("Ana");
    let dirt = [2, 63, 1];
    let stone = [3, 63, 1];
    server.console("fill 2 63 1 2 63 1 dirt");
    server.console("fill 3 63 1 3 63 1 stone");
    server.run(ana, "/bridge-kit");
    for position in [stone, dirt] {
        server.break_block(ana, position);
        for _ in 0..20 {
            server.tick();
            server.input(ana, |_| {});
        }
        server.input(ana, |input| {
            input.block_actions.push(BlockAction {
                action: BLOCK_ACTION_PREDICT_DESTROY,
                position,
                face: 1,
            });
        });
    }
    assert_eq!(server.block_at(stone), Some("minecraft:stone"));
    assert_eq!(server.block_at(dirt), Some("minecraft:air"));
    server.console("fill 2 63 1 2 63 1 dirt");
    server.select(ana, 1);
    server.click_block(ana, dirt);
    server.click_block(ana, stone);
    assert_eq!(server.block_at([2, 64, 1]), Some("minecraft:air"));
    assert_eq!(server.block_at([3, 64, 1]), Some("minecraft:oak_planks"));
}

#[test]
fn plugins_can_switch_off_natural_healing_and_restore_it() {
    let section = include_str!("../docs/plugins.md")
        .split_once("## Switch natural healing off or back on")
        .unwrap()
        .1;
    let source = section
        .split_once("```rust")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let source = format!(
        "{source}{}",
        r#"
#[command("Lose health")]
fn lose_health(player: Player) {
    player.hurt(6.0);
}
"#
    );
    let code = build(&written("race_healing", &source), "race_healing");
    let mut server = server(GameMode::Survival, [plugin("healing", &code)]);
    let ana = server.join("Ana");
    server.run(ana, "/race-healing false");
    server.run(ana, "/lose-health");
    let session = server.player(ana).unwrap();
    let hurt = session.health();
    assert!(hurt < session.max_health());
    assert!(!session.is_hunger_paused());
    server.ticks(100);
    assert_eq!(server.player(ana).unwrap().health(), hurt);
    server.run(ana, "/race-healing true");
    server.ticks(100);
    assert!(server.player(ana).unwrap().health() > hurt);
}

#[test]
fn plugins_can_read_the_latest_input_mode() {
    let section = include_str!("../docs/plugins.md")
        .split_once("## Pick a control hint")
        .unwrap()
        .1;
    let source = section
        .split_once("```rust")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let code = build(&written("steer_hint", source), "steer_hint");
    let mut server = server(GameMode::Survival, [plugin("input", &code)]);
    let ana = server.join("Ana");
    assert_eq!(server.run(ana, "/steer-hint"), ["Look at the marker"]);
    server.input(ana, |input| {
        input.input_mode = Some(meow_protocol::InputMode::Touch)
    });
    assert_eq!(server.run(ana, "/steer-hint"), ["Tap the marker"]);
    server.input(ana, |input| {
        input.input_mode = Some(meow_protocol::InputMode::Controller)
    });
    assert_eq!(
        server.run(ana, "/steer-hint"),
        ["Aim at the marker with the right stick"]
    );
    let controls = meow_protocol::client_controls(br#"{"DeviceOS":13,"CurrentInputMode":2}"#);
    assert_eq!(
        controls.platform,
        Some(meow_protocol::DevicePlatform::Console)
    );
    assert_eq!(controls.input, Some(meow_protocol::InputMode::Touch));
}

#[test]
fn fog_goes_only_to_the_player_and_can_be_cleared() {
    let section = include_str!("../docs/plugins.md")
        .split_once("## Change the fog for one player")
        .unwrap()
        .1;
    let source = section
        .split_once("```rust")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let code = build(&written("mist_fog", source), "mist_fog");
    let mut server = server(GameMode::Survival, [plugin("fog", &code)]);
    let ana = server.join("Ana");
    let ben = server.join("Ben");
    server.run(ana, "/mist true");
    let fog = GamePacket::PlayerFog(vec!["minecraft:fog_ocean".to_owned()]);
    let mut encoded = bytes::BytesMut::new();
    fog.encode(&mut encoded).unwrap();
    assert_eq!(&encoded[..4], &[0xa0, 1, 1, 19]);
    assert!(server.packets(ana).contains(&fog));
    assert!(!server.packets(ben).contains(&fog));
    server.run(ana, "/mist false");
    assert!(server.packets(ana).contains(&GamePacket::PlayerFog(vec![])));
}

#[test]
fn plugins_can_send_new_effects_and_temporary_health_boost() {
    let section = include_str!("../docs/plugins.md")
        .split_once("## Use effects in a floating maze")
        .unwrap()
        .1;
    let source = section
        .split_once("```rust")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let code = build(&written("maze_effects", source), "maze_effects");
    let mut server = server(GameMode::Survival, [plugin("maze", &code)]);
    let ana = server.join("Ana");
    server.run(ana, "/floating-maze");
    assert_eq!(server.player(ana).unwrap().max_health(), 28.0);
    let packets = server.packets(ana);
    for (id, particles) in [(21, true), (24, true), (30, false)] {
        assert!(
            packets
                .iter()
                .any(|packet| matches!(packet, GamePacket::MobEffect(effect)
            if effect.effect == id && effect.has_particles == particles))
        );
    }
    server.ticks(121);
    assert_eq!(server.player(ana).unwrap().max_health(), 20.0);
}

const MOTION_PLUGIN: &str = r#"use meow::*;

#[event]
fn join(player: Player) {
    player.set_armour(Armour::Chest, "elytra");
}

#[event]
fn sprint(player: Player, is_sprinting: bool) {
    player.message(format!("sprint:{is_sprinting}"));
}

#[event]
fn swim(player: Player, is_swimming: bool) {
    player.message(format!("swim:{is_swimming}"));
}

#[event]
fn glide(player: Player, is_gliding: bool) {
    player.message(format!("glide:{is_gliding}"));
}

#[event]
fn fly(player: Player, is_flying: bool) {
    player.message(format!("fly:{is_flying}"));
}

#[event]
fn change_mode(player: Player, mode: GameMode) {
    player.message(format!("mode:{mode:?}"));
}

#[event]
fn open_container(player: Player, block: Block) {
    player.message(format!("open:{}:{:?}", block.name(), block.position()));
}

#[event]
fn close_container(player: Player, block: Block) {
    player.message(format!("close:{}:{:?}", block.name(), block.position()));
}
"#;

fn motion_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("motion_plugin", MOTION_PLUGIN), "motion_plugin"))
}

#[test]
fn a_plugin_hears_how_players_move_their_mode_and_their_chests() {
    let mut server = server(GameMode::Survival, [plugin("motion", motion_plugin())]);
    let ana = server.join("Ana");
    server.console("fill 2 64 0 2 64 0 chest");
    server.ticks(2);
    server.messages(ana);

    for (start, stop, name) in [
        (INPUT_START_SPRINTING, INPUT_STOP_SPRINTING, "sprint"),
        (INPUT_START_SWIMMING, INPUT_STOP_SWIMMING, "swim"),
        (INPUT_START_GLIDING, INPUT_STOP_GLIDING, "glide"),
    ] {
        server.press(ana, start);
        server.press(ana, stop);
        server.tick();
        assert_eq!(
            server.messages(ana),
            [format!("{name}:true"), format!("{name}:false")]
        );
    }

    server.press(ana, INPUT_START_FLYING);
    server.tick();
    assert!(server.messages(ana).is_empty());

    server.console("gamemode creative Ana");
    server.tick();
    let told = server.messages(ana);
    assert!(told.contains(&"mode:Creative".to_owned()), "{told:?}");
    server.press(ana, INPUT_START_FLYING);
    server.press(ana, INPUT_STOP_FLYING);
    server.tick();
    assert_eq!(server.messages(ana), ["fly:true", "fly:false"]);

    server.packets(ana);
    server.click_block(ana, [2, 64, 0]);
    server.tick();
    let packets = server.packets(ana);
    let window = packets
        .iter()
        .find_map(|packet| match packet {
            GamePacket::ContainerOpen(open) => Some(open.window),
            _ => None,
        })
        .unwrap();
    assert!(packets.iter().any(|packet| matches!(
        packet,
        GamePacket::Text(Text::System(said)) if said == "open:chest:[2, 64, 0]"
    )));
    server.send(
        ana,
        GamePacket::ContainerClose(ContainerClose {
            window,
            container_type: 0,
            server_side: false,
        }),
    );
    server.tick();
    assert_eq!(server.messages(ana), ["close:chest:[2, 64, 0]"]);
}

const GUARD_PLUGIN: &str = r#"use meow::*;

#[command("Goes home")]
fn home() -> &'static str {
    "home"
}

#[event]
fn run_command(player: Player, line: String) -> Answer {
    if line.starts_with("home") && player.is_sneaking() {
        return deny("not now");
    }
    allow()
}

#[event]
fn throw_projectile(player: Player, projectile: String) -> Answer {
    if player.is_sneaking() {
        return deny(format!("no {projectile}"));
    }
    allow()
}

#[event]
fn explosion(position: Position, power: f32) -> Answer {
    allow_if(power < 1.0 || position.x > 20.0)
}

#[event]
fn place_block(block: Block) -> Answer {
    allow_if(block.name() != "flowing_lava" && block.name() != "lava")
}
"#;

fn guard_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("guard_plugin", GUARD_PLUGIN), "guard_plugin"))
}

fn is_snowball(packet: &GamePacket) -> bool {
    matches!(packet, GamePacket::AddActor(actor) if actor.kind == "minecraft:snowball")
}

#[test]
fn a_plugin_refuses_commands_throws_explosions_and_buckets() {
    let mut server = server(GameMode::Survival, [plugin("guard", guard_plugin())]);
    let ana = server.join("Ana");
    server.ticks(2);
    assert_eq!(server.run(ana, "/home"), ["home"]);
    assert!(server.hold(ana, "snowball", 2));
    server.packets(ana);
    server.click_air(ana);
    server.tick();
    assert!(server.packets(ana).iter().any(is_snowball));

    server.press(ana, INPUT_START_SNEAKING);
    server.ticks(60);
    server.messages(ana);
    assert_eq!(server.run(ana, "/home"), ["not now"]);
    server.click_air(ana);
    server.tick();
    let packets = server.packets(ana);
    assert!(!packets.iter().any(is_snowball));
    assert!(packets.iter().any(
        |packet| matches!(packet, GamePacket::Text(Text::System(said)) if said == "no snowball")
    ));
    let left = server.player(ana).unwrap().inventory().held().unwrap();
    assert_eq!(left.count, 1);
    server.press(ana, INPUT_STOP_SNEAKING);
    server.console("gamemode creative Ana");

    for (x, is_kept) in [(5, true), (26, false)] {
        server.console(&format!("tp Ana {} 64 0", x - 3));
        server.walk_to(ana, [if is_kept { 2.0 } else { 23.0 }, 64.0, 0.0]);
        server.console(&format!("fill {x} 64 0 {x} 64 0 tnt"));
        server.ticks(5);
        server.console("clear Ana");
        assert!(server.hold(ana, "flint_and_steel", 1));
        server.click_block(ana, [x, 64, 0]);
        server.ticks(100);
        assert_eq!(server.block_at([x, 64, 0]), Some("minecraft:air"));
        assert_eq!(
            server.block_at([x, 63, 0]) != Some("minecraft:air"),
            is_kept,
            "{x}"
        );
    }

    server.console("tp Ana 0 64 20");
    server.walk_to(ana, [0.0, 64.0, 20.0]);
    server.ticks(5);
    for (bucket, is_poured) in [("lava_bucket", false), ("water_bucket", true)] {
        server.console("clear Ana");
        assert!(server.hold(ana, bucket, 1));
        server.click_block(ana, [2, 63, 20]);
        server.tick();
        assert_eq!(
            server.block_at([2, 64, 20]) != Some("minecraft:air"),
            is_poured
        );
    }
}

const JOURNEY_PLUGIN: &str = r#"use meow::*;

#[event]
fn teleport(player: Player, position: Position) -> Answer {
    if player.is_sneaking() {
        return deny(format!("stay:{}", position.y > 0.0));
    }
    allow()
}

#[event]
fn sleep(player: Player, block: Block) {
    player.message(format!("sleep:{}", block.name()));
}

#[event]
fn wake(player: Player) {
    player.message("wake");
}

#[event]
fn effect_added(player: Player, effect: String, level: u8, ticks: u32) {
    player.message(format!("added:{effect}:{level}:{ticks}"));
}

#[event]
fn effect_ended(player: Player, effect: String) {
    player.message(format!("ended:{effect}"));
}
"#;

fn journey_plugin() -> &'static [u8] {
    static CODE: OnceLock<Vec<u8>> = OnceLock::new();
    CODE.get_or_init(|| build(&written("journey_plugin", JOURNEY_PLUGIN), "journey_plugin"))
}

#[test]
fn a_plugin_hears_pearls_beds_and_effects() {
    let mut server = server(GameMode::Survival, [plugin("journey", journey_plugin())]);
    let ana = server.join("Ana");
    server.ticks(60);
    server.messages(ana);

    for is_sneaking in [true, false] {
        if is_sneaking {
            server.press(ana, INPUT_START_SNEAKING);
        } else {
            server.press(ana, INPUT_STOP_SNEAKING);
        }
        server.console("clear Ana");
        assert!(server.hold(ana, "ender_pearl", 1));
        let before = server.player(ana).unwrap().position();
        server.messages(ana);
        server.click_air(ana);
        server.ticks(100);
        let after = server.player(ana).unwrap().position();
        assert_eq!(before == after, is_sneaking);
        let refusals = server
            .messages(ana)
            .iter()
            .filter(|told| *told == "stay:true")
            .count();
        assert_eq!(refusals, usize::from(is_sneaking));
    }

    server.console("effect Ana speed 2 1");
    server.ticks(2);
    assert_eq!(
        server
            .messages(ana)
            .iter()
            .filter(|told| told.starts_with("added:speed:2:"))
            .count(),
        1
    );
    server.ticks(45);
    assert!(server.messages(ana).contains(&"ended:speed".to_owned()));

    server.console("tp Ana 0 64 0");
    server.walk_to(ana, [0.5, 64.0, 0.5]);
    server.console("time set 14000");
    server.console("clear Ana");
    assert!(server.hold(ana, "bed", 1));
    server.click_block(ana, [2, 63, 1]);
    server.ticks(12);
    server.messages(ana);
    server.click_block(ana, [2, 64, 1]);
    server.ticks(2);
    let told = server.messages(ana);
    assert!(told.contains(&"sleep:bed".to_owned()), "{told:?}");
    server.console("tp Ana 5 64 5");
    server.ticks(2);
    let told = server.messages(ana);
    assert!(told.contains(&"wake".to_owned()), "{told:?}");
}

const GROWTH_PLUGIN: &str = r#"use meow::*;

#[event]
fn healed(player: Player, amount: f32) {
    player.message(format!("healed:{amount:.1}"));
}

#[event]
fn level_changed(player: Player, before: u16, level: u16) {
    player.message(format!("level:{before}:{level}"));
}
"#;

#[test]
fn a_plugin_hears_healing_and_levels() {
    let code = build(&written("growth_plugin", GROWTH_PLUGIN), "growth_plugin");
    let mut server = server(GameMode::Survival, [plugin("growth", &code)]);
    let ana = server.join("Ana");
    server.ticks(60);
    let quiet = server.messages(ana);
    assert!(!quiet.iter().any(|told| told.starts_with("level:")));

    server.console("xp 3L Ana");
    server.console("xp 1 Ana");
    server.console("xp -2L Ana");
    server.fall(ana, 12.0);
    server.ticks(2);
    assert!(server.player(ana).unwrap().health() < 20.0);
    server.console("effect Ana instant_health 1 0");
    server.ticks(2);
    let told = server.messages(ana);
    let heard = |start: &str| {
        let told = told.iter().filter(|told| told.starts_with(start));
        told.cloned().collect::<Vec<_>>()
    };
    assert_eq!(heard("level:"), ["level:0:3", "level:3:1"]);
    assert_eq!(heard("healed:"), ["healed:4.0"]);
}
