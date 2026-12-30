use std::time::Instant;

use xo_player::{Combat, Control, Effect, Module, PlayerId};
use xo_protocol::{
    BatchCodec, BatchLimits, BatchMode, BatchStage, CompressionAlgorithm,
    DEFAULT_COMPRESSION_LEVEL, DEFAULT_COMPRESSION_THRESHOLD, GameMode, GamePacket,
};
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
            player.add_effect_without_particles(Effect::Resistance, 5, 4000);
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
    let mut compressed = vec![0; viewers.len()];
    let mut codec = BatchCodec::new(BatchMode::RakNet, BatchLimits::default());
    codec.set_stage(BatchStage::PostSettings {
        algorithm: CompressionAlgorithm::Flate,
        threshold: DEFAULT_COMPRESSION_THRESHOLD,
        level: DEFAULT_COMPRESSION_LEVEL,
    });
    for &viewer in viewers {
        server.packets(viewer);
    }
    let mut times = Vec::new();
    let mut batch = bytes::BytesMut::new();
    let count = if label == "active" { 600 } else { 200 };
    for tick in 0..count {
        let start = Instant::now();
        server.tick();
        times.push((start.elapsed().as_nanos(), tick));
        for (i, &viewer) in viewers.iter().enumerate() {
            let packets = server.packets(viewer);
            if packets.is_empty() {
                continue;
            }
            let encoded: Vec<_> = packets
                .iter()
                .map(|packet| {
                    let mut encoded = bytes::BytesMut::new();
                    packet.encode(&mut encoded).unwrap();
                    bytes[i] += encoded.len();
                    encoded
                })
                .collect();
            let slices: Vec<_> = encoded.iter().map(AsRef::as_ref).collect();
            for group in slices.chunks(BatchLimits::default().max_batch_packets) {
                batch.clear();
                codec.encode(group, &mut batch).unwrap();
                compressed[i] += batch.len();
            }
        }
    }
    times.sort_unstable();
    let mean = times.iter().map(|(time, _)| time).sum::<u128>() / count as u128;
    println!(
        "{label} {count} ticks, ns/tick mean {mean}, p95 {}, p99 {}, slowest {:?}, bytes {bytes:?}, compressed {compressed:?}",
        times[count * 95 / 100 - 1].0,
        times[count * 99 / 100 - 1].0,
        &times[count - 5..]
    );
}

#[test]
fn a_hunter_steps_up_one_block() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    server.console("fill 2 64 -3 2 64 3 stone");
    let zombie = server
        .level_mut()
        .spawn_mob("zombie", [4.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(45);
    let positions = moves(&server.packets(viewer), zombie);
    assert!(positions.iter().any(|p| p[1] >= 65.0), "{positions:?}");
    assert!(positions.last().unwrap()[0] < 2.0, "{positions:?}");
}

#[test]
fn a_hunter_routes_around_a_wall_when_the_direct_step_fails() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    server.console("fill 2 64 -1 2 67 1 stone");
    let zombie = server
        .level_mut()
        .spawn_mob("zombie", [5.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(140);
    let positions = moves(&server.packets(viewer), zombie);
    assert!(
        positions
            .iter()
            .any(|p| { p[0] < 2.0 && (p[2] < -1.0 || p[2] > 2.0) }),
        "{positions:?}"
    );
    assert!(server.player(viewer).unwrap().health() < 20.0);
}

#[test]
fn a_hunter_stays_on_safe_ground_before_a_hole_or_hazard() {
    for (obstacle, y, block) in [
        ("fill 2 58 -1 2 63 1 air", 63, "minecraft:air"),
        ("fill 2 64 0 2 64 0 water", 64, "minecraft:water"),
        ("fill 2 64 0 2 64 0 lava", 64, "minecraft:lava"),
        ("fill 2 64 0 2 64 0 fire", 64, "minecraft:fire"),
    ] {
        let mut server = arena(GameMode::Survival, false);
        let viewer = server.join("Ana");
        server.console("fill 1 64 -1 7 67 -1 stone");
        server.console("fill 1 64 1 7 67 1 stone");
        server.console(obstacle);
        assert_eq!(server.block_at([2, y, 0]), Some(block));
        let zombie = server
            .level_mut()
            .spawn_mob("zombie", [4.5, 64.0, 0.5])
            .unwrap();
        server.level_mut().enable_mob_ai(true);
        server.ticks(80);
        let positions = moves(&server.packets(viewer), zombie);
        assert!(
            positions.iter().any(|p| p[0] < 4.0),
            "{obstacle}: {positions:?}"
        );
        assert!(
            positions.iter().all(|p| p[0] >= 3.0 && p[1] >= 64.0),
            "{obstacle}: {positions:?}"
        );
    }
}

#[test]
fn a_sheep_turns_its_head_and_body_gradually_to_follow_wheat() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    assert!(server.hold(viewer, "wheat", 1));
    let sheep = server
        .level_mut()
        .spawn_mob("sheep", [5.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(28);
    let packets = server.packets(viewer);
    let angles: Vec<_> = packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == sheep => {
                Some(actor.rotation)
            }
            _ => None,
        })
        .collect();
    assert!(angles.len() >= 10);
    assert!(
        angles
            .iter()
            .any(|angle| angle[1] > 0.0 && angle[1] < angle[2])
    );
    assert!(angles.windows(2).all(|pair| {
        (pair[1][1] - pair[0][1]).abs() <= 10.0 && (pair[1][2] - pair[0][2]).abs() <= 18.0
    }));
    let positions = moves(&packets, sheep);
    assert!(positions.last().unwrap()[0] < 4.0);
    assert!(
        positions
            .iter()
            .flatten()
            .all(|axis| (axis * 256.0).fract() == 0.0)
    );
}

#[test]
fn checking_for_unused_chunks_leaves_mob_snapshots_in_use_until_the_save() {
    let mut server = arena(GameMode::Creative, false);
    server.join("Ana");
    server
        .level_mut()
        .spawn_mob("cow", [4.5, 64.0, 0.5])
        .unwrap();
    server.ticks(u32::try_from(xo_player::UNLOAD_INTERVAL_TICKS).unwrap());
    assert!(server.level().world().entities([0, 0]).is_empty());
    server.save();
    let tags = server.level().world().entities([0, 0]);
    assert_eq!(tags.len(), 1);
    assert_eq!(
        tags[0].get("identifier").and_then(xo_nbt::NbtTag::as_str),
        Some("minecraft:cow")
    );
}

#[test]
fn a_fish_swims_in_water_and_a_fish_spawned_in_air_falls() {
    let mut server = arena(GameMode::Creative, false);
    let viewer = server.join("Ana");
    server.console("fill -4 64 -4 4 68 4 water");
    assert_eq!(server.block_at([0, 66, 2]), Some("minecraft:water"));
    let swimmer = server
        .level_mut()
        .spawn_mob("cod", [0.5, 66.0, 2.5])
        .unwrap();
    let falling = server
        .level_mut()
        .spawn_mob("cod", [12.5, 70.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(35);
    let packets = server.packets(viewer);
    let swimming = moves(&packets, swimmer);
    assert!(
        swimming
            .iter()
            .any(|p| (p[0] - 0.5).abs() > 0.3 || (p[2] - 2.5).abs() > 0.3)
    );
    assert!(swimming.iter().all(|p| (64.0..69.0).contains(&p[1])));
    assert!(moves(&packets, falling).last().unwrap()[1] <= 64.1);
}
