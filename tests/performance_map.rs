use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use bytes::BytesMut;
use meow_gameplay::with_features;
use meow_player::{Control, Module, Modules, PlayerId, Projectile};
use meow_plugins::{Plugin, Plugins};
use meow_protocol::{
    BatchCodec, BatchLimits, BatchMode, BatchStage, CompressionAlgorithm, GameMode,
};
use meow_storage::Storage;
use meow_testing::{GROUND, TestServer, catalog};
use meow_world::{BlockUpgrades, Column, UnsavedColumn};

#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

const STEPS: usize = 100;

#[derive(Default)]
struct Populate {
    items: bool,
    tnt: bool,
}

impl Module for Populate {
    type Player = ();

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        if std::mem::take(&mut self.items) {
            let mut dropped = 0;
            let item = level.item("diamond_sword", 1).unwrap();
            for n in 0..5_000 {
                let x = (n % 80) as f32 - 40.0;
                let z = (n / 80) as f32 - 30.0;
                dropped += usize::from(level.drop_item_with_motion(
                    [x + 0.5, 68.0, z + 0.5],
                    [0.0; 3],
                    item.clone(),
                    1_000,
                ));
            }
            assert_eq!(dropped, 5_000);
        }
        if std::mem::take(&mut self.tnt) {
            for x in [-16.0, 0.0, 16.0] {
                assert!(
                    level
                        .launch(
                            Projectile::primed_tnt(80),
                            None,
                            [x + 0.5, 68.0, 0.5],
                            [0.0; 3],
                        )
                        .is_some()
                );
            }
        }
    }
}

fn arena(scene: &str) -> TestServer {
    let mode = if scene == "fight" {
        GameMode::Survival
    } else {
        GameMode::Creative
    };
    let modules = if scene == "plugins" {
        let code = fs::read(std::env::var_os("MEOW_MAP_PLUGIN").unwrap()).unwrap();
        Plugins::from_iter([Plugin::load("countdown", &code).unwrap()]).add_to(Modules::default())
    } else {
        Modules::default()
    };
    let mut setup = modules.prepare().unwrap();
    let modules = with_features(modules, &mut setup, |_| true).unwrap();
    TestServer::with_modules(mode, &modules).unwrap()
}

fn codec() -> BatchCodec {
    let mut codec = BatchCodec::new(BatchMode::RakNet, BatchLimits::default());
    codec.set_stage(BatchStage::PostSettings {
        algorithm: CompressionAlgorithm::Flate,
        threshold: meow_protocol::DEFAULT_COMPRESSION_THRESHOLD,
        level: meow_protocol::DEFAULT_COMPRESSION_LEVEL,
    });
    codec
}

fn output(
    server: &mut TestServer,
    id: PlayerId,
    codec: &mut BatchCodec,
    total: &mut (usize, usize, usize, usize),
    digest: &mut DefaultHasher,
) -> usize {
    let packets = server.packets(id);
    packets.len().hash(digest);
    let count = packets
        .iter()
        .filter(|packet| matches!(packet, meow_protocol::GamePacket::LevelChunk(_)))
        .count();
    total.2 += packets.len();
    for packets in packets.chunks(BatchLimits::default().max_batch_packets) {
        total.3 += 1;
        let encoded: Vec<_> = packets
            .iter()
            .map(|packet| {
                let mut bytes = BytesMut::new();
                packet.encode(&mut bytes).unwrap();
                total.0 += bytes.len();
                bytes.as_ref().hash(digest);
                bytes
            })
            .collect();
        let slices: Vec<_> = encoded.iter().map(AsRef::as_ref).collect();
        let mut batch = BytesMut::new();
        codec.encode(&slices, &mut batch).unwrap();
        total.1 += batch.len();
        batch.as_ref().hash(digest);
    }
    count
}

fn times(label: &str, values: &mut [u128]) {
    values.sort_unstable();
    let last = values.len() - 1;
    println!(
        "{label} {} {} {}",
        values[last / 2],
        values[(99 * values.len()).div_ceil(100) - 1],
        values[last]
    );
}

fn traffic(bytes: &[(usize, usize, usize, usize)], chunks: usize) {
    let raw = bytes.iter().map(|total| total.0).sum::<usize>();
    let compressed = bytes.iter().map(|total| total.1).sum::<usize>();
    let players = bytes.len().max(1);
    println!(
        "traffic {} {} {chunks}",
        raw / players,
        compressed / players
    );
    let largest = bytes.iter().map(|total| total.1).max().unwrap_or(0);
    println!("most_compressed {largest}");
    println!(
        "buffers {} {}",
        bytes.iter().map(|total| total.2).sum::<usize>(),
        bytes.iter().map(|total| total.3).sum::<usize>()
    );
}

fn storage() {
    let dir = std::env::var_os("MEOW_MAP_SAVE").unwrap();
    let palette = Arc::clone(&catalog().unwrap().blocks);
    let block = |name| palette.default_state(name).unwrap();
    let air = block("minecraft:air");
    let stone = block("minecraft:stone");
    let dirt = block("minecraft:dirt");
    let mut disk = Storage::open(
        Path::new(&dir),
        air,
        Arc::clone(&palette),
        BlockUpgrades::default(),
    )
    .unwrap();
    let mut elapsed = Vec::new();
    for batch in 0..20 {
        let columns: Vec<_> = (0..32)
            .map(|i| {
                let mut column = Column::empty(air);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 60..64 {
                            column.set(
                                [x, y, z],
                                if (x + y + z + i) % 3 == 0 {
                                    dirt
                                } else {
                                    stone
                                },
                            );
                        }
                    }
                }
                UnsavedColumn {
                    position: [i, batch],
                    revision: 1,
                    column,
                }
            })
            .collect();
        let start = Instant::now();
        assert_eq!(disk.save(&columns, &[], 0, None).unwrap().saved.len(), 32);
        elapsed.push(start.elapsed().as_nanos());
    }
    drop(disk);
    times("save", &mut elapsed);
}

#[test]
#[ignore = "release performance measurement"]
fn performance_map() {
    let scene = std::env::var("MEOW_MAP_SCENE").unwrap();
    let players: usize = std::env::var("MEOW_MAP_PLAYERS").unwrap().parse().unwrap();
    if scene == "save" {
        storage();
        return;
    }
    let start = Instant::now();
    let mut server = arena(&scene);
    server.level_mut().limit_players(players.max(1));
    server.start();
    println!("setup {}", start.elapsed().as_nanos());
    let mut join = Vec::new();
    let mut viewers = Vec::new();
    let mut bytes = Vec::new();
    let mut codec = codec();
    let mut digests = vec![DefaultHasher::new(); players];
    let mut chunks = 0;
    let mut entry_ticks = Vec::new();
    let mut entry_encode = Vec::new();
    for n in 0..players {
        let start = Instant::now();
        let id = server.join(&format!("Bench{n}"));
        join.push(start.elapsed().as_nanos());
        viewers.push(id);
        bytes.push((0, 0, 0, 0));
        if scene == "join" {
            let total = &mut bytes[n];
            let start = Instant::now();
            chunks += output(&mut server, id, &mut codec, total, &mut digests[n]);
            entry_encode.push(start.elapsed().as_nanos());
            for _ in 0..10 {
                let start = Instant::now();
                server.tick();
                entry_ticks.push(start.elapsed().as_nanos());
                let start = Instant::now();
                chunks += output(&mut server, id, &mut codec, total, &mut digests[n]);
                entry_encode.push(start.elapsed().as_nanos());
            }
            for &previous in &viewers[..n] {
                server.packets(previous);
            }
        }
    }
    if !join.is_empty() {
        times("join", &mut join);
    }
    if scene == "join" {
        times("tick", &mut entry_ticks);
        times("encode", &mut entry_encode);
        traffic(&bytes, chunks);
        return;
    }
    let position = |n: usize| {
        let spacing = if scene == "build" { 4 } else { 2 };
        [(n % 15 * spacing) as i32, (n / 15 * spacing) as i32]
    };
    for (n, &id) in viewers.iter().enumerate() {
        assert!(server.player(id).is_some());
        let [x, z] = position(n);
        let y = GROUND + 1;
        server.console(&format!(
            "tp Bench{n} {} {y} {}",
            f64::from(x) + 0.5,
            f64::from(z) + 0.5
        ));
        if scene == "build" {
            assert!(server.hold(id, "dirt", 1));
        }
    }
    server.ticks(100);
    for &id in &viewers {
        server.packets(id);
    }
    match scene.as_str() {
        "items" => server
            .level_mut()
            .install(Populate {
                items: true,
                tnt: false,
            })
            .unwrap(),
        "liquids" => {
            for n in -3..=3 {
                let x = n * 12;
                server.console(&format!("fill {x} 70 0 {x} 70 0 water"));
            }
            assert_eq!(server.block_at([0, 70, 0]), Some("minecraft:water"));
        }
        "tnt" => {
            for x in [-16, 0, 16] {
                server.console(&format!("fill {} 64 -6 {} 74 6 dirt", x - 6, x + 6));
                server.console(&format!("fill {x} 68 0 {x} 68 0 air"));
            }
            server
                .level_mut()
                .install(Populate {
                    items: false,
                    tnt: true,
                })
                .unwrap();
        }
        "plugins" => {
            server.run(viewers[0], "/countdown 20");
        }
        _ => {}
    }
    let mut action = Vec::new();
    let mut tick = Vec::new();
    let mut active = Vec::new();
    let mut network = Vec::new();
    for step in 0..STEPS {
        let start = Instant::now();
        for (n, &id) in viewers.iter().enumerate() {
            let [x, z] = position(n);
            match scene.as_str() {
                "walk" => {
                    let wobble = (step as f32 * 0.20).sin();
                    server.walk_to(id, [x as f32 + wobble, 64.0, z as f32 + 0.5]);
                }
                "fight" if step % 10 == 0 => {
                    let target = viewers[(n ^ 1).min(viewers.len() - 1)];
                    server.attack(id, target);
                }
                "build" if step % 4 == 0 => server.click_block(id, [x, GROUND, z + 1]),
                "build" if step % 4 == 2 => server.break_block(id, [x, GROUND + 1, z + 1]),
                _ => {}
            }
        }
        action.push(start.elapsed().as_nanos());
        let start = Instant::now();
        server.tick();
        tick.push(start.elapsed().as_nanos());
        if scene == "walk"
            || scene == "build" && step % 2 == 0
            || scene == "fight" && step % 10 == 0
        {
            active.push(action[step] + tick[step]);
        }
        let start = Instant::now();
        for ((&id, total), digest) in viewers.iter().zip(&mut bytes).zip(&mut digests) {
            chunks += output(&mut server, id, &mut codec, total, digest);
        }
        network.push(start.elapsed().as_nanos());
    }
    if scene == "items" {
        assert_eq!(server.level().dropped_items().iter().count(), 5_000);
    }
    if scene == "build" {
        for (first, phase) in [(0, "place"), (2, "break")] {
            let steps = (first..STEPS).step_by(4);
            let mut inputs: Vec<_> = steps.clone().map(|step| action[step]).collect();
            let mut turns: Vec<_> = steps.map(|step| action[step] + tick[step]).collect();
            times(phase, &mut inputs);
            times(
                if first == 0 {
                    "place_active"
                } else {
                    "break_active"
                },
                &mut turns,
            );
        }
    }
    if scene == "fight" {
        let mut attacks: Vec<_> = action.iter().copied().step_by(10).collect();
        times("attack", &mut attacks);
    }
    times("input", &mut action);
    times("tick", &mut tick);
    times("encode", &mut network);
    if !active.is_empty() {
        times("active", &mut active);
    }
    for (n, (total, digest)) in bytes.iter().zip(&digests).enumerate() {
        println!(
            "viewer {n} {} {} {:016x}",
            total.0,
            total.1,
            digest.finish()
        );
    }
    traffic(&bytes, chunks);
    println!("columns {}", server.level().world().loaded_columns());
}
