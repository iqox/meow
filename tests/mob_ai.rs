use std::time::Instant;

use xo_player::{Combat, Control, Effect, Module, PlayerId};
use xo_protocol::{GameMode, GamePacket};
use xo_testing::TestServer;

struct Arena {
    spread: bool,
}

impl Module for Arena {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        level.set_combat(Combat::default());
    }

    fn joined(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        if self.spread {
            let i = u16::try_from(id - 1).unwrap();
            let mut player = level.player(id).unwrap();
            player.teleport([
                (f32::from(i % 5) - 2.0) * 8.0 + 0.5,
                64.0,
                (f32::from(i / 5) - 2.0) * 8.0 + 0.5,
            ]);
            player.add_effect_without_particles(Effect::Resistance, 4, 1800);
        }
    }
}

fn arena(mode: GameMode, spread: bool) -> TestServer {
    let mut server = TestServer::new(mode).unwrap();
    server.level_mut().install(Arena { spread }).unwrap();
    server.start();
    server
}

fn moves(packets: &[GamePacket], id: u64) -> Vec<[f32; 3]> {
    packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == id => Some(actor.position),
            _ => None,
        })
        .collect()
}

#[test]
fn behavior_is_optional_and_a_bat_sleeps_outside_the_players_range() {
    let mut server = arena(GameMode::Creative, false);
    let viewer = server.join("Ana");
    server.ticks(40);
    let far = server
        .level_mut()
        .spawn_mob("bat", [0.5, 82.0, 0.5])
        .unwrap();
    let near = server
        .level_mut()
        .spawn_mob("bat", [2.5, 66.0, 0.5])
        .unwrap();
    server.ticks(30);
    let packets = server.packets(viewer);
    assert!(
        packets
            .iter()
            .any(|packet| matches!(packet, GamePacket::AddActor(actor) if actor.runtime_id == far))
    );
    assert!(moves(&packets, near).is_empty());

    server.level_mut().enable_mob_ai(true);
    server.ticks(25);
    let packets = server.packets(viewer);
    let flight = moves(&packets, near);
    assert!(flight.len() >= 15);
    assert!(
        flight
            .iter()
            .any(|position| (position[1] - 66.0).abs() > 0.1)
    );
    assert!(moves(&packets, far).is_empty());
    assert_eq!(server.level().mob_count(), 2);

    server.level_mut().enable_mob_ai(false);
    server.ticks(15);
    assert!(moves(&server.packets(viewer), near).is_empty());
}

#[test]
fn a_cow_follows_wheat_then_runs_away_after_a_hit() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    let cow = server
        .level_mut()
        .spawn_mob("cow", [4.5, 64.0, 0.5])
        .unwrap();
    assert!(server.hold(viewer, "wheat", 1));
    server.level_mut().enable_mob_ai(true);
    server.ticks(24);
    assert!(moves(&server.packets(viewer), cow).last().unwrap()[0] < 3.0);
    server.attack(viewer, cow);
    assert_eq!(server.level().mob_health(cow), Some(9.0));
    server.ticks(19);
    assert!(moves(&server.packets(viewer), cow).last().unwrap()[0] > 4.0);
}

#[test]
fn a_zombie_chases_and_hits_on_open_ground() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    let zombie = server
        .level_mut()
        .spawn_mob("zombie", [5.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(55);
    assert!(moves(&server.packets(viewer), zombie).last().unwrap()[0] < 2.0);
    assert!(server.player(viewer).unwrap().health() < 20.0);
}

#[test]
fn a_skeleton_shoots_only_when_it_can_see_the_player() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    server.console("fill -4 64 3 4 67 3 stone");
    server
        .level_mut()
        .spawn_mob("skeleton", [0.5, 64.0, 7.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(25);
    assert_eq!(server.player(viewer).unwrap().health(), 20.0);
    assert!(!server.packets(viewer).iter().any(is_arrow));
    server.console("fill -4 64 3 4 67 3 air");
    server.ticks(20);
    let packets = server.packets(viewer);
    assert!(packets.iter().any(is_arrow));
    assert!(server.player(viewer).unwrap().health() < 20.0);
}

fn is_arrow(packet: &GamePacket) -> bool {
    matches!(packet, GamePacket::AddActor(actor) if actor.kind == "minecraft:arrow")
}

#[test]
#[ignore = "performance measurement"]
fn measure_creature_behavior() {
    let mut server = arena(GameMode::Survival, true);
    let viewers: Vec<_> = (0..20)
        .map(|i| server.join(&format!("MobProbe{i:02}")))
        .collect();
    server.ticks(100);
    measure("empty", &mut server, &viewers);
    for j in 0_u16..125 {
        let i = j % 20;
        let x = (f32::from(i % 5) - 2.0) * 8.0 + 2.0 + f32::from(j % 3) * 0.4;
        let z = (f32::from(i / 5) - 2.0) * 8.0 + 2.0;
        for (k, kind) in ["cow", "zombie", "skeleton", "bat"].into_iter().enumerate() {
            let offset = f32::from(u8::try_from(k).unwrap());
            server
                .level_mut()
                .spawn_mob(kind, [x, if k == 3 { 66.0 } else { 64.0 }, z + offset])
                .unwrap();
        }
    }
    assert_eq!(server.level().mob_count(), 500);
    for (label, enabled) in [("resting", false), ("active", true)] {
        server.level_mut().enable_mob_ai(enabled);
        server.ticks(130);
        measure(label, &mut server, &viewers);
    }
    assert!(
        viewers
            .iter()
            .all(|&viewer| server.player(viewer).unwrap().is_alive())
    );
}

fn measure(label: &str, server: &mut TestServer, viewers: &[PlayerId]) {
    let mut bytes = vec![0; viewers.len()];
    let mut actor_bytes = vec![0; viewers.len()];
    for &viewer in viewers {
        server.packets(viewer);
    }
    let mut times = Vec::new();
    let mut encoded = bytes::BytesMut::new();
    for _ in 0..200 {
        let start = Instant::now();
        server.tick();
        times.push(start.elapsed().as_nanos());
        for (i, &viewer) in viewers.iter().enumerate() {
            for packet in server.packets(viewer) {
                encoded.clear();
                packet.encode(&mut encoded).unwrap();
                bytes[i] += encoded.len();
                if matches!(
                    packet,
                    GamePacket::AddActor(_)
                        | GamePacket::RemoveActor(_)
                        | GamePacket::MoveActorAbsolute(_)
                        | GamePacket::SetActorData(_)
                        | GamePacket::SetActorMotion(_)
                ) {
                    actor_bytes[i] += encoded.len();
                }
            }
        }
    }
    times.sort_unstable();
    let mean = times.iter().sum::<u128>() / 200;
    assert_eq!(bytes.len(), 20);
    bytes.sort_unstable();
    actor_bytes.sort_unstable();
    println!(
        "{label} ns/tick mean {mean}, p95 {}, max {}, total bytes {bytes:?}, actor bytes {actor_bytes:?}",
        times[189], times[199]
    );
}
