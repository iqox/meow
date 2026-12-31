use meow_gameplay::experience;
use meow_player::{Control, Experience, Module, PlayerId};
use meow_protocol::{AddActor, GameMode, GamePacket};
use meow_testing::TestServer;

const DROP: [f32; 3] = [4.5, 67.0, 4.5];

struct Drops(Vec<[f32; 3]>);

impl Module for Drops {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        for position in std::mem::take(&mut self.0) {
            level.drop_experience(position, 1);
        }
    }
}

const FASTEST_STEP: f32 = 0.6;

fn orbs(packets: &[GamePacket]) -> impl Iterator<Item = &AddActor> {
    packets.iter().filter_map(|packet| match packet {
        GamePacket::AddActor(actor) if actor.kind == "minecraft:xp_orb" => Some(actor.as_ref()),
        _ => None,
    })
}

fn orb_bytes(packets: &[GamePacket], id: u64) -> usize {
    let mut encoded = Default::default();
    for packet in packets {
        let is_orb = match packet {
            GamePacket::AddActor(actor) => actor.runtime_id == id,
            GamePacket::MoveActorAbsolute(actor) => actor.runtime_id == id,
            GamePacket::SetActorData(actor) => actor.runtime_id == id,
            GamePacket::RemoveActor(actor) => u64::try_from(actor.unique_id) == Ok(id),
            _ => false,
        };
        if is_orb {
            packet.encode(&mut encoded).unwrap();
        }
    }
    encoded.len()
}

fn xp(server: &TestServer, player: PlayerId) -> Experience {
    server.player(player).unwrap().experience()
}

fn drop_orbs(server: &mut TestServer, positions: Vec<[f32; 3]>) {
    assert_eq!(server.level_mut().install(Drops(positions)), Ok(()));
    server.start();
}

#[test]
fn experience_orbs_rise_in_water() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let observer = server.join("Ana");
    server.walk_to(observer, [0.5, 64.0, -7.5]);
    server.console("fill 4 64 4 4 67 4 water");
    server.packets(observer);
    drop_orbs(&mut server, vec![DROP]);
    server.ticks(8);

    let packets = server.packets(observer);
    let id = orbs(&packets).next().unwrap().runtime_id;
    let moves: Vec<_> = packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == id => {
                Some(actor.position[1])
            }
            _ => None,
        })
        .collect();
    assert!(moves.len() >= 6);
    assert!(moves.windows(2).all(|pair| pair[1] > pair[0]));
    println!("per viewer in water: {} orb bytes", orb_bytes(&packets, id));
}

#[test]
fn a_merged_orb_tells_viewers_how_much_experience_it_contains() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let observer = server.join("Ana");
    server.walk_to(observer, [0.5, 64.0, -7.5]);
    drop_orbs(&mut server, vec![DROP; 24]);
    server.tick();

    let packets = server.packets(observer);
    let orb = orbs(&packets).next().unwrap();
    assert_eq!(
        orb.metadata.0.get(&15),
        Some(&meow_protocol::MetadataValue::Int(24))
    );
    println!(
        "per viewer at spawn: {} orb bytes",
        orb_bytes(&packets, orb.runtime_id)
    );
    drop_orbs(&mut server, vec![orb.position; 3]);
    server.tick();
    let updates = server.packets(observer);
    assert!(updates.iter().any(|packet| matches!(
        packet,
        GamePacket::SetActorData(data) if data.runtime_id == orb.runtime_id
            && data.metadata.0.get(&15) == Some(&meow_protocol::MetadataValue::Int(27))
    )));
    println!(
        "per viewer after merging: {} orb bytes",
        orb_bytes(&updates, orb.runtime_id)
    );
}

#[test]
fn saved_experience_orbs_keep_their_value_and_remaining_life() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    let observer = server.join("Ana");
    server.walk_to(observer, [0.5, 64.0, -7.5]);
    drop_orbs(&mut server, vec![DROP; 24]);
    server.ticks(5_950);
    server.level_mut().request_save();
    let saved = server.level_mut().take_unsaved().unwrap();
    let original = server.level().world();
    let mut world = meow_world::World::new(
        original.air(),
        original.seed(),
        original.generator().clone(),
    );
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
    assert_eq!(world.entities([0, 0]).len(), 1);
    let mut restarted = TestServer::with_world(GameMode::Survival, world).unwrap();
    let observer = restarted.join("Ana");
    restarted.tick();
    let packets = restarted.packets(observer);
    let orb = orbs(&packets).next().unwrap();
    assert_eq!(
        orb.metadata.0.get(&15),
        Some(&meow_protocol::MetadataValue::Int(24))
    );
    restarted.ticks(55);
    assert!(restarted.packets(observer).iter().any(|packet| matches!(
        packet, GamePacket::RemoveActor(actor) if u64::try_from(actor.unique_id) == Ok(orb.runtime_id)
    )));
}

#[test]
fn merged_experience_falls_waits_and_flies_with_few_bytes_per_viewer() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    assert_eq!(server.level_mut().install(experience::module()), Ok(()));
    server.start();
    let ana = server.join("Ana");
    let leo = server.join("Leo");
    for id in [ana, leo] {
        server.walk_to(id, [0.5, 64.0, -7.5]);
    }
    server.ticks(20);
    for id in [ana, leo] {
        server.packets(id);
    }

    assert_eq!(server.level_mut().install(Drops(vec![DROP; 24])), Ok(()));
    server.start();
    server.ticks(30);
    let falling = server.packets(ana);
    let seen: Vec<_> = orbs(&falling).collect();
    assert_eq!(seen.len(), 1);
    let orb = seen[0].runtime_id;
    assert!(falling.iter().any(|packet| {
        matches!(packet, GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == orb
            && (actor.position[1] - 64.125).abs() < 0.01)
    }));
    let falling_other = server.packets(leo);
    assert_eq!(orb_bytes(&falling, orb), orb_bytes(&falling_other, orb));
    assert_eq!(xp(&server, ana), Experience::default());
    server.ticks(20);
    assert_eq!(orb_bytes(&server.packets(ana), orb), 0);
    assert_eq!(orb_bytes(&server.packets(leo), orb), 0);

    server.walk_to(ana, [1.5, 64.0, 4.5]);
    server.ticks(50);
    let flying = server.packets(ana);
    assert!(flying.iter().any(|packet| {
        matches!(packet, GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == orb
            && actor.position[0] < 4.0)
    }));
    assert!(flying.iter().any(|packet| {
        matches!(packet, GamePacket::RemoveActor(actor) if u64::try_from(actor.unique_id) == Ok(orb))
    }));
    let path: Vec<_> = flying
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::MoveActorAbsolute(actor) if actor.runtime_id == orb => Some(actor.position),
            _ => None,
        })
        .collect();
    let longest = path.windows(2).map(|pair| {
        let [x, _, z] = std::array::from_fn(|axis| pair[1][axis] - pair[0][axis]);
        x.hypot(z)
    });
    assert!(longest.fold(0.0, f32::max) <= FASTEST_STEP);
    assert_eq!(xp(&server, ana), Experience::default().plus(24));
    assert_eq!(xp(&server, leo), Experience::default());
    let flying_other = server.packets(leo);
    let fall_bytes = orb_bytes(&falling, orb);
    let fly_bytes = orb_bytes(&flying, orb);
    assert_eq!(fly_bytes, orb_bytes(&flying_other, orb));
    println!("per viewer: {fall_bytes} bytes falling, {fly_bytes} flying and removed");
    assert!(fall_bytes + fly_bytes <= 900);
}

#[test]
fn a_full_chunk_folds_extra_experience_into_an_existing_orb() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    assert_eq!(server.level_mut().install(experience::module()), Ok(()));
    server.start();
    let ana = server.join("Ana");
    server.walk_to(ana, [0.5, 64.0, -7.5]);
    server.ticks(20);
    server.packets(ana);

    let mut positions = Vec::new();
    for x in [2.5, 5.5, 8.5, 11.5] {
        for z in [2.5, 5.5, 8.5, 11.5] {
            positions.push([x, 64.5, z]);
        }
    }
    positions.push([13.5, 64.5, 13.5]);
    assert_eq!(server.level_mut().install(Drops(positions)), Ok(()));
    server.start();
    server.tick();
    assert_eq!(orbs(&server.packets(ana)).count(), 16);
    for x in [2.5, 5.5, 8.5, 11.5] {
        for z in [2.5, 5.5, 8.5, 11.5] {
            server.walk_to(ana, [x, 64.0, z]);
            server.ticks(12);
        }
    }
    assert_eq!(xp(&server, ana), Experience::default().plus(17));
}

#[test]
fn nearby_experience_joins_across_chunk_edges() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    assert_eq!(server.level_mut().install(experience::module()), Ok(()));
    server.start();
    let ana = server.join("Ana");
    server.walk_to(ana, [0.5, 64.0, -7.5]);
    server.ticks(20);
    server.packets(ana);

    let positions = vec![[-0.25, 64.5, 0.25], [0.25, 64.5, -0.25]];
    assert_eq!(server.level_mut().install(Drops(positions)), Ok(()));
    server.start();
    server.tick();
    assert_eq!(orbs(&server.packets(ana)).count(), 1);
    server.walk_to(ana, [0.0, 64.0, 0.0]);
    server.ticks(20);
    assert_eq!(xp(&server, ana), Experience::default().plus(2));
}

#[test]
fn an_orb_reaches_a_player_across_a_full_chunk_border() {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    assert_eq!(server.level_mut().install(experience::module()), Ok(()));
    server.start();
    let ana = server.join("Ana");
    server.walk_to(ana, [0.5, 64.0, -7.5]);
    server.ticks(20);
    server.packets(ana);

    let mut positions = vec![[-0.8, 64.5, 4.5]];
    for x in [9.0, 11.0, 13.0, 15.0] {
        for z in [8.0, 10.0, 12.0, 14.0] {
            positions.push([x, 64.5, z]);
        }
    }
    drop_orbs(&mut server, positions);
    server.ticks(30);
    let seen = server.packets(ana);
    let ids: Vec<_> = orbs(&seen).map(|orb| orb.runtime_id).collect();
    assert_eq!(ids.len(), 17);

    server.walk_to(ana, [2.5, 64.0, 4.5]);
    server.ticks(60);
    let flying = server.packets(ana);
    let bytes: usize = ids.iter().map(|&id| orb_bytes(&flying, id)).sum();
    println!("per viewer across a full border: {bytes} orb bytes");
    assert!(bytes <= 400);
    assert_eq!(orbs(&flying).count(), 0);
    assert_eq!(xp(&server, ana), Experience::default().plus(2));
}

fn collect_after_old_orbs_would_expire(old: Vec<[f32; 3]>, fresh: [f32; 3], collector: [f32; 3]) {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    assert_eq!(server.level_mut().install(experience::module()), Ok(()));
    server.start();
    let ana = server.join("Ana");
    server.walk_to(ana, [0.5, 64.0, -7.5]);
    server.ticks(20);
    server.packets(ana);

    let count = old.len();
    drop_orbs(&mut server, old);
    server.ticks(5_980);
    assert_eq!(orbs(&server.packets(ana)).count(), count);
    drop_orbs(&mut server, vec![fresh]);
    server.ticks(30);
    assert_eq!(xp(&server, ana), Experience::default());
    server.walk_to(ana, [collector[0], 64.0, 0.5]);
    server.tick();
    server.walk_to(ana, collector);
    server.ticks(30);
    assert_eq!(server.player(ana).unwrap().position(), collector);
    assert_eq!(xp(&server, ana), Experience::default().plus(2));
}

#[test]
fn a_fresh_drop_renews_a_nearby_orb() {
    collect_after_old_orbs_would_expire(vec![DROP], [4.5, 64.125, 4.5], [4.5, 64.0, 4.5]);
}

#[test]
fn a_fresh_drop_renews_an_orb_even_in_a_full_chunk() {
    let mut positions = Vec::new();
    for x in [2.5, 5.5, 8.5, 11.5] {
        for z in [2.5, 5.5, 8.5, 11.5] {
            positions.push([x, 64.5, z]);
        }
    }
    collect_after_old_orbs_would_expire(positions, [13.5, 64.5, 13.5], [11.5, 64.0, 11.5]);
}

#[test]
fn an_orb_that_falls_into_an_older_one_preserves_its_remaining_time() {
    collect_after_old_orbs_would_expire(vec![DROP], [4.5, 66.0, 4.5], [4.5, 64.0, 4.5]);
}
