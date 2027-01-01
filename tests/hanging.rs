use meow_gameplay::plants;
use meow_nbt::NbtTag;
use meow_player::PlayerId;
use meow_protocol::GameMode;
use meow_testing::{GROUND, TestServer};

const WALL: [i32; 3] = [2, GROUND + 2, 0];
const EYES: i32 = GROUND + 2;
const SIDES: [(u8, [i32; 3], i32); 4] = [
    (2, [2, EYES, -1], 0),
    (3, [2, EYES, 1], 2),
    (4, [1, EYES, 0], 3),
    (5, [3, EYES, 0], 1),
];

fn beside(block: &str) -> (TestServer, PlayerId) {
    let mut server = match TestServer::new(GameMode::Survival) {
        Ok(server) => server,
        Err(err) => unreachable!("{err}"),
    };
    assert_eq!(server.level_mut().install(plants::module()), Ok(()));
    server.start();
    let ana = server.join("Ana");
    let [x, y, z] = WALL;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} {block}"));
    server.ticks(5);
    (server, ana)
}

fn property(server: &TestServer, position: [i32; 3], name: &str) -> Option<i32> {
    let block = server.level().terrain().block(position)?;
    server.level().block_property(block, name)
}

fn field(server: &TestServer, position: [i32; 3], name: &str) -> Option<NbtTag> {
    server
        .level()
        .world()
        .block_data(position)?
        .get(name)
        .cloned()
}

#[test]
fn cocoa_hangs_from_each_side_of_jungle_wood_and_falls_without_it() {
    for (face, place, direction) in SIDES {
        let (mut server, ana) = beside("jungle_log");
        assert!(server.hold(ana, "cocoa_beans", 2));
        server.click_face(ana, WALL, face);
        server.ticks(2);
        assert_eq!(server.block_at(place), Some("minecraft:cocoa"), "{face}");
        assert_eq!(property(&server, place, "direction"), Some(direction));
        assert!(server.level().is_supported(place));
        let [x, y, z] = WALL;
        server.console(&format!("fill {x} {y} {z} {x} {y} {z} air"));
        server.ticks(5);
        assert!(!server.level().is_supported(place));
    }
}

#[test]
fn cocoa_refuses_other_wood_and_ripens_with_bone_meal() {
    let (face, place, _) = SIDES[1];
    let (mut server, ana) = beside("oak_log");
    assert!(server.hold(ana, "cocoa_beans", 2));
    server.click_face(ana, WALL, face);
    assert_eq!(server.block_at(place), Some("minecraft:air"));
    let (mut server, ana) = beside("jungle_log");
    assert!(server.hold(ana, "cocoa_beans", 2));
    server.click_face(ana, WALL, face);
    server.ticks(6);
    assert!(server.hold(ana, "bone_meal", 5));
    for age in [1, 2, 2] {
        server.click_face(ana, place, face);
        server.ticks(6);
        assert_eq!(property(&server, place, "age"), Some(age));
    }
}

#[test]
fn a_banner_stands_on_the_floor_or_hangs_from_a_wall_with_its_colour() {
    let (mut server, ana) = beside("stone");
    let above = [WALL[0], WALL[1] + 1, WALL[2]];
    assert!(server.hold(ana, "banner", 5));
    server.click_face(ana, WALL, 1);
    server.ticks(6);
    assert_eq!(server.block_at(above), Some("minecraft:standing_banner"));
    for (face, place, _) in SIDES {
        server.click_face(ana, WALL, face);
        server.ticks(6);
        assert_eq!(server.block_at(place), Some("minecraft:wall_banner"));
        let facing = property(&server, place, "facing_direction");
        assert_eq!(facing, Some(i32::from(face)));
        let id = field(&server, place, "id");
        assert_eq!(id, Some(NbtTag::String("Banner".to_owned())));
        assert_eq!(field(&server, place, "Base"), Some(NbtTag::Int(0)));
    }
    let [x, y, z] = WALL;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} air"));
    server.ticks(5);
    assert!(!server.level().is_supported(above));
}

#[test]
fn small_dripleaf_stands_on_clay() {
    for (ground, is_placed) in [("clay", true), ("moss_block", true), ("stone", false)] {
        let (mut server, ana) = beside(ground);
        assert!(server.hold(ana, "small_dripleaf_block", 2));
        server.click_face(ana, WALL, 1);
        server.ticks(2);
        for height in [1, 2] {
            let place = [WALL[0], WALL[1] + height, WALL[2]];
            let block = server.block_at(place);
            let is_there = block == Some("minecraft:small_dripleaf_block");
            assert_eq!(is_there, is_placed, "{ground} {block:?}");
        }
    }
}
