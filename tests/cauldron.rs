use bytes::BytesMut;
use meow_player::{
    ChatLine, Control, Decision, INVENTORY_SLOTS, Level, Module, Modules, PlayerId, PlayerView,
    PropertyValue, Terrain,
};
use meow_protocol::{GameMode, GamePacket};
use meow_testing::{GROUND, TestServer};

const POT: [i32; 3] = [2, GROUND + 1, 2];

struct Well;

impl Module for Well {
    type Player = ();

    fn may_use(
        &mut self,
        player: &mut PlayerView<'_, ()>,
        _: &Terrain<'_>,
        position: [i32; 3],
    ) -> Decision {
        Decision::allow_if(player.profile.name != "Leo" || position != POT, "closed")
    }

    fn said(&mut self, level: &mut Control<'_, Self>, id: PlayerId, line: &ChatLine) {
        if line.message == "copy" {
            let copy = level.open_copy("world").unwrap();
            assert!(level.player(id).unwrap().send_to(&copy));
        }
    }
}

fn setup(mode: GameMode) -> (TestServer, PlayerId, PlayerId) {
    let mut server = TestServer::new(mode).unwrap();
    server
        .add_template("world", mode, Modules::default().with(|| Well))
        .unwrap();
    server.start();
    let ana = server.join("Ana");
    let leo = server.join("Leo");
    server.ticks(25);
    let [x, y, z] = POT;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} cauldron"));
    (server, ana, leo)
}

fn contents(level: &Level, liquid: &str, height: i32) {
    let terrain = level.terrain();
    let state = terrain.properties(terrain.block(POT).unwrap());
    assert_eq!(
        state.get("fill_level"),
        Some(&PropertyValue::Number(height))
    );
    assert_eq!(
        state.get("cauldron_liquid"),
        Some(&PropertyValue::Text(liquid.to_owned()))
    );
}

fn use_item(server: &mut TestServer, id: PlayerId, name: &str, count: u16) {
    let already_held = server
        .player(id)
        .unwrap()
        .inventory()
        .held()
        .is_some_and(|item| {
            server.level().item_name(item) == Some(&format!("minecraft:{name}"))
                && item.count == count
        });
    if !already_held {
        server.console(&format!("clear {}", server.level().name_of(id).unwrap()));
        assert!(server.hold(id, name, count));
    }
    server.click_block(id, POT);
    server.ticks(3);
}

fn held(server: &TestServer, id: PlayerId, name: &str, count: u16) {
    let item = server.player(id).unwrap().inventory().held().unwrap();
    assert_eq!(server.level().item_name(item), Some(name));
    assert_eq!(item.count, count);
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
                | GamePacket::WorldEvent(_)
        ) {
            packet.encode(&mut bytes).unwrap();
        }
    }
    bytes.len()
}

#[test]
fn buckets_round_trip_three_liquids_and_bottles_use_one_third() {
    let (mut server, ana, leo) = setup(GameMode::Survival);
    use_item(&mut server, leo, "water_bucket", 1);
    contents(server.level(), "water", 0);
    held(&server, leo, "minecraft:water_bucket", 1);
    for (liquid, bucket) in [
        ("water", "water_bucket"),
        ("lava", "lava_bucket"),
        ("powder_snow", "powder_snow_bucket"),
    ] {
        assert!(server.hold(ana, bucket, 1));
        server.ticks(3);
        server.packets(ana);
        server.packets(leo);
        server.click_block(ana, POT);
        server.ticks(3);
        println!(
            "{liquid} fill author {} viewer {}",
            update_bytes(&mut server, ana),
            update_bytes(&mut server, leo)
        );
        contents(server.level(), liquid, 6);
        held(&server, ana, "minecraft:bucket", 1);
        use_item(&mut server, ana, "bucket", 1);
        contents(server.level(), "water", 0);
        held(&server, ana, &format!("minecraft:{bucket}"), 1);
    }
    for height in [2, 4, 6] {
        use_item(&mut server, ana, "potion", 1);
        contents(server.level(), "water", height);
        held(&server, ana, "minecraft:glass_bottle", 1);
    }
    for height in [4, 2, 0] {
        use_item(&mut server, ana, "glass_bottle", 1);
        contents(server.level(), "water", height);
        held(&server, ana, "minecraft:potion", 1);
        assert_eq!(
            server
                .player(ana)
                .unwrap()
                .inventory()
                .held()
                .unwrap()
                .metadata,
            0
        );
    }
}

#[test]
fn a_full_inventory_spills_one_result_and_a_copy_has_its_own_level() {
    let (mut server, ana, _) = setup(GameMode::Survival);
    use_item(&mut server, ana, "water_bucket", 1);
    assert!(server.hold(ana, "glass_bottle", 2));
    server.console("give Ana stone 2240");
    assert!(
        (0..INVENTORY_SLOTS).all(|slot| server
            .player(ana)
            .unwrap()
            .inventory()
            .slot(slot)
            .is_some())
    );
    server.click_block(ana, POT);
    server.ticks(3);
    contents(server.level(), "water", 4);
    held(&server, ana, "minecraft:glass_bottle", 1);
    let level = server.level();
    assert_eq!(
        level
            .dropped_items()
            .iter()
            .filter(|(_, item)| level.item_name(item.stack()) == Some("minecraft:potion"))
            .map(|(_, item)| item.stack().count)
            .sum::<u16>(),
        1
    );
    server.say(ana, "copy");
    server.ticks(20);
    assert_eq!(server.whereabouts(ana), Some("world#1"));
    use_item(&mut server, ana, "glass_bottle", 1);
    contents(server.world("world#1").unwrap(), "water", 2);
    contents(server.level(), "water", 4);
}

#[test]
fn creative_exchanges_only_the_liquid_and_unrelated_blocks_can_be_placed() {
    let (mut server, ana, _) = setup(GameMode::Creative);
    use_item(&mut server, ana, "lava_bucket", 1);
    contents(server.level(), "lava", 6);
    held(&server, ana, "minecraft:lava_bucket", 1);
    use_item(&mut server, ana, "bucket", 1);
    contents(server.level(), "water", 0);
    held(&server, ana, "minecraft:bucket", 1);
    use_item(&mut server, ana, "stone", 1);
    assert_eq!(
        server.block_at([POT[0], POT[1] + 1, POT[2]]),
        Some("minecraft:stone")
    );
}
