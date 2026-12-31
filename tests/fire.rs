use std::sync::mpsc::{Sender, channel};

use meow_gameplay::{fire, gravity};
use meow_player::{
    Control, Damage, Impact, MAX_SCHEDULED_BLOCKS, Module, PlayerId, Zone, ZoneRules, Zones,
};
use meow_protocol::{
    ACTOR_FLAG_IGNITED, AddActor, GameMode, GamePacket, METADATA_FLAGS, METADATA_FUSE,
    MetadataValue,
};
use meow_testing::{GROUND, TestServer};

const NEAR: [i32; 3] = [2, GROUND, 2];
const FUSE: u32 = 80;

fn yard(mode: GameMode, zones: Option<Zones>) -> (TestServer, PlayerId) {
    let Ok(mut server) = TestServer::new(mode) else {
        unreachable!("the game data is valid");
    };
    if let Some(zones) = zones {
        assert_eq!(server.level_mut().install(zones), Ok(()));
    }
    assert_eq!(server.level_mut().install(gravity::module()), Ok(()));
    assert_eq!(server.level_mut().install(fire::module()), Ok(()));
    server.start();
    let ana = server.join("Ana");
    server.ticks(30);
    fill(&mut server, NEAR, NEAR, "stone");
    (server, ana)
}

fn fill(server: &mut TestServer, from: [i32; 3], to: [i32; 3], block: &str) {
    let [[x, y, z], [far_x, far_y, far_z]] = [from, to];
    let told = server.console(&format!("fill {x} {y} {z} {far_x} {far_y} {far_z} {block}"));
    assert!(told.iter().any(|line| line.contains("filled")), "{told:?}");
}

fn above([x, y, z]: [i32; 3]) -> [i32; 3] {
    [x, y + 1, z]
}

fn click(server: &mut TestServer, id: PlayerId, position: [i32; 3]) {
    server.click_block(id, position);
    server.ticks(6);
}

fn held_damage(server: &TestServer, id: PlayerId) -> Option<i32> {
    Some(server.player(id)?.inventory().held()?.damage())
}

fn lying(server: &TestServer, name: &str) -> u32 {
    let level = server.level();
    let items = level.dropped_items().iter();
    items
        .filter(|(_, item)| level.item_name(item.stack()) == Some(name))
        .map(|(_, item)| u32::from(item.stack().count))
        .sum()
}

fn primed(packets: Vec<GamePacket>) -> Vec<AddActor> {
    let shown = packets.into_iter().filter_map(|packet| match packet {
        GamePacket::AddActor(actor) if actor.kind == "minecraft:tnt" => Some(*actor),
        _ => None,
    });
    shown.collect()
}

#[test]
fn flint_and_steel_lights_fire_that_goes_out_without_spreading() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    let [x, y, z] = NEAR;
    let stone = [x + 1, y + 1, z];
    fill(&mut server, stone, stone, "stone");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, NEAR);
    assert_eq!(server.block_at(above(NEAR)), Some("minecraft:fire"));
    assert_eq!(held_damage(&server, ana), Some(1));
    click(&mut server, ana, NEAR);
    assert_eq!(held_damage(&server, ana), Some(1));
    server.ticks(6_000);
    assert_eq!(server.block_at(above(NEAR)), Some("minecraft:air"));
    assert_eq!(server.block_at(stone), Some("minecraft:stone"));
    assert_eq!(server.block_at(above(stone)), Some("minecraft:air"));
}

#[test]
fn ordinary_fire_consumes_planks_underneath_and_beside_it() {
    let protected = [9, GROUND + 1, 2];
    let zones = Zones::default().with(Zone::between(protected, protected), ZoneRules::protected());
    let (mut server, _) = yard(GameMode::Creative, Some(zones));
    let beneath = [2, GROUND + 1, 2];
    let stone = [5, GROUND + 1, 2];
    let beside = [6, GROUND + 2, 2];
    let warped = [8, GROUND + 1, 2];
    fill(&mut server, beneath, beneath, "oak_planks");
    fill(&mut server, stone, stone, "stone");
    fill(&mut server, beside, beside, "oak_planks");
    fill(&mut server, warped, warped, "warped_planks");
    fill(&mut server, protected, protected, "oak_planks");
    for flame in [
        above(beneath),
        above(stone),
        above(warped),
        above(protected),
    ] {
        fill(&mut server, flame, flame, "fire");
    }
    server.ticks(3_000);

    assert_eq!(server.block_at(beneath), Some("minecraft:air"));
    assert_eq!(server.block_at(beside), Some("minecraft:air"));
    assert_eq!(server.block_at(warped), Some("minecraft:warped_planks"));
    assert_eq!(server.block_at(protected), Some("minecraft:oak_planks"));
}

#[test]
fn fire_burns_forever_on_the_ground_of_the_nether() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    assert!(server.hold(ana, "flint_and_steel", 1));
    for (ground, flame) in [
        ("netherrack", "minecraft:fire"),
        ("soul_soil", "minecraft:soul_fire"),
    ] {
        fill(&mut server, above(NEAR), above(NEAR), "air");
        fill(&mut server, NEAR, NEAR, ground);
        click(&mut server, ana, NEAR);
        assert_eq!(server.block_at(above(NEAR)), Some(flame));
        server.ticks(3_000);
        assert_eq!(server.block_at(above(NEAR)), Some(flame));
    }
    fill(&mut server, NEAR, NEAR, "air");
    server.ticks(2);
    assert_eq!(server.block_at(above(NEAR)), Some("minecraft:air"));
}

#[test]
fn fire_goes_out_when_its_only_side_support_is_removed() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    let [x, y, z] = above(NEAR);
    let support = [x + 1, y, z];
    fill(&mut server, support, support, "oak_planks");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, NEAR);
    fill(&mut server, NEAR, NEAR, "air");
    server.ticks(2);
    assert_eq!(server.block_at([x, y, z]), Some("minecraft:fire"));
    fill(&mut server, support, support, "air");
    server.ticks(2);
    assert_eq!(server.block_at([x, y, z]), Some("minecraft:air"));
}

#[test]
fn fire_changes_kind_when_its_ground_changes() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, NEAR);
    let place = above(NEAR);
    assert_eq!(server.block_at(place), Some("minecraft:fire"));
    fill(&mut server, NEAR, NEAR, "soul_soil");
    server.ticks(2);
    assert_eq!(server.block_at(place), Some("minecraft:soul_fire"));
    fill(&mut server, NEAR, NEAR, "stone");
    server.ticks(2);
    assert_eq!(server.block_at(place), Some("minecraft:fire"));
}

#[test]
fn a_permanent_flame_leaves_room_for_other_scheduled_blocks() {
    struct Count(Sender<usize>);

    impl Module for Count {
        type Player = ();

        fn said(
            &mut self,
            level: &mut Control<'_, Self>,
            _: PlayerId,
            line: &meow_player::ChatLine,
        ) {
            if line.message == "count" {
                let capacity = Zone::between([-32, 100, -32], [31, 140, 31])
                    .blocks()
                    .take(MAX_SCHEDULED_BLOCKS)
                    .take_while(|place| level.schedule(*place, 200))
                    .count();
                self.0.send(capacity).unwrap();
            }
        }
    }

    let (mut server, ana) = yard(GameMode::Survival, None);
    let (tx, rx) = channel();
    assert_eq!(server.level_mut().install(Count(tx)), Ok(()));
    server.start();
    fill(&mut server, NEAR, NEAR, "netherrack");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, NEAR);
    server.ticks(50);
    assert_eq!(server.block_at(above(NEAR)), Some("minecraft:fire"));
    server.say(ana, "count");
    server.tick();
    assert_eq!(rx.try_recv(), Ok(MAX_SCHEDULED_BLOCKS));
}

#[test]
fn a_fire_charge_is_used_up_only_when_it_lights_something() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    assert!(server.hold(ana, "fire_charge", 3));
    let count = |server: &TestServer| {
        server
            .player(ana)?
            .inventory()
            .held()
            .map(|held| held.count)
    };
    click(&mut server, ana, NEAR);
    assert_eq!(server.block_at(above(NEAR)), Some("minecraft:fire"));
    assert_eq!(count(&server), Some(2));
    click(&mut server, ana, NEAR);
    assert_eq!(count(&server), Some(2));
}

#[test]
fn a_chest_opens_instead_of_catching_fire() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    fill(&mut server, NEAR, NEAR, "chest");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, NEAR);
    assert_eq!(server.block_at(above(NEAR)), Some("minecraft:air"));
    assert_eq!(held_damage(&server, ana), Some(0));
}

#[test]
fn a_punch_puts_fire_out_and_keeps_the_ground() {
    for mode in [GameMode::Survival, GameMode::Creative] {
        let (mut server, ana) = yard(mode, None);
        assert!(server.hold(ana, "flint_and_steel", 1));
        click(&mut server, ana, NEAR);
        assert_eq!(server.block_at(above(NEAR)), Some("minecraft:fire"));
        server.break_block(ana, NEAR);
        server.ticks(2);
        assert_eq!(server.block_at(above(NEAR)), Some("minecraft:air"));
        assert_eq!(server.block_at(NEAR), Some("minecraft:stone"));
    }
}

#[test]
fn campfires_and_candles_are_lit_and_a_shovel_puts_campfires_out() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    let place = above(NEAR);
    let state = |server: &TestServer, property: &str| {
        let level = server.level();
        level.block_property(level.world().block(place)?, property)
    };
    fill(&mut server, place, place, "campfire");
    assert!(server.hold(ana, "iron_shovel", 1));
    click(&mut server, ana, place);
    assert_eq!(state(&server, "extinguished"), Some(1));
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, place);
    assert_eq!(state(&server, "extinguished"), Some(0));
    fill(&mut server, place, place, "red_candle");
    assert_eq!(state(&server, "lit"), Some(0));
    click(&mut server, ana, place);
    assert_eq!(state(&server, "lit"), Some(1));
}

#[test]
fn lit_tnt_hops_waits_and_explodes() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    let place = above(NEAR);
    fill(&mut server, place, place, "tnt");
    assert!(server.hold(ana, "flint_and_steel", 1));
    server.packets(ana);
    click(&mut server, ana, place);
    assert_eq!(server.block_at(place), Some("minecraft:air"));
    let [tnt] = primed(server.packets(ana)).try_into().unwrap();
    let flags = tnt.metadata.0.get(&METADATA_FLAGS);
    assert!(
        matches!(flags, Some(MetadataValue::Long(flags)) if flags & (1 << ACTOR_FLAG_IGNITED) != 0)
    );
    assert!(matches!(
        tnt.metadata.0.get(&METADATA_FUSE),
        Some(MetadataValue::Int(75..=80))
    ));
    server.ticks(FUSE - 10);
    assert_eq!(server.block_at(NEAR), Some("minecraft:stone"));
    let health = |server: &TestServer| server.player(ana).map(|session| session.health());
    let before = health(&server);
    server.ticks(10);
    assert_eq!(server.block_at(NEAR), Some("minecraft:air"));
    assert!(health(&server) < before);
    assert!(lying(&server, "minecraft:dirt") > 0 || lying(&server, "minecraft:cobblestone") > 0);
}

#[test]
fn lit_tnt_keeps_telling_how_much_fuse_is_left() {
    let (mut server, ana) = yard(GameMode::Creative, None);
    let place = above(NEAR);
    fill(&mut server, place, place, "tnt");
    assert!(server.hold(ana, "flint_and_steel", 1));
    server.packets(ana);
    server.click_block(ana, place);
    server.ticks(FUSE + 2);
    let told = server
        .packets(ana)
        .into_iter()
        .filter_map(|packet| match packet {
            GamePacket::SetActorData(data) => match data.metadata.0.get(&METADATA_FUSE) {
                Some(MetadataValue::Int(left)) => Some(*left),
                _ => None,
            },
            _ => None,
        });
    let told: Vec<_> = told.collect();
    let expected: Vec<_> = (1..16).rev().map(|step| step * 5).collect();
    assert_eq!(told, expected);
}

#[test]
fn an_explosion_lights_other_tnt_and_spills_chests() {
    let (mut server, ana) = yard(GameMode::Creative, None);
    let [x, y, z] = above(NEAR);
    fill(&mut server, [x, y, z], [x + 2, y, z], "tnt");
    fill(&mut server, [x, y, z + 1], [x, y, z + 1], "chest");
    assert!(server.hold(ana, "flint_and_steel", 1));
    server.packets(ana);
    click(&mut server, ana, [x, y, z]);
    server.ticks(FUSE);
    assert_eq!(primed(server.packets(ana)).len(), 3);
    server.ticks(40);
    assert_eq!(lying(&server, "minecraft:tnt"), 0);
    assert_eq!(lying(&server, "minecraft:chest"), 1);
    assert_eq!(server.block_at([x + 2, y - 1, z]), Some("minecraft:air"));
}

#[test]
fn fire_lights_the_tnt_beside_it() {
    let (mut server, ana) = yard(GameMode::Survival, None);
    let [x, y, z] = above(NEAR);
    fill(&mut server, [x + 1, y, z], [x + 1, y, z], "tnt");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, NEAR);
    server.ticks(41);
    assert_eq!(server.block_at([x + 1, y, z]), Some("minecraft:air"));
}

#[test]
fn lit_tnt_falls_when_its_ground_breaks() {
    let (mut server, ana) = yard(GameMode::Creative, None);
    let place = above(NEAR);
    let [x, y, z] = NEAR;
    fill(&mut server, [x, y - 1, z], [x, y - 1, z], "stone");
    fill(&mut server, place, place, "tnt");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, place);
    server.ticks(20);
    fill(&mut server, NEAR, NEAR, "air");
    server.packets(ana);
    server.ticks(20);
    let heights = server
        .packets(ana)
        .into_iter()
        .filter_map(|packet| match packet {
            GamePacket::MoveActorAbsolute(moved) => Some(moved.position[1]),
            _ => None,
        });
    let lowest = heights.fold(f32::MAX, f32::min);
    #[allow(clippy::cast_precision_loss)]
    let ground = GROUND as f32;
    assert!((lowest - ground - 0.49).abs() < 0.01, "{lowest} {ground}");
}

#[test]
fn an_explosion_pushes_tnt_that_is_already_lit() {
    let (mut server, ana) = yard(GameMode::Creative, None);
    let [x, y, z] = above(NEAR);
    let second = [x + 2, y, z];
    fill(&mut server, [x, y, z], second, "tnt");
    fill(&mut server, [x + 1, y, z], [x + 1, y, z], "air");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, [x, y, z]);
    server.ticks(40);
    server.packets(ana);
    click(&mut server, ana, second);
    let [lit] = primed(server.packets(ana)).try_into().unwrap();
    server.ticks(40);
    assert!(server.packets(ana).iter().any(|packet| {
        matches!(packet, GamePacket::MoveActorAbsolute(moved)
            if moved.runtime_id == lit.runtime_id && moved.position[0] > lit.position[0] + 1.0)
    }));
}

#[test]
fn a_saved_lit_tnt_resumes_its_remaining_fuse() {
    let (mut server, ana) = yard(GameMode::Creative, None);
    let place = above(NEAR);
    fill(&mut server, place, place, "tnt");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, place);
    server.ticks(20);
    server.level_mut().request_save();
    let saved = server.level_mut().take_unsaved().unwrap();
    let mut world = server.level().world().clone();
    let blocks = &meow_testing::catalog().unwrap().blocks;
    for snapshot in saved.columns {
        let stored = snapshot.column.to_disk(snapshot.position, blocks).unwrap();
        let records = stored
            .iter()
            .filter_map(|record| Some((record.key.as_slice(), record.value.as_deref()?)));
        let column = meow_world::Column::from_disk(
            snapshot.position,
            world.air(),
            blocks,
            &meow_world::BlockUpgrades::default(),
            records,
        )
        .unwrap()
        .unwrap();
        world.load(snapshot.position, column);
    }
    let mut restarted = TestServer::with_world(GameMode::Creative, world).unwrap();
    assert_eq!(restarted.level_mut().install(fire::module()), Ok(()));
    restarted.start();
    let ana = restarted.join("Ana");
    restarted.ticks(10);
    let [lit] = primed(restarted.packets(ana)).try_into().unwrap();
    assert!(matches!(
        lit.metadata.0.get(&METADATA_FUSE),
        Some(MetadataValue::Int(44..=54))
    ));
    assert_eq!(restarted.block_at(NEAR), Some("minecraft:stone"));
    restarted.ticks(50);
    assert_eq!(restarted.block_at(NEAR), Some("minecraft:air"));
}

#[test]
fn protected_ground_neither_burns_nor_breaks() {
    let [x, y, z] = above(NEAR);
    let wall = Zone::between([x - 9, y - 9, z - 1], [x + 9, y + 9, z - 9]);
    let zones = Zones::default().with(wall, ZoneRules::protected());
    let (mut server, ana) = yard(GameMode::Creative, Some(zones));
    fill(&mut server, [x, y, z], [x, y, z], "tnt");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, [x, y - 1, z - 1]);
    assert_eq!(server.block_at([x, y, z - 1]), Some("minecraft:air"));
    let kept = server.block_at([x, y - 1, z - 1]).map(str::to_owned);
    click(&mut server, ana, [x, y, z]);
    server.ticks(FUSE + 2);
    assert_eq!(server.block_at(NEAR), Some("minecraft:air"));
    assert_eq!(server.block_at([x, y - 1, z - 1]), kept.as_deref());
}

#[test]
fn a_cube_of_tnt_explodes_without_stopping_the_world() {
    let (mut server, ana) = yard(GameMode::Creative, None);
    let [x, y, z] = above(NEAR);
    fill(&mut server, [x, y, z], [x + 7, y + 7, z + 7], "tnt");
    assert!(server.hold(ana, "flint_and_steel", 1));
    click(&mut server, ana, [x, y + 1, z]);
    let mut lit = 0;
    let mut blasts = Vec::new();
    for _ in 0..400 {
        server.tick();
        let packets = server.packets(ana);
        let heard = packets.iter().filter(|packet| {
            matches!(packet, GamePacket::PlaySound(sound) if sound.name == "random.explode")
        });
        blasts.push(heard.count());
        lit += primed(packets).len();
    }
    assert_eq!(lit, 512);
    assert_eq!(blasts.iter().max(), Some(&8));
    assert_eq!(blasts[380..].iter().sum::<usize>(), 0);
    assert_eq!(lying(&server, "minecraft:tnt"), 0);
}

struct Witness(Sender<Option<PlayerId>>);

impl Module for Witness {
    type Player = ();

    fn projectile_hit(&mut self, _: &mut Control<'_, Self>, impact: &Impact) {
        unreachable!("lit TNT is not thrown at anything: {impact:?}");
    }

    fn hurt(&mut self, _: &mut Control<'_, Self>, _: PlayerId, damage: &Damage) {
        assert!(self.0.send(damage.cause.attacker()).is_ok());
    }
}

#[test]
fn tnt_blames_who_lit_it_only_while_they_are_there() {
    for stays in [true, false] {
        let (mut server, ana) = yard(GameMode::Survival, None);
        let (sender, blamed) = channel();
        assert_eq!(server.level_mut().install(Witness(sender)), Ok(()));
        server.join("Leo");
        let place = above(NEAR);
        fill(&mut server, place, place, "tnt");
        assert!(server.hold(ana, "flint_and_steel", 1));
        click(&mut server, ana, place);
        if !stays {
            server.leave(ana);
        }
        server.ticks(FUSE);
        let blamed: Vec<_> = blamed.try_iter().collect();
        assert!(!blamed.is_empty());
        assert!(
            blamed.iter().all(|by| *by == stays.then_some(ana)),
            "{blamed:?}"
        );
    }
}
