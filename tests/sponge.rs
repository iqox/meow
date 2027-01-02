use meow_player::{
    BlockBreak, ChatLine, Control, Decision, Module, Modules, PlayerId, PlayerView, Terrain, Zone,
};
use meow_protocol::{GameMode, GamePacket};
use meow_testing::{GROUND, TestServer};

const CENTRE: [i32; 3] = [2, GROUND + 1, 2];
const PROTECTED: [i32; 3] = [3, GROUND + 1, 2];

fn fill(server: &mut TestServer, [x, y, z]: [i32; 3], [a, b, c]: [i32; 3], name: &str) {
    server.console(&format!("fill {x} {y} {z} {a} {b} {c} {name}"));
}

#[test]
fn a_placed_sponge_absorbs_connected_water_seven_blocks_away() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.ticks(5);
    fill(&mut server, PROTECTED, [11, GROUND + 1, 2], "water");
    fill(&mut server, [2, GROUND + 1, 4], [2, GROUND + 1, 4], "water");
    fill(&mut server, [2, GROUND + 1, 1], [2, GROUND + 1, 1], "lava");
    assert!(server.hold(ana, "sponge", 1));
    server.click_face(ana, [2, GROUND, 2], 1);
    server.ticks(3);
    assert_eq!(server.block_at(CENTRE), Some("minecraft:wet_sponge"));
    for x in 3..=9 {
        assert_eq!(server.block_at([x, GROUND + 1, 2]), Some("minecraft:air"));
    }
    assert_eq!(
        server.block_at([10, GROUND + 1, 2]),
        Some("minecraft:water")
    );
    assert_eq!(server.block_at([2, GROUND + 1, 4]), Some("minecraft:water"));
    assert_eq!(server.block_at([2, GROUND + 1, 1]), Some("minecraft:lava"));
    assert!(server.player(ana).unwrap().inventory().held().is_none());
    assert!(
        server.packets(ana).iter().any(|p| {
            matches!(p, GamePacket::WorldSound(event) if event.sound == "sponge.absorb")
        })
    );
}

#[test]
fn a_sponge_gets_wet_once_when_water_reaches_it_and_absorbs_at_most_sixty_four() {
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.ticks(5);
    assert!(server.hold(ana, "sponge", 1));
    server.click_face(ana, [2, GROUND, 2], 1);
    server.ticks(3);
    assert_eq!(server.block_at(CENTRE), Some("minecraft:sponge"));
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
    fill(
        &mut server,
        [0, GROUND + 1, 0],
        [10, GROUND + 1, 10],
        "water keep",
    );
    assert_eq!(server.block_at(PROTECTED), Some("minecraft:water"));
    server.ticks(3);
    assert_eq!(server.block_at(CENTRE), Some("minecraft:wet_sponge"));
    let left = (0..=10)
        .flat_map(|x| (0..=10).map(move |z| [x, GROUND + 1, z]))
        .filter(|place| server.block_at(*place) == Some("minecraft:water"))
        .count();
    assert_eq!(left, 56);
    fill(&mut server, PROTECTED, PROTECTED, "water");
    server.ticks(3);
    assert_eq!(server.block_at(PROTECTED), Some("minecraft:water"));
}

struct ProtectedWater;

impl Module for ProtectedWater {
    type Player = ();

    fn may_break(
        &mut self,
        _: &mut PlayerView<'_, ()>,
        _: &Terrain<'_>,
        broken: &mut BlockBreak,
    ) -> Decision {
        Decision::allow_if(!broken.positions.contains(&PROTECTED), "protected water")
    }

    fn may_edit(&mut self, _: &Terrain<'_>, zone: Zone) -> Decision {
        Decision::allow_if(!zone.contains(PROTECTED), "protected water")
    }
}

#[test]
fn protected_water_cannot_be_taken_by_a_player_or_by_an_existing_sponge() {
    let modules = Modules::default().with(|| ProtectedWater);
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.ticks(5);
    fill(&mut server, PROTECTED, PROTECTED, "water");
    assert!(server.hold(ana, "sponge", 1));
    server.click_face(ana, [2, GROUND, 2], 1);
    server.ticks(3);
    assert_eq!(server.block_at(PROTECTED), Some("minecraft:water"));
    assert_eq!(server.block_at(CENTRE), Some("minecraft:air"));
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
    fill(&mut server, CENTRE, CENTRE, "sponge");
    server.ticks(3);
    assert_eq!(server.block_at(PROTECTED), Some("minecraft:water"));
    assert_eq!(server.block_at(CENTRE), Some("minecraft:sponge"));
}

struct Waterlogged;

impl Module for Waterlogged {
    type Player = ();

    fn said(&mut self, level: &mut Control<'_, Self>, _: PlayerId, _: &ChatLine) {
        let water = level.block("water").unwrap();
        level.set_second_layer(PROTECTED, water).unwrap();
    }
}

#[test]
fn the_sponge_drains_a_waterlogged_block_without_breaking_it() {
    let modules = Modules::default().with(|| Waterlogged);
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let ana = server.join("Ana");
    server.ticks(5);
    fill(&mut server, PROTECTED, PROTECTED, "oak_slab");
    server.say(ana, "water");
    server.tick();
    assert!(server.level().world().second_layer(PROTECTED).is_some());
    assert!(server.hold(ana, "sponge", 1));
    server.click_face(ana, [2, GROUND, 2], 1);
    server.ticks(3);
    assert_eq!(server.block_at(CENTRE), Some("minecraft:wet_sponge"));
    assert_eq!(server.block_at(PROTECTED), Some("minecraft:oak_slab"));
    let world = server.level().world();
    assert_eq!(world.second_layer(PROTECTED), Some(world.air()));
}
