use std::collections::BTreeMap;
use std::fmt::{Debug, Write};
use std::hash::{DefaultHasher, Hasher};
use std::sync::Arc;
use std::thread;

use meow_gameplay::with_features;
use meow_player::{Modules, PlayerId, PlayerProfile};
use meow_protocol::{GameMode, GamePacket, Skin};
use meow_testing::{GROUND, TestServer};

const NAMES: [&str; 3] = ["Ana", "Ben", "Eva"];
const FLOOR: i32 = GROUND + 1;
const STEPS: u32 = 300;
const SEEDS: u64 = 3;
const REACH: i32 = 5;
const STEPS_PER_LOOK: u32 = 5;
const LAID: [&str; 10] = [
    "sand",
    "gravel",
    "oak_leaves",
    "netherrack",
    "oak_log",
    "chest",
    "furnace",
    "water",
    "lava",
    "air",
];
const HELD: [&str; 14] = [
    "flint_and_steel",
    "tnt",
    "snowball",
    "egg",
    "ender_pearl",
    "experience_bottle",
    "bone_meal",
    "wheat_seeds",
    "diamond_hoe",
    "water_bucket",
    "bucket",
    "oak_sapling",
    "fishing_rod",
    "sand",
];

struct Digest(DefaultHasher);

impl Write for Digest {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.write(text.as_bytes());
        Ok(())
    }
}

impl Digest {
    fn add(&mut self, seen: &impl Debug) {
        write!(self, "{seen:?};").unwrap();
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let limit = u64::try_from(limit).unwrap();
        usize::try_from((mixed ^ (mixed >> 31)) % limit).unwrap()
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }

    fn place(&mut self) -> [i32; 3] {
        let mut near = |from: i32, count| from + i32::try_from(self.below(count)).unwrap();
        [near(-REACH, 11), near(GROUND, 3), near(-REACH, 11)]
    }
}

struct Playground {
    server: TestServer,
    dice: Dice,
    digest: Digest,
    players: [Option<PlayerId>; 3],
    kinds: BTreeMap<String, u32>,
}

fn profile(player: usize) -> PlayerProfile {
    let number = u8::try_from(player + 1).unwrap();
    PlayerProfile {
        name: NAMES[player].to_owned(),
        uuid: [number; 16],
        xuid: number.to_string(),
        play_fab_id: String::new(),
        skin: Arc::new(Skin::default()),
    }
}

impl Playground {
    fn new(seed: u64) -> Self {
        let mut setup = Modules::default().prepare().unwrap();
        let modules = with_features(Modules::default(), &mut setup, |_| true).unwrap();
        let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
        let there = |level: &mut _| modules.install_in(level);
        server
            .add_world_with("arena", GameMode::Survival, there)
            .unwrap();
        server.start();
        let mut playground = Self {
            server,
            dice: Dice(seed),
            digest: Digest(DefaultHasher::new()),
            players: [None; 3],
            kinds: BTreeMap::new(),
        };
        for player in 0..NAMES.len() {
            playground.join(player);
        }
        playground.server.ticks(20);
        playground
    }

    fn join(&mut self, player: usize) {
        self.players[player] = Some(self.server.join_as(profile(player)));
    }

    fn step(&mut self) {
        let player = self.dice.below(NAMES.len());
        let Some(id) = self.players[player] else {
            return self.join(player);
        };
        let name = NAMES[player];
        let place = self.dice.place();
        let [x, y, z] = place;
        match self.dice.below(20) {
            0..=3 => {
                let block = self.dice.pick(&LAID);
                let line = format!("fill {x} {y} {z} {x} {y} {z} {block}");
                self.server.console(&line);
            }
            4..=8 => {
                let item = self.dice.pick(&HELD);
                self.server.console(&format!("clear {name}"));
                self.server.hold(id, item, 1);
                self.server.click_block(id, place);
                self.server.click_air(id);
            }
            9 => {
                self.server.hold(id, "flint_and_steel", 1);
                let line = format!("fill {x} {FLOOR} {z} {x} {FLOOR} {z} tnt");
                self.server.console(&line);
                self.server.click_block(id, [x, FLOOR, z]);
            }
            10 => self.server.drop_held(id),
            11 => {
                self.server.console(&format!("gamemode creative {name}"));
                self.server.break_block(id, place);
                self.server.console(&format!("gamemode survival {name}"));
            }
            12 => {
                let other = self.players[self.dice.below(NAMES.len())];
                if let Some(other) = other.filter(|other| *other != id) {
                    self.server.attack(id, other);
                }
            }
            13 => {
                let world = self.dice.pick(&["world", "arena"]);
                self.server.console(&format!("world tp {world} {name}"));
            }
            14 => {
                self.server.save();
                self.server.leave(id);
                self.players[player] = None;
            }
            15 => {
                self.server.console(&format!("tp {name} 0 {FLOOR} 0"));
            }
            _ => {
                let ticks = u32::try_from(self.dice.below(40)).unwrap();
                self.server.ticks(ticks);
            }
        }
        self.server.tick();
        let dead = |id: &PlayerId| {
            let session = self.server.player(*id);
            session.is_some_and(|session| session.health() <= 0.0)
        };
        for id in self
            .players
            .into_iter()
            .flatten()
            .filter(dead)
            .collect::<Vec<_>>()
        {
            self.server.respawn(id);
        }
    }

    fn look(&mut self) -> u64 {
        for player in 0..NAMES.len() {
            let Some(id) = self.players[player] else {
                let stored = self.server.stored(&profile(player).account());
                self.digest.add(&stored);
                continue;
            };
            let packets = self.server.packets(id);
            self.digest.add(&packets);
            for packet in &packets {
                if let GamePacket::AddActor(actor) = packet {
                    *self.kinds.entry(actor.kind.clone()).or_default() += 1;
                }
            }
            let items = self.server.player(id).map(|session| {
                let items = session.inventory().items();
                (items, session.health(), session.hunger())
            });
            self.digest.add(&items);
        }
        for x in -REACH..=REACH {
            for z in -REACH..=REACH {
                for y in GROUND - 2..GROUND + 4 {
                    self.digest.add(&self.server.block_at([x, y, z]));
                }
            }
        }
        self.digest.0.finish()
    }
}

fn play(seed: u64) -> (Vec<u64>, BTreeMap<String, u32>) {
    let mut playground = Playground::new(seed);
    let looks = (0..STEPS / STEPS_PER_LOOK).map(|_| {
        for _ in 0..STEPS_PER_LOOK {
            playground.step();
        }
        playground.look()
    });
    (looks.collect(), playground.kinds)
}

#[test]
fn the_same_game_always_ends_the_same_way() {
    let alone = play(0).0;
    let games: Vec<_> = thread::scope(|scope| {
        let games = (0..SEEDS * 2).map(|game| scope.spawn(move || play(game % SEEDS)));
        let games: Vec<_> = games.collect();
        games.into_iter().map(|game| game.join().unwrap()).collect()
    });
    let (first, second) = games.split_at(usize::try_from(SEEDS).unwrap());
    assert_eq!(first[0].0, alone);
    let mut kinds: BTreeMap<&str, u32> = BTreeMap::new();
    for (seed, (one, other)) in first.iter().zip(second).enumerate() {
        let differs = one
            .0
            .iter()
            .zip(&other.0)
            .position(|(one, other)| one != other);
        assert_eq!(differs, None, "game {seed} went another way at this look");
        assert!(seed == 0 || one.0 != alone, "game {seed} saw nothing new");
        for (kind, count) in &one.1 {
            *kinds.entry(kind).or_default() += count;
        }
    }
    for kind in ["tnt", "falling_block", "snowball"] {
        let shown = kinds.get(format!("minecraft:{kind}").as_str()).copied();
        assert!(shown.is_some(), "never saw {kind}: {kinds:?}");
    }
}
