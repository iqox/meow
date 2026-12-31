use std::time::Instant;

use meow_player::{Control, Module};
use meow_protocol::{
    ACTOR_EVENT_DEATH, GameMode, GamePacket, InventoryTransaction, METADATA_AMBIENT_SOUND_EVENT,
    METADATA_AMBIENT_SOUND_INTERVAL, METADATA_AMBIENT_SOUND_INTERVAL_RANGE,
};
use meow_testing::{TestServer, catalog};

const AT: [f32; 3] = [2.5, 64.0, 0.5];

fn actors(packets: &[GamePacket], kind: &str) -> Vec<u64> {
    packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::AddActor(actor) if actor.kind == kind => Some(actor.runtime_id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_world_stays_empty_across_day_and_night() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let player = server.join("Ana");
    server.packets(player);
    for _ in 0..24 {
        server.ticks(1_000);
        assert!(
            !server
                .packets(player)
                .iter()
                .any(|packet| matches!(packet, GamePacket::AddActor(_)))
        );
        assert_eq!(server.level().mob_count(), 0);
    }
}

#[test]
fn a_spawn_egg_creates_a_creature_and_is_only_spent_on_success() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let player = server.join("Ana");
    assert!(server.hold(player, "cow_spawn_egg", 2));
    server.level_mut().enable_mobs(false);
    server.click_block(player, [1, 63, 0]);
    server.ticks(10);
    assert_eq!(
        server
            .player(player)
            .unwrap()
            .inventory()
            .held()
            .unwrap()
            .count,
        2
    );
    server.level_mut().enable_mobs(true);
    server.click_block(player, [1, 63, 0]);
    server.tick();
    assert_eq!(
        server
            .player(player)
            .unwrap()
            .inventory()
            .held()
            .unwrap()
            .count,
        1
    );
    assert_eq!(actors(&server.packets(player), "minecraft:cow").len(), 1);
}

struct Barn;

impl Module for Barn {
    type Player = ();

    fn started(&mut self, control: &mut Control<'_, Self>) {
        assert!(control.spawn_mob("minecraft:cow", AT).is_some());
    }
}

#[test]
fn a_command_and_a_module_can_create_creatures() {
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    let player = server.join("Ana");
    server.level_mut().install(Barn).unwrap();
    server.start();
    assert_eq!(
        server.console("summon pig 3.5 64 2.5"),
        ["Summoned creature"]
    );
    assert!(server.console("summon invented 0 64 0")[0].contains("Could not summon"));
    assert!(
        server
            .level_mut()
            .spawn_mob("cow", [f32::NAN, 64.0, 0.0])
            .is_none()
    );
    server.tick();
    let packets = server.packets(player);
    assert_eq!(actors(&packets, "minecraft:cow").len(), 1);
    assert_eq!(actors(&packets, "minecraft:pig").len(), 1);
}

#[test]
fn ambient_sound_fields_are_sent_only_with_mob_ai() {
    for enabled in [false, true] {
        let mut server = TestServer::new(GameMode::Creative).unwrap();
        server.level_mut().enable_mob_ai(enabled);
        let player = server.join("Ana");
        let cow = server.level_mut().spawn_mob("cow", AT).unwrap();
        server.tick();
        let actor = server
            .packets(player)
            .into_iter()
            .find_map(|packet| match packet {
                GamePacket::AddActor(actor) if actor.runtime_id == cow => Some(actor),
                _ => None,
            })
            .unwrap();
        for field in [
            METADATA_AMBIENT_SOUND_EVENT,
            METADATA_AMBIENT_SOUND_INTERVAL,
            METADATA_AMBIENT_SOUND_INTERVAL_RANGE,
        ] {
            assert_eq!(actor.metadata.0.contains_key(&field), enabled);
        }
    }
}

#[test]
fn the_creature_table_covers_the_eggs_and_names_real_items() {
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    server.join("Ana");
    let eggs = catalog()
        .unwrap()
        .items
        .iter()
        .filter(|item| item.name.ends_with("_spawn_egg"));
    let expected: std::collections::BTreeSet<_> = eggs
        .map(|egg| {
            egg.name
                .strip_prefix("minecraft:")
                .unwrap()
                .strip_suffix("_spawn_egg")
                .unwrap()
        })
        .filter(|name| !matches!(*name, "agent" | "npc"))
        .collect();
    let mut known = std::collections::BTreeSet::new();
    let mut missing = std::collections::BTreeSet::new();
    for row in include_str!("../crates/meow-player/data/mobs.txt").lines() {
        let mut fields = row.split_ascii_whitespace();
        let name = fields.next().unwrap();
        let behavior = fields.next().unwrap();
        assert!(
            matches!(
                behavior,
                "archer" | "flyer" | "grazer" | "hover" | "hunter" | "still" | "swimmer" | "wander"
            ),
            "{name}: {behavior}"
        );
        let navigation = fields.next().unwrap();
        assert!(
            matches!(
                navigation,
                "walk" | "generic" | "climb" | "fly" | "hover" | "float" | "amphibious"
            ),
            "{name}: {navigation}"
        );
        for food in fields
            .next()
            .unwrap()
            .split(',')
            .filter(|food| *food != "-")
        {
            if server.level().item(food, 1).is_none() {
                missing.insert(food);
            }
        }
        fields.next().unwrap();
        for block in fields
            .next()
            .unwrap()
            .split(',')
            .filter(|block| *block != "-")
        {
            assert!(server.level().block(block).is_some(), "{name}: {block}");
        }
        let home = fields.next().unwrap().parse::<f64>().unwrap();
        assert!((0.0..=32.0).contains(&home), "{name}: {home}");
        for feature in ["shade", "leap", "doors"] {
            let flag = fields.next().unwrap();
            assert!(flag == "-" || flag == feature, "{name}: {flag}");
        }
        let pace = fields.next().unwrap().parse::<f64>().unwrap();
        assert!(
            pace.is_finite() && (0.0..=0.5).contains(&pace),
            "{name}: {pace}"
        );
        assert!(fields.next().unwrap().parse::<u64>().is_ok(), "{name}");
        let ambient = fields.next().unwrap();
        assert!(
            ambient == "-"
                || ambient
                    .parse::<f32>()
                    .is_ok_and(|seconds| { seconds.is_finite() && seconds > 0.0 }),
            "{name}: {ambient}"
        );
        let movement = fields.next().unwrap();
        assert!(matches!(movement, "-" | "hop"), "{name}: {movement}");
        let egg = fields.next().unwrap();
        if egg != "-" {
            known.insert(egg);
        }
        assert!(server.level_mut().spawn_mob(name, AT).is_some(), "{name}");
        for pool in fields.skip(11) {
            for item in pool.split(',').skip(1) {
                let parts: Vec<_> = item.split(':').collect();
                for item in [parts[0], parts[4]] {
                    if item != "-" && item != "wool" && server.level().item(item, 1).is_none() {
                        missing.insert(item);
                    }
                }
            }
        }
    }
    assert!(missing.is_empty(), "unknown item names: {missing:?}");
    assert_eq!(known, expected);
}

#[test]
fn a_bow_can_hit_a_creature() {
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    server
        .level_mut()
        .install(meow_gameplay::projectiles::module())
        .unwrap();
    server.start();
    let player = server.join("Ana");
    let mob = server
        .level_mut()
        .spawn_mob("cow", [0.5, 64.0, 5.5])
        .unwrap();
    assert!(server.hold(player, "bow", 1));
    server.input(player, |input| input.pitch = 9.0);
    server.click_air(player);
    server.ticks(20);
    server.send(
        player,
        GamePacket::InventoryTransaction(InventoryTransaction::ReleaseItem),
    );
    server.ticks(5);
    assert!(server.level().mob_health(mob).unwrap() < 10.0);
}

#[test]
fn a_creature_falls_then_stops_sending_movement_and_wakes_when_the_floor_changes() {
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    let player = server.join("Ana");
    let mob = server
        .level_mut()
        .spawn_mob("cow", [2.5, 74.0, 0.5])
        .unwrap();
    server.ticks(24);
    let packets = server.packets(player);
    let positions: Vec<_> = packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == mob => {
                Some(actor.position[1])
            }
            _ => None,
        })
        .collect();
    assert!(positions.len() > 5);
    assert!(positions.windows(2).all(|pair| pair[0] > pair[1]));
    assert_eq!(positions.last(), Some(&64.0));
    assert!(server.level().mob_health(mob).unwrap() < 10.0);
    server.ticks(100);
    assert_eq!(mob_bytes(&server.packets(player), mob, mob), 0);
    server.console("fill 2 63 0 2 63 0 air");
    server.ticks(10);
    assert!(server.packets(player).iter().any(|packet| matches!(
        packet, GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == mob && actor.position[1] < 64.0
    )));
}

#[test]
fn a_chicken_descends_slowly_and_a_fish_runs_out_of_air() {
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    let player = server.join("Ana");
    let chicken = server
        .level_mut()
        .spawn_mob("chicken", [2.5, 74.0, 0.5])
        .unwrap();
    let fish = server
        .level_mut()
        .spawn_mob("cod", [4.5, 64.0, 0.5])
        .unwrap();
    server.ticks(20);
    let last = server
        .packets(player)
        .into_iter()
        .filter_map(|packet| match packet {
            GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == chicken => {
                Some(actor.position[1])
            }
            _ => None,
        })
        .last()
        .unwrap();
    assert!((71.7..=72.1).contains(&last), "chicken was at {last}");
    server.ticks(60);
    assert_eq!(server.level().mob_health(chicken), Some(4.0));
    assert_eq!(server.level().mob_health(fish), Some(3.0));
    server.ticks(360);
    assert_eq!(server.level().mob_health(fish), None);
}

#[test]
fn melee_keeps_its_delay_and_death_drops_items_and_experience_once() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let player = server.join("Ana");
    assert!(server.hold(player, "diamond_sword", 1));
    server.console("fill 2 64 0 2 65 0 stone");
    let mob = server
        .level_mut()
        .spawn_mob("cow", [1.5, 64.0, 0.5])
        .unwrap();
    server.ticks(3);
    server.packets(player);
    server.attack(player, mob);
    let health = server.level().mob_health(mob).unwrap();
    assert!(health > 0.0 && health < 10.0);
    server.attack(player, mob);
    assert_eq!(server.level().mob_health(mob), Some(health));
    server.ticks(9);
    server.attack(player, mob);
    assert_eq!(server.level().mob_health(mob), Some(health));
    server.tick();
    server.attack(player, mob);
    assert!(server.level().mob_health(mob).unwrap() < health);
    server.ticks(10);
    server.attack(player, mob);
    server.ticks(2);
    assert_eq!(server.level().mob_health(mob), Some(0.0));
    let packets = server.packets(player);
    assert_eq!(packets.iter().filter(|p| matches!(p, GamePacket::ActorEvent(e) if e.runtime_id == mob && e.event == ACTOR_EVENT_DEATH)).count(), 1);
    assert_eq!(actors(&packets, "minecraft:xp_orb").len(), 1);
    assert!(
        packets
            .iter()
            .any(|p| matches!(p, GamePacket::AddItemActor(_)))
    );
    server.ticks(22);
    assert_eq!(server.level().mob_health(mob), None);
    assert!(
        server
            .packets(player)
            .iter()
            .any(|p| matches!(p, GamePacket::RemoveActor(e) if e.unique_id == mob.cast_signed()))
    );
}

fn mob_bytes(packets: &[GamePacket], first: u64, last: u64) -> usize {
    let mut bytes = Default::default();
    for packet in packets {
        let actor = match packet {
            GamePacket::AddActor(packet) => packet.runtime_id,
            GamePacket::MoveActorAbsolute(packet) => packet.runtime_id,
            GamePacket::SetActorData(packet) => packet.runtime_id,
            GamePacket::ActorEvent(packet) => packet.runtime_id,
            GamePacket::ActorSound { id, .. } => id.cast_unsigned(),
            GamePacket::RemoveActor(packet) => packet.unique_id.cast_unsigned(),
            _ => continue,
        };
        if (first..=last).contains(&actor) {
            packet.encode(&mut bytes).unwrap();
        }
    }
    bytes.len()
}

#[test]
#[ignore = "performance measurement"]
fn measure_mobs() {
    let count = std::env::var("MEOW_MOB_COUNT")
        .unwrap()
        .parse::<usize>()
        .unwrap();
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    let viewer = server.join("Ana");
    server.packets(viewer);
    let mut ids = Vec::new();
    for _ in 0..count {
        ids.push(
            server
                .level_mut()
                .spawn_mob("cow", [2.5, 68.0, 0.5])
                .unwrap(),
        );
    }
    if count == 5_000 {
        assert!(server.level_mut().spawn_mob("cow", AT).is_none());
    }
    let first = ids.first().copied().unwrap_or(u64::MAX);
    let last = ids.last().copied().unwrap_or_default();
    sample("AWAKE");
    let start = Instant::now();
    server.ticks(20);
    let active = start.elapsed();
    let packets = server.packets(viewer);
    assert_eq!(actors(&packets, "minecraft:cow").len(), count.min(128));
    let active_bytes = mob_bytes(&packets, first, last);
    sample("SETTLED");
    let start = Instant::now();
    server.ticks(1_000);
    let resting = start.elapsed();
    let resting_bytes = mob_bytes(&server.packets(viewer), first, last);
    assert_eq!(resting_bytes, 0);
    println!(
        "{count} mobs, {:?} active per tick, {:?} resting per tick, {active_bytes} active bytes, {resting_bytes} resting bytes",
        active / 20,
        resting / 1_000
    );
    sample("RESTED");
    assert_eq!(server.level().mob_count(), count);
}

fn sample(phase: &str) {
    if std::env::var_os("MEOW_MOB_MEMORY").is_some() {
        println!("{phase}");
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
    }
}
