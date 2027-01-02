use bytes::BytesMut;
use meow_player::{
    ChatLine, Control, Decision, Level, MAX_DROPPED_ITEMS_PER_CHUNK, Module, Modules, PlayerId,
    PlayerView, Terrain, UNLOAD_INTERVAL_TICKS, Zone,
};
use meow_protocol::{GameMode, GamePacket};
use meow_testing::{GROUND, TestServer};

const FIRE: [i32; 3] = [2, GROUND + 1, 2];
const EMPTY_FIRE: [i32; 3] = [3, GROUND + 1, 2];

struct Camp;

impl Module for Camp {
    type Player = ();

    fn may_use(
        &mut self,
        player: &mut PlayerView<'_, ()>,
        _: &Terrain<'_>,
        position: [i32; 3],
    ) -> Decision {
        Decision::allow_if(player.profile.name != "Leo" || position != FIRE, "closed")
    }

    fn said(&mut self, level: &mut Control<'_, Self>, id: PlayerId, line: &ChatLine) {
        if line.message == "copy" {
            let copy = level.open_copy("world").unwrap();
            assert!(level.player(id).unwrap().send_to(&copy));
        }
        if line.message == "crowd" {
            let sword = level.item("iron_sword", 1).unwrap();
            for _ in 0..MAX_DROPPED_ITEMS_PER_CHUNK {
                level.drop_item(FIRE, sword.clone());
            }
        }
        if line.message == "paste" {
            let structure = level
                .capture(Zone::between(EMPTY_FIRE, EMPTY_FIRE))
                .unwrap();
            level
                .paste(structure, FIRE, |_, _, result| result.unwrap())
                .unwrap();
        }
    }
}

fn setup(mode: GameMode, block: &str) -> (TestServer, PlayerId, PlayerId) {
    let mut server = TestServer::new(mode).unwrap();
    server
        .add_template("world", mode, Modules::default().with(|| Camp))
        .unwrap();
    server.start();
    let ana = server.join("Ana");
    let leo = server.join("Leo");
    server.ticks(25);
    let [x, y, z] = FIRE;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} {block}"));
    (server, ana, leo)
}

fn slots(level: &Level) -> usize {
    let data = level.world().block_data(FIRE);
    ["Item1", "Item2", "Item3", "Item4"]
        .into_iter()
        .filter(|slot| data.is_some_and(|data| data.get(slot).is_some()))
        .count()
}

fn dropped(level: &Level, name: &str) -> u16 {
    level
        .dropped_items()
        .iter()
        .map(|(_, item)| item.stack())
        .filter(|stack| level.item_name(stack) == Some(name))
        .map(|item| item.count)
        .sum()
}

fn click(server: &mut TestServer, id: PlayerId) {
    server.click_block(id, FIRE);
    server.ticks(3);
}

fn update_bytes(server: &mut TestServer, id: PlayerId) -> usize {
    let mut bytes = BytesMut::new();
    for packet in server.packets(id) {
        if matches!(
            packet,
            GamePacket::BlockActorData(_)
                | GamePacket::UpdateBlock(_)
                | GamePacket::InventorySlot(_)
                | GamePacket::InventoryContent(_)
                | GamePacket::AddItemActor(_)
        ) {
            packet.encode(&mut bytes).unwrap();
        }
    }
    bytes.len()
}

#[test]
fn both_campfires_cook_four_foods_on_their_own_timers() {
    for block in ["campfire", "soul_campfire"] {
        let (mut server, ana, leo) = setup(GameMode::Survival, block);
        assert!(server.hold(leo, "beef", 1));
        click(&mut server, leo);
        assert_eq!(slots(server.level()), 0);
        assert!(server.hold(ana, "beef", 5));
        server.ticks(3);
        server.packets(ana);
        server.packets(leo);
        click(&mut server, ana);
        println!(
            "{block} insertion author {} viewer {}",
            update_bytes(&mut server, ana),
            update_bytes(&mut server, leo)
        );
        assert_eq!(slots(server.level()), 1);
        server.ticks(30);
        for _ in 0..4 {
            click(&mut server, ana);
        }
        assert_eq!(slots(server.level()), 4);
        assert_eq!(
            server
                .player(ana)
                .unwrap()
                .inventory()
                .held()
                .unwrap()
                .count,
            1
        );
        server.ticks(530);
        assert_eq!(dropped(server.level(), "minecraft:cooked_beef"), 0);
        server.ticks(30);
        assert_eq!(dropped(server.level(), "minecraft:cooked_beef"), 1);
        assert_eq!(slots(server.level()), 3);
        server.ticks(40);
        assert_eq!(dropped(server.level(), "minecraft:cooked_beef"), 4);
        assert_eq!(slots(server.level()), 0);
    }
}

#[test]
fn breaking_a_copy_returns_its_food_once_and_the_original_cooks() {
    let (mut server, ana, _) = setup(GameMode::Creative, "campfire");
    assert!(server.hold(ana, "potato", 1));
    click(&mut server, ana);
    assert_eq!(slots(server.level()), 1);
    assert_eq!(
        server
            .player(ana)
            .unwrap()
            .inventory()
            .held()
            .unwrap()
            .count,
        1
    );
    server.say(ana, "copy");
    server.ticks(20);
    assert_eq!(server.whereabouts(ana), Some("world#1"));
    assert_eq!(slots(server.world("world#1").unwrap()), 1);
    server.break_block(ana, FIRE);
    server.break_block(ana, FIRE);
    server.tick();
    let copy = server.world("world#1").unwrap();
    assert_eq!(slots(copy), 0);
    assert_eq!(dropped(copy, "minecraft:potato"), 1);
    assert_eq!(slots(server.level()), 1);
    server.ticks(610);
    assert_eq!(dropped(server.level(), "minecraft:baked_potato"), 1);
    assert_eq!(
        dropped(server.world("world#1").unwrap(), "minecraft:baked_potato"),
        0
    );
}

#[test]
fn cooking_resumes_from_saved_time_when_the_terrain_returns() {
    let (mut server, ana, leo) = setup(GameMode::Survival, "campfire");
    assert!(server.hold(ana, "beef", 1));
    click(&mut server, ana);
    server.ticks(100);
    server.console("tp Ana 3000 64 3000");
    server.console("tp Leo 3000 64 3000");
    for _ in 0..UNLOAD_INTERVAL_TICKS * 2 {
        server.input(ana, |_| {});
        server.input(leo, |_| {});
        server.tick();
        server.save();
        if server.block_at(FIRE).is_none() {
            break;
        }
    }
    assert_eq!(server.block_at(FIRE), None);
    server.ticks(650);
    let eva = server.join("Eva");
    server.ticks(25);
    let remaining = server
        .level()
        .world()
        .block_data(FIRE)
        .and_then(|data| data.get("ItemTime1"))
        .and_then(meow_nbt::NbtTag::as_i32)
        .unwrap();
    assert!((1..500).contains(&remaining));
    assert!(server.packets(eva).iter().any(|packet| matches!(
        packet, GamePacket::LevelChunk(chunk)
            if chunk.payload.windows(b"Item1".len()).any(|bytes| bytes == b"Item1")
    )));
    assert_eq!(dropped(server.level(), "minecraft:cooked_beef"), 0);
    server.ticks(500);
    assert_eq!(dropped(server.level(), "minecraft:cooked_beef"), 1);
    assert_eq!(slots(server.level()), 0);
}

#[test]
fn pasting_an_empty_campfire_replaces_the_saved_food() {
    let (mut server, ana, _) = setup(GameMode::Survival, "campfire");
    let [x, y, z] = EMPTY_FIRE;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} campfire"));
    assert!(server.hold(ana, "beef", 1));
    click(&mut server, ana);
    assert_eq!(slots(server.level()), 1);
    server.say(ana, "paste");
    server.ticks(20);
    assert_eq!(server.block_at(FIRE), Some("minecraft:campfire"));
    assert_eq!(slots(server.level()), 0);
    server.ticks(600);
    assert_eq!(dropped(server.level(), "minecraft:cooked_beef"), 0);
}

#[test]
fn cooked_food_waits_on_the_fire_until_the_ground_has_room() {
    let (mut server, ana, _) = setup(GameMode::Survival, "campfire");
    assert!(server.hold(ana, "beef", 1));
    click(&mut server, ana);
    assert_eq!(slots(server.level()), 1);
    server.console("tp Ana 40 64 40");
    server.console("tp Leo 40 64 40");
    server.ticks(5);
    server.say(ana, "crowd");
    server.ticks(620);
    assert_eq!(
        dropped(server.level(), "minecraft:iron_sword"),
        u16::try_from(MAX_DROPPED_ITEMS_PER_CHUNK).unwrap()
    );
    assert_eq!(slots(server.level()), 1);
    assert_eq!(dropped(server.level(), "minecraft:cooked_beef"), 0);
    server.ticks(6_000);
    assert_eq!(slots(server.level()), 0);
    assert_eq!(dropped(server.level(), "minecraft:cooked_beef"), 1);
}
