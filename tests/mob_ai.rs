use std::time::Instant;

use meow_player::{Combat, Control, Effect, Module, PlayerId};
use meow_protocol::{
    BatchCodec, BatchLimits, BatchMode, BatchStage, CompressionAlgorithm,
    DEFAULT_COMPRESSION_LEVEL, DEFAULT_COMPRESSION_THRESHOLD, GameMode, GamePacket,
};
use meow_testing::TestServer;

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

fn movement(packet: &GamePacket) -> Option<&meow_protocol::MoveActorAbsolute> {
    match packet {
        GamePacket::MoveActorAbsolute(actor) => Some(actor),
        GamePacket::MoveActorDelta(delta) => Some(&delta.actor),
        _ => None,
    }
}

fn moves(packets: &[GamePacket], id: u64) -> Vec<[f32; 3]> {
    packets
        .iter()
        .filter_map(movement)
        .filter(|actor| actor.runtime_id == id)
        .map(|actor| actor.position)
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
    assert!(
        positions
            .iter()
            .any(|p| (64.0..64.5).contains(&p[1]) && p[1] > 64.0),
        "{positions:?}"
    );
    assert!(positions.last().unwrap()[0] < 2.0, "{positions:?}");
}

#[test]
fn a_hunter_routes_around_a_wall_when_the_direct_step_fails() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    let zombie = server
        .level_mut()
        .spawn_mob("zombie", [5.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(12);
    server.console("fill 2 64 -1 2 67 1 stone");
    server.ticks(128);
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
        .filter_map(movement)
        .filter(|actor| actor.runtime_id == sheep)
        .map(|actor| actor.rotation)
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
    server.ticks(u32::try_from(meow_player::UNLOAD_INTERVAL_TICKS).unwrap());
    assert!(server.level().world().entities([0, 0]).is_empty());
    server.save();
    let tags = server.level().world().entities([0, 0]);
    assert_eq!(tags.len(), 1);
    assert_eq!(
        tags[0].get("identifier").and_then(meow_nbt::NbtTag::as_str),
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

#[test]
fn a_cow_looks_up_at_a_player_without_moving_its_feet() {
    let mut server = arena(GameMode::Creative, false);
    let viewer = server.join("Ana");
    assert!(server.hold(viewer, "wheat", 1));
    server.ticks(40);
    let cow = server
        .level_mut()
        .spawn_mob("cow", [1.75, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(28);
    let packets = server.packets(viewer);
    assert!(moves(&packets, cow).iter().all(|p| *p == [1.75, 64.0, 0.5]));
    assert!(
        packets
            .iter()
            .filter_map(movement)
            .any(|actor| actor.runtime_id == cow
                && actor.rotation[0] != 0.0
                && actor.rotation[1] == 0.0
                && actor.rotation[2] > 0.0)
    );
}

#[test]
fn a_zombie_swings_when_it_lands_a_melee_attack() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    let zombie = server
        .level_mut()
        .spawn_mob("zombie", [1.7, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(35);
    assert!(server.player(viewer).unwrap().health() < 20.0);
    assert!(server.packets(viewer).iter().any(|packet| matches!(
        packet, GamePacket::Animate(animation)
            if animation.runtime_id == zombie && animation.action == meow_protocol::ANIMATE_SWING_ARM
    )));
}

#[test]
#[ignore = "movement capture"]
fn record_creature_movement() {
    const KINDS: [&str; 10] = [
        "cow",
        "pig",
        "zombie",
        "skeleton",
        "spider",
        "chicken",
        "bat",
        "cod",
        "slime",
        "villager_v2",
    ];
    for scene in ["idle", "turn", "chase", "step", "fall", "hit", "swim"] {
        let mode = if matches!(scene, "chase" | "step") {
            GameMode::Survival
        } else {
            GameMode::Creative
        };
        let mut server = arena(mode, false);
        let viewer = server.join("Ana");
        server.ticks(40);
        if scene == "step" {
            server.console("fill -4 64 -4 4 64 4 stone");
        }
        if scene == "swim" {
            server.console("fill -12 64 1 12 68 11 water");
        }
        server.level_mut().enable_mob_ai(true);
        let mobs: Vec<_> = (-9_i16..=9)
            .step_by(2)
            .zip(KINDS)
            .map(|(x, kind)| {
                let y = match (scene, kind) {
                    ("fall", _) => 70.0,
                    ("swim", _) => 66.0,
                    (_, "bat") => 67.0,
                    _ => 64.0,
                };
                server
                    .level_mut()
                    .spawn_mob(kind, [f32::from(x), y, 5.5])
                    .unwrap()
            })
            .collect();
        server.packets(viewer);
        for tick in 0..100 {
            if scene == "turn" && tick == 20 {
                server.console("tp Ana 9.5 64 4.5");
            }
            if scene == "hit" && (10..20).contains(&tick) {
                let x = (tick - 10) * 2 - 9;
                server.console(&format!("tp Ana {x} 64 4"));
                server.attack(viewer, mobs[usize::try_from(tick - 10).unwrap()]);
            }
            server.tick();
            println!("frame {scene} {tick}");
            for packet in server.packets(viewer) {
                let id = match &packet {
                    GamePacket::AddActor(actor) => actor.runtime_id,
                    GamePacket::MoveActorAbsolute(actor) => actor.runtime_id,
                    GamePacket::MoveActorDelta(delta) => delta.actor.runtime_id,
                    GamePacket::SetActorMotion(actor) => actor.runtime_id,
                    GamePacket::SetActorData(actor) => actor.runtime_id,
                    GamePacket::ActorEvent(actor) => actor.runtime_id,
                    GamePacket::Animate(actor) => actor.runtime_id,
                    GamePacket::ActorSound { id, .. } => id.cast_unsigned(),
                    _ => continue,
                };
                if let Some(i) = mobs.iter().position(|&mob| mob == id) {
                    println!("wire {} {packet:?}", KINDS[i]);
                }
            }
        }
    }
}

#[test]
fn a_distant_mob_sends_interpolated_updates_half_as_often() {
    let mut server = arena(GameMode::Creative, false);
    let near = server.join("Ana");
    let far = server.join("Bob");
    server.console("tp Bob 18.5 64 0.5");
    server.ticks(40);
    let bat = server
        .level_mut()
        .spawn_mob("bat", [2.5, 66.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(7);
    server.packets(near);
    server.packets(far);
    server.ticks(18);
    let close = server.packets(near);
    let distant = server.packets(far);
    let near_count = moves(&close, bat).len();
    let far_count = moves(&distant, bat).len();
    assert!(near_count >= 16, "{near_count}");
    assert!((8..=9).contains(&far_count), "{far_count}");
    assert!(
        distant
            .iter()
            .filter_map(movement)
            .filter(|actor| actor.runtime_id == bat)
            .all(|actor| {
                distant.iter().any(|packet| {
                    matches!(packet, GamePacket::MoveActorDelta(delta)
            if delta.actor == *actor && delta.ticks == 2)
                })
            })
    );
}

#[test]
fn actor_delta_only_encodes_the_coordinates_and_angles_that_changed() {
    let movement = meow_protocol::MoveActorDelta {
        actor: meow_protocol::MoveActorAbsolute {
            runtime_id: 7,
            flags: meow_protocol::MOVE_FLAG_ON_GROUND,
            position: [1.5, 64.0, 8.0],
            rotation: [45.0, 90.0, 180.0],
        },
        position_fields: [true, false, false],
        rotation_fields: [false, false, true],
        ticks: 2,
    };
    let mut bytes = bytes::BytesMut::new();
    GamePacket::MoveActorDelta(movement)
        .encode(&mut bytes)
        .unwrap();
    assert_eq!(
        &bytes[..],
        &[111, 7, 1, 0, 0, 192, 63, 0, 0, 0, 0, 1, 128, 1, 0, 0, 0, 2]
    );
}

#[test]
fn a_zombie_does_not_track_a_player_it_has_never_seen() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    server.console("fill 2 64 -8 2 68 8 stone");
    let zombie = server
        .level_mut()
        .spawn_mob("zombie", [5.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(25);
    let positions = moves(&server.packets(viewer), zombie);
    assert!(positions.iter().all(|p| p[0] > 5.0), "{positions:?}");
}

#[test]
fn a_zombie_chases_a_visible_player_past_two_hidden_players() {
    let mut server = arena(GameMode::Survival, false);
    let hidden = [server.join("Ana"), server.join("Beto")];
    let visible = server.join("Celia");
    server.console("tp Beto 0.5 64 1.5");
    server.console("tp Celia 5.5 64 8.5");
    for id in hidden {
        assert!(server.player(id).unwrap().position()[0] < 1.0);
    }
    assert!(server.player(visible).unwrap().position()[2] > 8.0);
    server.console("fill 2 64 -3 2 68 4 stone");
    let zombie = server
        .level_mut()
        .spawn_mob("zombie", [5.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(85);
    assert!(
        moves(&server.packets(visible), zombie)
            .iter()
            .any(|at| at[2] > 6.0)
    );
    assert!(server.player(visible).unwrap().health() < 20.0);
}

#[test]
fn a_pig_follows_a_carrot() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    let pig = server
        .level_mut()
        .spawn_mob("pig", [4.5, 64.0, 0.5])
        .unwrap();
    assert!(server.hold(viewer, "carrot", 1));
    server.level_mut().enable_mob_ai(true);
    server.ticks(24);
    assert!(
        moves(&server.packets(viewer), pig)
            .iter()
            .any(|p| p[0] < 3.0)
    );
}

#[test]
fn a_skeleton_moves_away_from_a_nearby_wolf() {
    let mut server = arena(GameMode::Creative, false);
    let viewer = server.join("Ana");
    server.console("time set midnight");
    let skeleton = server
        .level_mut()
        .spawn_mob("skeleton", [4.5, 64.0, 0.5])
        .unwrap();
    server
        .level_mut()
        .spawn_mob("wolf", [5.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(24);
    let positions = moves(&server.packets(viewer), skeleton);
    assert!(positions.iter().any(|at| at[0] < 2.8), "{positions:?}");
}

#[test]
fn a_drowned_swims_across_water_while_chasing() {
    let mut server = arena(GameMode::Survival, false);
    let viewer = server.join("Ana");
    server.console("fill 1 64 -2 8 65 2 water");
    let drowned = server
        .level_mut()
        .spawn_mob("drowned", [6.5, 64.0, 0.5])
        .unwrap();
    server.level_mut().enable_mob_ai(true);
    server.ticks(45);
    let positions = moves(&server.packets(viewer), drowned);
    assert!(positions.iter().any(|at| at[0] < 3.5), "{positions:?}");
}
