use meow_nbt::NbtTag;
use meow_player::{
    ChatLine, Control, Decision, INVENTORY_SLOTS, Level, Module, Modules, PlayerId, PlayerView,
    Terrain, UNLOAD_INTERVAL_TICKS,
};
use meow_protocol::{GameMode, GamePacket};
use meow_testing::{GROUND, TestServer};

const POT: [i32; 3] = [2, GROUND + 1, 2];

fn setup(mode: GameMode) -> (TestServer, PlayerId) {
    let mut server = TestServer::new(mode).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.tick();
    let [x, y, z] = POT;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} flower_pot"));
    (server, ana)
}

fn click(server: &mut TestServer, id: PlayerId) {
    server.click_face(id, POT, 1);
    server.ticks(3);
}

fn plant(server: &TestServer) -> Option<&str> {
    planted_in(server.level())
}

fn planted_in(level: &Level) -> Option<&str> {
    level
        .world()
        .block_data(POT)?
        .get("PlantBlock")?
        .get("name")?
        .as_str()
}

struct Garden;

impl Module for Garden {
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
        } else if line.message == "return" {
            let copy = level.name().to_string();
            assert!(level.close_world(&copy));
        }
    }
}

#[test]
fn a_copy_has_its_own_pot_and_refused_use_leaves_the_plant_in_place() {
    let (mut server, ana) = setup(GameMode::Survival);
    let modules = Modules::default().with(|| Garden);
    server
        .add_template("world", GameMode::Survival, modules)
        .unwrap();
    let leo = server.join("Leo");
    server.tick();
    assert!(server.hold(leo, "cactus", 1));
    click(&mut server, leo);
    assert_eq!(plant(&server), None);
    assert_eq!(carried(&server, leo), 1);
    assert!(server.hold(ana, "cactus", 1));
    click(&mut server, ana);
    server.say(ana, "copy");
    server.ticks(20);
    assert_eq!(server.whereabouts(ana), Some("world#1"));
    let copy = server.world("world#1").unwrap();
    assert_eq!(planted_in(copy), Some("minecraft:cactus"));
    click(&mut server, ana);
    assert_eq!(planted_in(server.world("world#1").unwrap()), None);
    assert_eq!(carried(&server, ana), 1);
    server.say(ana, "return");
    server.ticks(20);
    assert_eq!(server.whereabouts(ana), Some("world"));
    assert_eq!(plant(&server), Some("minecraft:cactus"));
    assert_eq!(carried(&server, ana), 0);
}

fn carried(server: &TestServer, id: PlayerId) -> u16 {
    let inventory = server.player(id).unwrap().inventory();
    (0..INVENTORY_SLOTS)
        .filter_map(|slot| inventory.slot(slot))
        .filter(|item| server.level().item_name(item) == Some("minecraft:cactus"))
        .map(|item| item.count)
        .sum()
}

fn dropped(server: &TestServer) -> u16 {
    server
        .level()
        .dropped_items()
        .iter()
        .map(|(_, item)| item.stack())
        .filter(|item| server.level().item_name(item) == Some("minecraft:cactus"))
        .map(|item| item.count)
        .sum()
}

#[test]
fn pot_saves_and_shows_its_plant_and_gives_it_back() {
    let (mut server, ana) = setup(GameMode::Survival);
    assert!(server.hold(ana, "cactus", 1));
    click(&mut server, ana);
    assert_eq!(plant(&server), Some("minecraft:cactus"));
    assert_eq!(carried(&server, ana), 0);
    assert_eq!(
        server
            .level()
            .world()
            .block_data(POT)
            .unwrap()
            .get("id")
            .and_then(NbtTag::as_str),
        Some("FlowerPot"),
    );

    server.console("tp Ana 3000 64 3000");
    for _ in 0..UNLOAD_INTERVAL_TICKS * 3 {
        server.input(ana, |_| {});
        server.tick();
        server.save();
    }
    assert_eq!(server.block_at(POT), None);
    let leo = server.join("Leo");
    server.ticks(25);
    assert_eq!(plant(&server), Some("minecraft:cactus"));
    assert!(server.packets(leo).iter().any(|packet| {
        matches!(packet, GamePacket::LevelChunk(chunk)
            if chunk.payload.windows(b"PlantBlock".len()).any(|bytes| bytes == b"PlantBlock"))
    }));
    click(&mut server, leo);
    assert_eq!(plant(&server), None);
    assert_eq!(carried(&server, leo), 1);
    assert_eq!(dropped(&server), 0);
}

#[test]
fn pot_spills_one_plant_when_inventory_is_full_or_it_breaks() {
    let (mut server, ana) = setup(GameMode::Creative);
    assert!(server.hold(ana, "cactus", 2));
    click(&mut server, ana);
    assert_eq!(carried(&server, ana), 1);
    server.break_block(ana, POT);
    server.tick();
    assert_eq!(server.block_at(POT), Some("minecraft:air"));
    assert_eq!(dropped(&server), 1);

    let (mut server, ana) = setup(GameMode::Survival);
    assert!(server.hold(ana, "cactus", 1));
    click(&mut server, ana);
    server.console("give Ana stone 2304");
    assert!(
        (0..INVENTORY_SLOTS).all(|slot| server
            .player(ana)
            .unwrap()
            .inventory()
            .slot(slot)
            .is_some())
    );
    click(&mut server, ana);
    assert_eq!(plant(&server), None);
    assert_eq!(carried(&server, ana), 0);
    assert_eq!(dropped(&server), 1);
}

#[test]
fn an_empty_pot_lets_other_blocks_be_placed_and_takes_the_golden_dandelion() {
    let (mut server, ana) = setup(GameMode::Survival);
    assert!(server.hold(ana, "stone", 1));
    click(&mut server, ana);
    let [x, y, z] = POT;
    assert_eq!(server.block_at([x, y + 1, z]), Some("minecraft:stone"));
    assert_eq!(plant(&server), None);
    server.console("clear Ana");
    assert!(server.hold(ana, "golden_dandelion", 1));
    server.ticks(20);
    click(&mut server, ana);
    assert_eq!(plant(&server), Some("minecraft:golden_dandelion"));
}
