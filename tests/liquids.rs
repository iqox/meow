use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, Sender, channel};

use meow_gameplay::liquids;
use meow_nbt::NbtTag;
use meow_player::{Control, MAX_SCHEDULED_BLOCKS, Module, PlayerId, Zone, ZoneRules, Zones};
use meow_protocol::GameMode;
use meow_testing::{GROUND, TestServer, catalog};

type Job = Box<dyn FnOnce(&mut Control<'_, Harness>) + Send>;

struct Harness {
    jobs: Receiver<Job>,
    settled: Sender<[i32; 3]>,
}

impl Harness {
    fn channel() -> (Sender<Job>, Receiver<[i32; 3]>, Self) {
        let (job_tx, job_rx) = channel();
        let (settled_tx, settled_rx) = channel();
        (
            job_tx,
            settled_rx,
            Self {
                jobs: job_rx,
                settled: settled_tx,
            },
        )
    }
}

impl Module for Harness {
    type Player = ();

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        while let Ok(job) = self.jobs.try_recv() {
            job(level);
        }
    }

    fn settled(&mut self, _: &mut Control<'_, Self>, changed: &[[i32; 3]]) {
        for position in changed {
            let _ = self.settled.send(*position);
        }
    }
}

struct Rig {
    server: TestServer,
    jobs: Sender<Job>,
    settled: Receiver<[i32; 3]>,
}

impl Rig {
    fn new(mode: GameMode) -> Self {
        Self::with_zones(mode, None)
    }

    fn with_zones(mode: GameMode, zones: Option<Zones>) -> Self {
        let mut server = match TestServer::new(mode) {
            Ok(server) => server,
            Err(err) => unreachable!("{err}"),
        };
        if let Some(zones) = zones {
            assert_eq!(server.level_mut().install(zones), Ok(()));
        }
        assert_eq!(server.level_mut().install(liquids::module()), Ok(()));
        let (jobs, settled, harness) = Harness::channel();
        assert_eq!(server.level_mut().install(harness), Ok(()));
        server.start();
        server.join("Ana");
        server.ticks(4);
        while settled.try_recv().is_ok() {}
        Self {
            server,
            jobs,
            settled,
        }
    }

    fn run<R: Send + 'static>(
        &mut self,
        job: impl FnOnce(&mut Control<'_, Harness>) -> R + Send + 'static,
    ) -> R {
        let (tx, rx) = channel();
        let sent = self.jobs.send(Box::new(move |level| {
            let _ = tx.send(job(level));
        }));
        assert!(sent.is_ok());
        self.server.tick();
        rx.recv().unwrap()
    }

    fn block_named(&self, name: &str) -> u32 {
        self.server.level().block(name).unwrap()
    }

    fn set_block(&mut self, position: [i32; 3], name: &str) {
        let block = self.block_named(name);
        let result = self.run(move |level| level.set_block(position, block));
        assert_eq!(result, Ok(()));
    }

    fn set_blocks(&mut self, changes: Vec<([i32; 3], u32)>) {
        let result = self.run(move |level| level.set_blocks(&changes));
        assert!(result.is_ok(), "{result:?}");
    }

    fn depth_at(&self, position: [i32; 3]) -> Option<i32> {
        let block = self.server.level().world().block(position)?;
        self.server.level().block_property(block, "liquid_depth")
    }

    fn second_depth_at(&self, position: [i32; 3]) -> Option<i32> {
        let block = self.server.level().world().second_layer(position)?;
        self.server.level().block_property(block, "liquid_depth")
    }

    fn ana(&self) -> PlayerId {
        1
    }
}

#[test]
fn flat_spread_has_exact_depths_for_water_and_lava() {
    let mut rig = Rig::new(GameMode::Creative);
    rig.set_block([0, GROUND + 1, 0], "water");
    rig.set_block([25, GROUND + 1, 0], "lava");
    rig.server.ticks(150);

    let water_depths: Vec<_> = (0..=8)
        .map(|dx| rig.depth_at([dx, GROUND + 1, 0]))
        .collect();
    assert_eq!(
        water_depths,
        [
            Some(0),
            Some(1),
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(6),
            Some(7),
            None,
        ]
    );
    assert_eq!(
        rig.server.block_at([8, GROUND + 1, 0]),
        Some("minecraft:air")
    );
    assert_eq!(rig.depth_at([0, GROUND + 1, 7]), Some(7));
    assert_eq!(rig.depth_at([0, GROUND + 1, 8]), None);

    let lava_depths: Vec<_> = (0..=4)
        .map(|dx| rig.depth_at([25 + dx, GROUND + 1, 0]))
        .collect();
    assert_eq!(lava_depths, [Some(0), Some(2), Some(4), Some(6), None]);
    assert_eq!(
        rig.server.block_at([29, GROUND + 1, 0]),
        Some("minecraft:air")
    );
}

#[test]
fn liquids_fall_first_and_prefer_the_shortest_way_to_a_hole() {
    let mut rig = Rig::new(GameMode::Creative);
    rig.set_block([2, GROUND, 0], "air");
    rig.set_block([0, GROUND, 4], "air");
    rig.set_block([0, GROUND + 1, 0], "water");
    rig.server.ticks(40);

    assert_eq!(rig.depth_at([1, GROUND + 1, 0]), Some(1));
    assert_eq!(rig.depth_at([2, GROUND + 1, 0]), Some(2));
    assert_eq!(rig.depth_at([2, GROUND, 0]), Some(8));
    assert_eq!(rig.depth_at([3, GROUND + 1, 0]), None);
    assert_eq!(rig.depth_at([0, GROUND + 1, 1]), None);
    assert_eq!(rig.depth_at([-1, GROUND + 1, 0]), None);
    assert_eq!(rig.depth_at([0, GROUND + 1, -1]), None);
}

#[test]
fn liquids_dry_up_when_the_source_is_gone() {
    let mut rig = Rig::new(GameMode::Creative);
    rig.set_block([0, GROUND + 1, 0], "water");
    rig.set_block([20, GROUND + 1, 0], "lava");
    rig.server.ticks(140);
    assert_eq!(rig.depth_at([7, GROUND + 1, 0]), Some(7));
    assert_eq!(rig.depth_at([23, GROUND + 1, 0]), Some(6));

    rig.set_block([0, GROUND + 1, 0], "air");
    rig.set_block([20, GROUND + 1, 0], "air");
    rig.server.ticks(150);

    for dx in 0..=7 {
        assert_eq!(
            rig.server.block_at([dx, GROUND + 1, 0]),
            Some("minecraft:air"),
            "water left at {dx}"
        );
    }
    for dx in 0..=3 {
        assert_eq!(
            rig.server.block_at([20 + dx, GROUND + 1, 0]),
            Some("minecraft:air"),
            "lava left at {dx}"
        );
    }
}

#[test]
fn a_weaker_stream_cannot_feed_a_stronger_one_from_downstream() {
    let mut rig = Rig::new(GameMode::Creative);
    let near = [0, GROUND + 1, 0];
    let far = [1, GROUND + 1, 0];
    let flowing = rig.block_named("flowing_water");
    let depth = |value| {
        rig.server
            .level()
            .with_block_property(flowing, "liquid_depth", value)
            .unwrap()
    };
    rig.set_blocks(vec![(near, depth(1)), (far, depth(2))]);
    rig.server.ticks(6);

    assert_eq!(rig.depth_at(near), None);
}

#[test]
fn water_makes_new_sources_between_two_sources_and_lava_does_not() {
    let mut rig = Rig::new(GameMode::Creative);
    rig.set_block([0, GROUND + 1, 0], "water");
    rig.set_block([2, GROUND + 1, 0], "water");
    rig.set_block([20, GROUND + 1, 0], "lava");
    rig.set_block([22, GROUND + 1, 0], "lava");
    rig.server.ticks(80);

    assert_eq!(
        rig.server.block_at([1, GROUND + 1, 0]),
        Some("minecraft:water")
    );
    assert_eq!(rig.depth_at([1, GROUND + 1, 0]), Some(0));

    rig.set_block([0, GROUND + 1, 0], "air");
    rig.set_block([2, GROUND + 1, 0], "air");
    rig.set_block([20, GROUND + 1, 0], "air");
    rig.set_block([22, GROUND + 1, 0], "air");
    rig.server.ticks(120);

    assert_eq!(
        rig.server.block_at([1, GROUND + 1, 0]),
        Some("minecraft:water")
    );
    assert_eq!(rig.depth_at([1, GROUND + 1, 0]), Some(0));
    assert_eq!(
        rig.server.block_at([21, GROUND + 1, 0]),
        Some("minecraft:air")
    );
}

#[test]
fn lava_with_water_makes_obsidian_cobblestone_and_stone() {
    let mut rig = Rig::new(GameMode::Creative);
    let stone = rig.block_named("stone");
    let lava = rig.block_named("lava");
    let water = rig.block_named("water");
    let flowing_lava = rig
        .server
        .level()
        .with_block_property(rig.block_named("flowing_lava"), "liquid_depth", 2)
        .unwrap();

    rig.set_blocks(vec![
        ([0, GROUND + 1, 0], lava),
        ([-1, GROUND + 1, 0], water),
        ([1, GROUND + 1, 0], water),
        ([10, GROUND + 1, -1], stone),
        ([10, GROUND + 1, 0], flowing_lava),
        ([9, GROUND + 1, 0], water),
        ([11, GROUND + 1, 0], water),
        ([20, GROUND + 2, 0], lava),
        ([20, GROUND + 1, 0], water),
    ]);
    rig.server.ticks(70);

    assert_eq!(
        rig.server.block_at([0, GROUND + 1, 0]),
        Some("minecraft:obsidian")
    );
    assert_eq!(
        rig.server.block_at([10, GROUND + 1, 0]),
        Some("minecraft:cobblestone")
    );
    assert_eq!(
        rig.server.block_at([20, GROUND + 1, 0]),
        Some("minecraft:stone")
    );
}

#[test]
fn water_washes_away_torches_and_plants_and_never_enters_full_blocks() {
    let mut rig = Rig::new(GameMode::Creative);
    let torch = rig.block_named("torch");
    let wheat = rig.block_named("wheat");
    let farmland = rig.block_named("farmland");
    let stone = rig.block_named("stone");
    rig.set_blocks(vec![
        ([1, GROUND + 1, 0], torch),
        ([2, GROUND, 0], farmland),
        ([2, GROUND + 1, 0], wheat),
        ([-1, GROUND + 1, 0], stone),
    ]);
    rig.set_block([0, GROUND + 1, 0], "water");
    rig.server.ticks(30);

    assert_eq!(
        rig.server.block_at([-1, GROUND + 1, 0]),
        Some("minecraft:stone")
    );
    assert_eq!(rig.depth_at([1, GROUND + 1, 0]), Some(1));
    assert_eq!(rig.depth_at([2, GROUND + 1, 0]), Some(2));

    let dropped: Vec<_> = rig
        .server
        .level()
        .dropped_items()
        .iter()
        .filter_map(|(_, item)| rig.server.level().item_name(item.stack()))
        .collect();
    assert!(dropped.contains(&"minecraft:torch"), "{dropped:?}");
    assert!(dropped.contains(&"minecraft:wheat_seeds"), "{dropped:?}");
}

#[test]
fn water_drops_the_plant_when_it_washes_a_filled_pot() {
    let catalog = catalog().unwrap();
    let block = |name| catalog.blocks.default_state(name).unwrap();
    let air = block("minecraft:air");
    let mut layers = vec![air; 127];
    layers.push(block("minecraft:stone"));
    let mut world = meow_world::World::flat(air, &layers);
    world.load([0, 0], world.generate([0, 0]));
    let pot = [3, GROUND + 1, 0];
    world.set(pot, block("minecraft:flower_pot")).unwrap();
    let plant = NbtTag::Compound(
        [
            (
                "name".to_owned(),
                NbtTag::String("minecraft:cactus".to_owned()),
            ),
            ("states".to_owned(), NbtTag::Compound(Default::default())),
        ]
        .into(),
    );
    let data = NbtTag::Compound(
        [
            ("id".to_owned(), NbtTag::String("FlowerPot".to_owned())),
            ("PlantBlock".to_owned(), plant),
        ]
        .into(),
    );
    world.set_block_data(pot, data).unwrap();
    let mut server = TestServer::with_world(GameMode::Creative, world).unwrap();
    assert_eq!(server.level_mut().install(liquids::module()), Ok(()));
    server.start();
    server.join("Ana");
    server.ticks(4);
    server.console(&format!("fill 2 {} 0 2 {} 0 water", pot[1], pot[1]));
    server.ticks(12);
    assert!(server.level().world().block_data(pot).is_none());
    let level = server.level();
    assert!(
        level
            .dropped_items()
            .iter()
            .any(|(_, item)| { level.item_name(item.stack()) == Some("minecraft:cactus") })
    );
}

#[test]
fn water_keeps_second_layer_of_waterlogged_blocks_and_flows_out() {
    let mut rig = Rig::new(GameMode::Creative);
    let slab = rig.block_named("oak_slab");
    let water = rig.block_named("water");
    let flowing_water = rig
        .server
        .level()
        .with_block_property(rig.block_named("flowing_water"), "liquid_depth", 2)
        .unwrap();

    rig.set_block([0, GROUND + 1, 0], "oak_slab");
    let logged = rig.run(move |level| level.set_second_layer([0, GROUND + 1, 0], water));
    assert_eq!(logged, Ok(()));
    rig.set_block([10, GROUND + 1, 0], "oak_slab");
    let flowing_log =
        rig.run(move |level| level.set_second_layer([10, GROUND + 1, 0], flowing_water));
    assert_eq!(flowing_log, Ok(()));
    rig.server.ticks(20);

    assert_eq!(
        rig.server.level().world().block([0, GROUND + 1, 0]),
        Some(slab)
    );
    assert_eq!(rig.second_depth_at([0, GROUND + 1, 0]), Some(0));
    assert_eq!(rig.depth_at([1, GROUND + 1, 0]), Some(1));

    assert_eq!(
        rig.server.level().world().block([10, GROUND + 1, 0]),
        Some(slab)
    );
    assert_eq!(
        rig.server.level().world().second_layer([10, GROUND + 1, 0]),
        Some(rig.server.level().world().air())
    );
}

#[test]
fn a_waterlogged_bottom_slab_does_not_drip_through_its_closed_face() {
    let mut rig = Rig::new(GameMode::Creative);
    let slab = [0, GROUND + 2, 0];
    let below = [0, GROUND + 1, 0];
    let beside = [1, GROUND + 2, 0];
    let stone = rig.block_named("stone");
    rig.set_blocks(
        [[1, 0], [-1, 0], [0, 1], [0, -1]]
            .map(|[x, z]| ([x, below[1], z], stone))
            .to_vec(),
    );
    rig.set_block(slab, "oak_slab");
    let water = rig.block_named("water");
    assert_eq!(
        rig.run(move |level| level.set_second_layer(slab, water)),
        Ok(())
    );
    rig.server.ticks(12);

    assert_eq!(rig.depth_at(below), None);
    assert_eq!(rig.depth_at(beside), Some(1));
}

#[test]
fn water_falls_through_a_closed_bottom_trapdoor() {
    let mut rig = Rig::new(GameMode::Creative);
    let trapdoor = [0, GROUND + 2, 0];
    let below = [0, GROUND + 1, 0];
    let stone = rig.block_named("stone");
    rig.set_blocks(
        [[1, 0], [-1, 0], [0, 1], [0, -1]]
            .map(|[x, z]| ([x, below[1], z], stone))
            .to_vec(),
    );
    let level = rig.server.level();
    let closed = level
        .with_block_property(rig.block_named("trapdoor"), "open_bit", 0)
        .and_then(|block| level.with_block_property(block, "upside_down_bit", 0))
        .unwrap();
    rig.set_blocks(vec![(trapdoor, closed)]);
    let water = rig.block_named("water");
    assert_eq!(
        rig.run(move |level| level.set_second_layer(trapdoor, water)),
        Ok(())
    );
    rig.server.ticks(9);

    assert_eq!(rig.server.level().world().block(trapdoor), Some(closed));
    assert_eq!(rig.second_depth_at(trapdoor), Some(0));
    assert_eq!(rig.depth_at(below), Some(8));
}

#[test]
fn water_spreads_on_both_sides_of_a_closed_door() {
    let mut rig = Rig::new(GameMode::Creative);
    let door = [0, GROUND + 1, 0];
    let top = [0, GROUND + 2, 0];
    let level = rig.server.level();
    let closed = level
        .with_block_property(rig.block_named("wooden_door"), "open_bit", 0)
        .and_then(|block| level.with_block_property(block, "upper_block_bit", 0))
        .unwrap();
    let upper = level
        .with_block_property(closed, "upper_block_bit", 1)
        .unwrap();
    rig.set_blocks(vec![(door, closed), (top, upper)]);
    let water = rig.block_named("water");
    rig.run(move |level| {
        level.set_second_layer(door, water).unwrap();
        level.set_second_layer(top, water).unwrap();
    });
    rig.server.ticks(6);

    assert_eq!(rig.server.level().world().block(door), Some(closed));
    for [x, z] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        assert_eq!(rig.depth_at([x, door[1], z]), Some(1));
    }
}

#[test]
fn protected_zones_block_liquid_spread() {
    let protected = Zone::between([2, GROUND, -3], [6, GROUND + 5, 3]);
    let zones = Zones::default().with(protected, ZoneRules::protected());
    let mut rig = Rig::with_zones(GameMode::Creative, Some(zones));
    rig.set_block([0, GROUND + 1, 0], "water");
    rig.server.ticks(40);

    assert_eq!(rig.depth_at([1, GROUND + 1, 0]), Some(1));
    assert_eq!(
        rig.server.block_at([2, GROUND + 1, 0]),
        Some("minecraft:air")
    );
}

#[test]
fn unloaded_column_waits_at_the_border_and_continues_when_loaded() {
    let mut rig = Rig::new(GameMode::Creative);
    let border = [79, GROUND + 1, 0];
    let across = [80, GROUND + 1, 0];
    let source = [78, GROUND + 1, 0];
    assert!(rig.server.level().world().is_loaded([4, 0]));
    assert!(!rig.server.level().world().is_loaded([5, 0]));

    rig.set_block(source, "water");
    rig.server.ticks(40);
    assert_eq!(rig.depth_at(border), Some(1));
    assert!(!rig.server.level().world().is_loaded([5, 0]));
    assert_eq!(rig.server.level().world().block(across), None);

    let kept = rig.run(move |level| level.keep_loaded(Zone::between(across, across), |_, _| {}));
    assert_eq!(kept, Ok(()));
    rig.server.ticks(20);
    assert_eq!(rig.depth_at(across), Some(2));
    assert_eq!(rig.depth_at([81, GROUND + 1, 0]), Some(3));
}

#[test]
fn still_water_schedules_nothing() {
    let mut rig = Rig::new(GameMode::Creative);
    let stone = rig.block_named("stone");
    let water = rig.block_named("water");
    let mut basin = Vec::new();
    for x in -1..=10 {
        for z in -1..=10 {
            let is_wall = x == -1 || x == 10 || z == -1 || z == 10;
            let block = if is_wall { stone } else { water };
            basin.push(([x, GROUND + 1, z], block));
        }
    }
    rig.set_blocks(basin);
    let scheduled_all = rig.run(|level| {
        Zone::between([-32, 100, -32], [31, 140, 31])
            .blocks()
            .take(MAX_SCHEDULED_BLOCKS)
            .all(|place| level.schedule(place, 2))
    });
    assert!(scheduled_all);
    while rig.settled.try_recv().is_ok() {}
    rig.server.ticks(10);
    assert!(rig.settled.try_recv().is_err());
}

#[test]
fn hasty_buckets_never_empty_an_infinite_pool() {
    let mut rig = Rig::new(GameMode::Creative);
    let ana = rig.ana();
    let [left, middle, right] = [1, 2, 3].map(|x| [x, GROUND + 1, 2]);
    for x in [1, 3] {
        assert!(rig.server.hold(ana, "water_bucket", 1));
        rig.server.click_block(ana, [x, GROUND, 2]);
        rig.server.ticks(5);
    }
    rig.server.ticks(10);
    assert_eq!(rig.depth_at(middle), Some(0));
    assert!(rig.server.hold(ana, "bucket", 1));
    for wait in [1, 2, 3, 4, 5, 6, 7, 2, 1, 3] {
        for face in 1..6 {
            rig.server.click_face(ana, middle, face);
            rig.server.ticks(wait);
            assert_eq!([left, right].map(|place| rig.depth_at(place)), [Some(0); 2]);
        }
    }
    rig.server.ticks(7);
    assert_eq!(rig.depth_at(middle), Some(0));
}

#[test]
fn buckets_place_waterlog_and_scoop_in_survival() {
    let protected = Zone::between([8, GROUND, -2], [12, GROUND + 5, 2]);
    let zones = Zones::default().with(protected, ZoneRules::protected());
    let mut rig = Rig::with_zones(GameMode::Survival, Some(zones));
    let ana = rig.ana();
    let held_name = |rig: &Rig| -> Option<String> {
        let held = rig.server.player(ana)?.inventory().held()?;
        rig.server.level().item_name(held).map(str::to_owned)
    };

    assert!(rig.server.hold(ana, "water_bucket", 1));
    rig.server.click_block(ana, [2, GROUND, 2]);
    rig.server.ticks(10);
    assert_eq!(
        rig.server.block_at([2, GROUND + 1, 2]),
        Some("minecraft:water")
    );
    assert_eq!(held_name(&rig).as_deref(), Some("minecraft:bucket"));

    rig.server.click_block(ana, [2, GROUND + 1, 2]);
    rig.server.ticks(15);
    assert_eq!(
        rig.server.block_at([2, GROUND + 1, 2]),
        Some("minecraft:air")
    );
    assert_eq!(held_name(&rig).as_deref(), Some("minecraft:water_bucket"));

    rig.set_block([3, GROUND + 1, 0], "oak_slab");
    rig.server.ticks(3);
    rig.server.click_block(ana, [3, GROUND + 1, 0]);
    rig.server.ticks(10);
    assert_eq!(rig.second_depth_at([3, GROUND + 1, 0]), Some(0));
    assert_eq!(rig.depth_at([4, GROUND + 1, 0]), Some(1));
    assert_eq!(held_name(&rig).as_deref(), Some("minecraft:bucket"));

    rig.server.click_block(ana, [3, GROUND + 1, 0]);
    rig.server.ticks(15);
    assert_eq!(
        rig.server.level().world().second_layer([3, GROUND + 1, 0]),
        Some(rig.server.level().world().air())
    );
    assert_eq!(held_name(&rig).as_deref(), Some("minecraft:water_bucket"));

    assert!(rig.server.hold(ana, "lava_bucket", 1));
    rig.server.click_block(ana, [-2, GROUND, 2]);
    rig.server.ticks(5);
    assert_eq!(
        rig.server.block_at([-2, GROUND + 1, 2]),
        Some("minecraft:lava")
    );
    assert_eq!(held_name(&rig).as_deref(), Some("minecraft:bucket"));

    rig.server.walk_to(ana, [6.0, 64.0, 0.0]);
    assert!(rig.server.hold(ana, "water_bucket", 1));
    rig.server.click_block(ana, [9, GROUND, 0]);
    rig.server.ticks(5);
    assert_eq!(
        rig.server.block_at([9, GROUND + 1, 0]),
        Some("minecraft:air")
    );
    assert_eq!(held_name(&rig).as_deref(), Some("minecraft:water_bucket"));
}

#[test]
fn a_bucket_leaves_the_far_side_of_a_reachable_block_alone() {
    let mut rig = Rig::new(GameMode::Survival);
    let ana = rig.ana();
    let near = [6, GROUND + 1, 0];
    let far = [7, GROUND + 1, 0];
    rig.set_block(near, "stone");
    assert!(rig.server.hold(ana, "water_bucket", 1));
    rig.server.click_face(ana, near, 5);
    rig.server.ticks(2);
    assert_eq!(rig.depth_at(far), None);
    let level = rig.server.level();
    assert_eq!(
        level
            .player(ana)
            .unwrap()
            .inventory()
            .held()
            .and_then(|stack| level.item_name(stack)),
        Some("minecraft:water_bucket"),
    );
}

#[test]
fn a_filled_bucket_without_room_falls_to_the_ground() {
    let mut rig = Rig::new(GameMode::Survival);
    let ana = rig.ana();
    rig.set_block([2, GROUND + 1, 2], "water");
    let dirt = rig.server.level().item("dirt", 64);
    let buckets = rig.server.level().item("bucket", 2);
    rig.run(move |level| {
        if let Some(mut player) = level.player(ana) {
            for slot in 1..36 {
                player.set_item(slot, dirt.clone());
            }
            player.set_item(0, buckets);
        }
    });
    rig.server.select(ana, 0);
    rig.server.click_block(ana, [2, GROUND + 1, 2]);
    rig.server.ticks(3);
    let held = rig.server.player(ana).unwrap().inventory().held();
    assert_eq!(held.map(|held| held.count), Some(1));
    let level = rig.server.level();
    let fallen: Vec<_> = level
        .dropped_items()
        .iter()
        .map(|(_, item)| level.item_name(item.stack()))
        .collect();
    assert_eq!(fallen, [Some("minecraft:water_bucket")]);
}

struct Fountain(Option<[i32; 3]>);

impl Module for Fountain {
    type Player = ();

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        let water = level.block("water").unwrap();
        let is_placed = |place: &mut [i32; 3]| level.set_block(*place, water).is_ok();
        self.0.take_if(is_placed);
    }
}

fn open_other(server: &mut TestServer, fountain: Option<Fountain>) {
    let opened = server.add_world_with("other", GameMode::Creative, |level| {
        level.install(liquids::module())?;
        fountain.map_or(Ok(()), |fountain| level.install(fountain))
    });
    assert!(opened.is_ok());
    server.start();
    server.console("world tp other Ana");
    server.ticks(4);
}

#[test]
fn water_keeps_flowing_after_the_world_closes_and_opens() {
    let source = [4, GROUND + 1, 0];
    let depth = |server: &TestServer, away: i32| {
        let level = server.world("other")?;
        let block = level.world().block([4 + away, GROUND + 1, 0])?;
        level.block_property(block, "liquid_depth")
    };
    let reached = |server: &TestServer| {
        let far = (1..=7).take_while(|away| depth(server, *away).is_some());
        far.count()
    };
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    server.start();
    server.join("Ana");

    open_other(&mut server, Some(Fountain(Some(source))));
    server.ticks(12);
    let before = reached(&server);
    assert!((1..7).contains(&before), "{before}");
    server.console("world tp world Ana");
    server.save();
    server.close_world("other");

    open_other(&mut server, None);
    assert!(reached(&server) < 7);
    server.ticks(60);
    assert_eq!(depth(&server, 7), Some(7));

    server.save();
    let world = server.world("other").unwrap().world();
    let is_calm = |column| world.pending(column).is_some_and(BTreeSet::is_empty);
    assert!(world.positions().all(is_calm));
}

#[test]
fn liquids_advance_and_dry_one_block_per_delay() {
    for (name, delay, reach) in [("water", 5, 7), ("lava", 30, 3)] {
        let mut rig = Rig::new(GameMode::Creative);
        let is_air =
            |rig: &Rig, dx| rig.server.block_at([dx, GROUND + 1, 0]) == Some("minecraft:air");
        rig.set_block([0, GROUND + 1, 0], name);
        rig.server.ticks(1);
        rig.server.ticks(delay * reach - 1);
        assert!(is_air(&rig, reach.cast_signed()), "{name} came early");
        rig.server.ticks(1);
        assert!(!is_air(&rig, reach.cast_signed()), "{name} came late");

        rig.set_block([0, GROUND + 1, 0], "air");
        rig.server.ticks(1);
        rig.server.ticks(delay * reach);
        assert!(
            (0..=reach).all(|dx| is_air(&rig, dx.cast_signed())),
            "{name} stayed"
        );
    }
}

#[test]
fn bottles_fill_from_a_source_and_keep_the_water() {
    let mut rig = Rig::new(GameMode::Survival);
    let ana = rig.ana();
    let source = [2, GROUND + 1, 2];
    rig.set_block(source, "water");
    assert!(rig.server.hold(ana, "glass_bottle", 2));
    rig.server.click_block(ana, source);
    let player = rig.server.player(ana).unwrap();
    assert_eq!(player.inventory().held().unwrap().count, 1);
    let level = rig.server.level();
    let potion = (0..36)
        .filter_map(|slot| player.inventory().slot(slot))
        .find(|item| level.item_name(item) == Some("minecraft:potion"))
        .unwrap();
    assert_eq!((potion.count, potion.metadata), (1, 0));
    assert_eq!(rig.depth_at(source), Some(0));

    rig.server.ticks(5);
    rig.server.click_block(ana, source);
    let held = rig.server.player(ana).unwrap().inventory().held().unwrap();
    assert_eq!(rig.server.level().item_name(held), Some("minecraft:potion"));
    assert_eq!((held.count, held.metadata), (1, 0));
    assert_eq!(rig.depth_at(source), Some(0));
}

#[test]
fn refused_bottle_fills_restore_the_held_slot() {
    let position = [2, GROUND + 1, 2];
    let zones = Zones::default().with(Zone::between(position, position), ZoneRules::protected());
    let mut rig = Rig::with_zones(GameMode::Survival, Some(zones));
    let ana = rig.ana();
    rig.set_block(position, "water");
    assert!(rig.server.hold(ana, "glass_bottle", 1));
    rig.server.packets(ana);
    rig.server.click_block(ana, position);
    let held = rig.server.player(ana).unwrap().inventory().held().unwrap();
    assert_eq!(
        rig.server.level().item_name(held),
        Some("minecraft:glass_bottle")
    );
    let bottle = held.network_id;
    assert!(rig.server.packets(ana).iter().any(|packet| {
        matches!(packet, meow_protocol::GamePacket::InventorySlot(slot)
            if slot.slot == 0 && slot.item.stack.network_id == bottle && slot.item.stack.count == 1)
    }));
    assert_eq!(rig.depth_at(position), Some(0));
}

#[test]
fn broken_ice_leaves_water_only_when_something_holds_it_and_without_silk_touch() {
    let mut rig = Rig::new(GameMode::Survival);
    let ana = rig.ana();
    let place = [2, GROUND + 1, 0];
    let high = [2, GROUND + 3, 2];
    let flower = [1, GROUND + 2, 2];
    rig.set_block([1, GROUND + 1, 2], "dandelion");
    for (position, enchantment, left) in [
        (place, None, "minecraft:water"),
        (high, None, "minecraft:air"),
        (flower, None, "minecraft:air"),
        (place, Some("silk_touch"), "minecraft:air"),
    ] {
        rig.set_block(position, "ice");
        rig.server.console("clear Ana");
        assert!(rig.server.hold(ana, "diamond_pickaxe", 1));
        if let Some(enchantment) = enchantment {
            rig.server.console(&format!("enchant Ana {enchantment}"));
        }
        rig.server.ticks(10);
        rig.server.mine_block(ana, position, 20);
        rig.server.ticks(1);
        assert_eq!(rig.server.block_at(position), Some(left));
        rig.set_block(position, "air");
        rig.server.ticks(60);
    }
}

#[test]
fn a_bucket_used_on_a_cauldron_does_not_pour_or_scoop_beside_it() {
    let mut rig = Rig::new(GameMode::Survival);
    let ana = rig.ana();
    let cauldron = [2, GROUND + 1, 0];
    let above = [2, GROUND + 2, 0];
    rig.set_block(cauldron, "cauldron");
    for (given, left) in [
        ("water_bucket", "bucket"),
        ("bucket", "water_bucket"),
        ("lava_bucket", "bucket"),
        ("bucket", "lava_bucket"),
    ] {
        rig.server.console("clear Ana");
        assert!(rig.server.hold(ana, given, 1));
        rig.server.ticks(10);
        rig.server.click_block(ana, cauldron);
        rig.server.ticks(5);
        assert_eq!(rig.server.block_at(above), Some("minecraft:air"), "{given}");
        let left = rig.server.level().item(left, 1).unwrap().network_id;
        let held = rig.server.player(ana).unwrap().inventory().held().cloned();
        assert_eq!(held.map(|held| held.network_id), Some(left), "{given}");
        rig.server.ticks(60);
    }
}
