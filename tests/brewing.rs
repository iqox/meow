use meow_gameplay::brewing;
use meow_player::{BREW_TICKS, Modules, PlayerId};
use meow_protocol::{
    CONTAINER_BREWING_BOTTLE, CONTAINER_BREWING_FUEL, CONTAINER_BREWING_REAGENT,
    CONTAINER_TYPE_BREWING_STAND, GameMode, GamePacket, SlotRef, StackAction,
};
use meow_testing::{GROUND, TestServer};

const PLACE: [i32; 3] = [2, GROUND + 1, 0];
const REAGENT: u8 = 0;
const FUEL: u8 = 4;

fn at_the_stand() -> (TestServer, PlayerId) {
    let modules = Modules::default().with(brewing::module);
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let id = server.join("Ana");
    let [x, y, z] = PLACE;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} brewing_stand"));
    server.ticks(3);
    (server, id)
}

fn open(server: &mut TestServer, id: PlayerId) -> Vec<i32> {
    server.close_window(id);
    server.ticks(2);
    server.packets(id);
    server.click_block(id, PLACE);
    let sent = server.packets(id);
    let window = sent.iter().find_map(|packet| match packet {
        GamePacket::ContainerOpen(open) => {
            assert_eq!(open.container_type, CONTAINER_TYPE_BREWING_STAND);
            Some(u32::from(open.window))
        }
        _ => None,
    });
    let window = window.unwrap();
    let ids = sent.iter().find_map(|packet| match packet {
        GamePacket::InventoryContent(content) if content.window == window => {
            Some(content.items.iter().map(|item| item.stack_id).collect())
        }
        _ => None,
    });
    ids.unwrap()
}

fn inside(container: u8, slot: u8, ids: &[i32]) -> SlotRef {
    SlotRef {
        container,
        dynamic_id: None,
        slot,
        stack_id: ids[usize::from(slot)],
    }
}

fn container_of(slot: u8) -> u8 {
    match slot {
        REAGENT => CONTAINER_BREWING_REAGENT,
        FUEL => CONTAINER_BREWING_FUEL,
        _ => CONTAINER_BREWING_BOTTLE,
    }
}

fn put_as(server: &mut TestServer, id: PlayerId, container: u8, slot: u8, item: &str) -> bool {
    server.console("clear Ana");
    assert!(server.hold(id, item, 1));
    let ids = open(server, id);
    assert_eq!(ids.len(), 5);
    let held = server.player(id).unwrap().inventory().held_slot();
    let place = StackAction::Place {
        count: 1,
        source: server.inventory_slot(id, held),
        destination: inside(container, slot, &ids),
    };
    server.move_items(id, vec![place])
}

fn put(server: &mut TestServer, id: PlayerId, slot: u8, item: &str) {
    assert!(put_as(server, id, container_of(slot), slot, item));
    server.ticks(2);
}

fn bottle(server: &TestServer, index: usize) -> Option<(String, u32)> {
    let stand = server.level().brewing_stand(PLACE)?;
    let stack = stand.bottles[index].as_ref()?;
    let name = server.level().item_name(stack)?.to_owned();
    Some((name, stack.metadata))
}

fn potion(name: &str, number: u32) -> Option<(String, u32)> {
    Some((format!("minecraft:{name}"), number))
}

#[test]
fn water_becomes_speed_and_then_a_splash_potion() {
    let (mut server, id) = at_the_stand();
    put(&mut server, id, 1, "potion");
    put(&mut server, id, 3, "potion");
    put(&mut server, id, REAGENT, "nether_wart");
    assert_eq!(server.level().brewing_stand(PLACE).unwrap().brewed, 0);
    put(&mut server, id, FUEL, "blaze_powder");
    let stand = server.level().brewing_stand(PLACE).unwrap();
    assert!(stand.fuel.is_none() && stand.brewed > 0);
    assert_eq!((stand.brews_left, stand.brews_total), (19, 20));
    server.ticks(300);
    assert_eq!(bottle(&server, 0), potion("potion", 0));
    server.ticks(u32::from(BREW_TICKS) - 299);
    assert_eq!(bottle(&server, 0), potion("potion", 4));
    assert_eq!(bottle(&server, 1), None);
    assert_eq!(bottle(&server, 2), potion("potion", 4));
    let stand = server.level().brewing_stand(PLACE).unwrap();
    assert!(stand.reagent.is_none() && stand.brewed == 0);

    for (reagent, made) in [
        ("sugar", potion("potion", 14)),
        ("redstone", potion("potion", 15)),
        ("gunpowder", potion("splash_potion", 15)),
        ("dragon_breath", potion("lingering_potion", 15)),
    ] {
        put(&mut server, id, REAGENT, reagent);
        server.ticks(u32::from(BREW_TICKS) + 2);
        assert_eq!(bottle(&server, 0), made);
    }
    assert_eq!(server.level().brewing_stand(PLACE).unwrap().brews_left, 15);
}

#[test]
fn the_open_window_counts_down_and_the_block_shows_the_bottles() {
    let (mut server, id) = at_the_stand();
    put(&mut server, id, 2, "potion");
    put(&mut server, id, FUEL, "blaze_powder");
    put(&mut server, id, REAGENT, "nether_wart");
    server.packets(id);
    server.ticks(10);
    let shown: Vec<i32> = server
        .packets(id)
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::ContainerSetData(data) if data.key == 0 => Some(data.value),
            _ => None,
        })
        .collect();
    assert!(shown.len() > 5 && shown.iter().all(|left| *left < 400));
    assert!(shown.windows(2).all(|pair| pair[1] < pair[0]));
    let block = server.level().world().block(PLACE).unwrap();
    let bits = ["a", "b", "c"].map(|slot| {
        let name = format!("brewing_stand_slot_{slot}_bit");
        server.level().block_property(block, &name)
    });
    assert_eq!(bits, [Some(0), Some(1), Some(0)]);
}

#[test]
fn nothing_brews_without_a_known_mix_and_slots_are_checked() {
    let (mut server, id) = at_the_stand();
    put(&mut server, id, 1, "potion");
    put(&mut server, id, FUEL, "blaze_powder");
    put(&mut server, id, REAGENT, "dirt");
    server.ticks(u32::from(BREW_TICKS) + 5);
    assert_eq!(bottle(&server, 0), potion("potion", 0));
    let stand = server.level().brewing_stand(PLACE).unwrap();
    assert_eq!((stand.brews_left, stand.brewed), (20, 0));
    for (container, slot) in [
        (CONTAINER_BREWING_FUEL, 2),
        (CONTAINER_BREWING_BOTTLE, FUEL),
        (CONTAINER_BREWING_REAGENT, 3),
    ] {
        assert!(!put_as(&mut server, id, container, slot, "potion"));
    }
}

#[test]
fn a_broken_stand_drops_what_it_holds_once() {
    let (mut server, id) = at_the_stand();
    put(&mut server, id, 1, "potion");
    put(&mut server, id, FUEL, "blaze_powder");
    put(&mut server, id, REAGENT, "nether_wart");
    server.ticks(20);
    server.console("gamemode creative Ana");
    server.break_block(id, PLACE);
    server.tick();
    assert!(server.level().brewing_stand(PLACE).is_none());
    for name in ["potion", "nether_wart"] {
        let wanted = server.level().item(name, 1).unwrap().network_id;
        let dropped = server.level().dropped_items().iter();
        let on_the_ground = dropped.filter(|(_, item)| item.stack().network_id == wanted);
        assert_eq!(on_the_ground.count(), 1, "{name}");
    }
}
