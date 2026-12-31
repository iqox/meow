use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use meow_nbt::NbtTag;
use meow_protocol::{GameMode, GamePacket, MetadataValue};
use meow_testing::{TestServer, catalog};
use meow_world::{BlockUpgrades, World};

const AT: [f32; 3] = [2.5, 64.0, 0.5];

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn indexed_vanilla_actors_survive_a_save_and_keep_their_identity_and_extra_fields() {
    use meow_binary::Writer;
    use meow_nbt::NbtEncoding::LittleEndian;
    use meow_storage::{MAX_SNAPSHOT_BYTES, Storage};
    use meow_world::{Column, UnsavedColumn};

    let folder =
        Folder(std::env::temp_dir().join(format!("meow-mob-actors-{}", std::process::id())));
    fs::create_dir_all(&folder.0).unwrap();
    let blocks = Arc::new(catalog().unwrap().blocks.clone());
    let air = blocks.default_state("minecraft:air").unwrap();
    let open = || {
        Storage::open(
            &folder.0,
            air,
            Arc::clone(&blocks),
            BlockUpgrades::default(),
        )
        .unwrap()
    };
    let mut storage = open();
    let mut ground = Column::empty(air);
    ground.set([2, 63, 0], blocks.default_state("minecraft:stone").unwrap());
    storage
        .save(
            &[UnsavedColumn {
                position: [0, 0],
                revision: 1,
                column: ground,
            }],
            &[],
            0,
            None,
        )
        .unwrap();
    drop(storage);

    let actor = |name: &str, unique| {
        NbtTag::Compound(BTreeMap::from([
            ("identifier".to_owned(), NbtTag::String(name.to_owned())),
            ("UniqueID".to_owned(), NbtTag::Long(unique)),
            (
                "Pos".to_owned(),
                NbtTag::List(AT.into_iter().map(NbtTag::Float).collect()),
            ),
            ("IsBaby".to_owned(), NbtTag::Byte(1)),
            ("Color".to_owned(), NbtTag::Byte(14)),
            ("Foreign".to_owned(), NbtTag::String("kept".to_owned())),
        ]))
    };
    let keys = [145_i64, 146];
    let mut records = vec![(
        b"digp\0\0\0\0\0\0\0\0".to_vec(),
        Some(keys.into_iter().flat_map(i64::to_le_bytes).collect()),
    )];
    for (key, tag) in keys
        .into_iter()
        .zip([actor("minecraft:sheep", -74), actor("example:unknown", -75)])
    {
        let mut bytes = Default::default();
        meow_nbt::encode(&mut Writer::new(&mut bytes), LittleEndian, "", &tag).unwrap();
        records.push((
            [b"actorprefix".as_slice(), &key.to_le_bytes()].concat(),
            Some(bytes.to_vec()),
        ));
    }
    let mut db = meow_leveldb::Database::open(&folder.0.join("db"), 0).unwrap();
    db.write(&records).unwrap();
    drop(db);

    let mut storage = open();
    let snapshot = storage.snapshot(MAX_SNAPSHOT_BYTES).unwrap();
    let mut world = World::new(
        air,
        0,
        TestServer::new(GameMode::Creative)
            .unwrap()
            .level()
            .world()
            .generator()
            .clone(),
    );
    let column = snapshot.load([0, 0]).unwrap().unwrap();
    world.load([0, 0], column);
    let mut server = TestServer::with_world(GameMode::Creative, world).unwrap();
    let player = server.join("Ana");
    server.tick();
    let packets = server.packets(player);

    assert!(packets.iter().any(|packet| matches!(packet, GamePacket::AddActor(actor) if actor.kind == "minecraft:sheep" && actor.metadata.0.get(&3) == Some(&MetadataValue::Byte(14)))));
    assert_eq!(server.level().mob_count(), 1);
    server
        .level_mut()
        .spawn_mob("cow", [2.5, 64.0, 1.5])
        .unwrap();
    server.level_mut().request_save();
    let saved = server.level_mut().take_unsaved().unwrap();
    storage.save(&saved.columns, &[], 0, None).unwrap();
    drop(storage);

    let db = meow_leveldb::Database::open(&folder.0.join("db"), 0).unwrap();
    assert_eq!(db.view().get(&records[2].0).unwrap(), records[2].1);
    drop(db);
    let mut storage = open();
    let column = storage.load([0, 0]).unwrap().unwrap();
    assert_eq!(column.entities().len(), 3);
    let sheep = column
        .entities()
        .iter()
        .find(|entity| entity.get("UniqueID").and_then(NbtTag::as_i64) == Some(-74))
        .unwrap();
    assert_eq!(sheep.get("Foreign").and_then(NbtTag::as_str), Some("kept"));
}

#[test]
fn an_actor_listed_in_two_columns_does_not_stop_the_save() {
    use meow_player::UNSAVED_MOB_ID;
    use meow_storage::Storage;
    use meow_world::{Column, UnsavedColumn};

    let folder =
        Folder(std::env::temp_dir().join(format!("meow-mob-twice-{}", std::process::id())));
    fs::create_dir_all(&folder.0).unwrap();
    let blocks = Arc::new(catalog().unwrap().blocks.clone());
    let air = blocks.default_state("minecraft:air").unwrap();
    let stone = blocks.default_state("minecraft:stone").unwrap();
    let mut storage = Storage::open(
        &folder.0,
        air,
        Arc::clone(&blocks),
        BlockUpgrades::default(),
    )
    .unwrap();
    let cow = Arc::new(NbtTag::Compound(BTreeMap::from([
        (
            "identifier".to_owned(),
            NbtTag::String("minecraft:cow".to_owned()),
        ),
        (UNSAVED_MOB_ID.to_owned(), NbtTag::Long(7)),
    ])));
    let columns = [[0, 0], [1, 0]].map(|position| {
        let mut column = Column::empty(air);
        column.set([2, 63, 0], stone);
        column.set_entities(vec![Arc::clone(&cow)]);
        UnsavedColumn {
            position,
            revision: 1,
            column,
        }
    });
    storage.save(&columns, &[], 0, None).unwrap();

    let entities = |storage: &mut Storage, position| {
        let column = storage.load(position).unwrap().unwrap();
        assert_eq!(column.block([2, 63, 0]), stone);
        column.entities().len()
    };
    assert_eq!(entities(&mut storage, [0, 0]), 1);
    assert_eq!(entities(&mut storage, [1, 0]), 0);
}
