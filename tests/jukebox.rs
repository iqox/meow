use meow_nbt::NbtTag;
use meow_player::INVENTORY_SLOTS;
use meow_protocol::{GameMode, GamePacket};
use meow_testing::{GROUND, TestServer};

const BOX: [i32; 3] = [2, GROUND + 1, 2];

fn sound(packets: &[GamePacket], name: &str) -> bool {
    packets
        .iter()
        .any(|p| matches!(p, GamePacket::WorldSound(sound) if sound.sound == name))
}

#[test]
fn jukebox_plays_and_ejects_one_disc_for_a_player_with_no_room() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    server.start();
    let ana = server.join("Ana");
    let leo = server.join("Leo");
    server.ticks(5);
    let [x, y, z] = BOX;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} jukebox"));
    assert!(server.hold(ana, "music_disc_cat", 1));
    server.click_face(ana, BOX, 1);
    server.ticks(3);
    assert!(sound(&server.packets(leo), "record.cat"));
    let data = server.level().world().block_data(BOX).unwrap();
    let stored = data.get("RecordItem").unwrap();
    assert_eq!(stored.get("Count").and_then(NbtTag::as_i8), Some(1));
    assert!(server.player(ana).unwrap().inventory().held().is_none());
    server.console("give Ana stone 2304");
    assert!(
        (0..INVENTORY_SLOTS).all(|slot| server
            .player(ana)
            .unwrap()
            .inventory()
            .slot(slot)
            .is_some())
    );
    server.click_face(ana, BOX, 1);
    server.ticks(3);
    assert!(sound(&server.packets(leo), "record.null"));
    assert!(
        server
            .level()
            .world()
            .block_data(BOX)
            .unwrap()
            .get("RecordItem")
            .is_none()
    );
    assert_eq!(
        server
            .level()
            .dropped_items()
            .iter()
            .map(|(_, item)| item.stack().count)
            .sum::<u16>(),
        1
    );
    server.click_face(ana, BOX, 1);
    server.ticks(3);
    assert!(!sound(&server.packets(leo), "record.cat"));
    assert_eq!(server.level().dropped_items().iter().count(), 1);
}

#[test]
fn breaking_a_playing_jukebox_in_creative_stops_it_and_drops_the_disc_once() {
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.ticks(5);
    let [x, y, z] = BOX;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} jukebox"));
    assert!(server.hold(ana, "music_disc_13", 1));
    server.click_face(ana, BOX, 1);
    server.ticks(3);
    assert!(sound(&server.packets(ana), "record.13"));
    assert!(server.player(ana).unwrap().inventory().held().is_none());
    server.break_block(ana, BOX);
    server.break_block(ana, BOX);
    server.tick();
    assert!(sound(&server.packets(ana), "record.null"));
    assert_eq!(server.block_at(BOX), Some("minecraft:air"));
    assert!(server.level().world().block_data(BOX).is_none());
    let items: Vec<_> = server
        .level()
        .dropped_items()
        .iter()
        .map(|(_, item)| item.stack())
        .collect();
    assert_eq!(items.len(), 1);
    assert_eq!(
        server.level().item_name(items[0]),
        Some("minecraft:music_disc_13")
    );
    assert_eq!(items[0].count, 1);
}
