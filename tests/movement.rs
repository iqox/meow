use meow_gameplay::anvils;
use meow_player::{
    Combat, Control, Experience, INPUTS_BEFORE_ANOTHER_CORRECTION, LevelEvent, MAX_MOVE_DISTANCE,
    MAX_SAVED_MOVE_BLOCKS, MOVE_BLOCKS_PER_TICK, Module, Modules, PlaySession, PlayerId,
    WINDOW_ARMOUR, join_packets,
};
use meow_protocol::{
    ACTOR_FLAG_GLIDING, CONTAINER_ARMOUR, Disconnect, Enchantment, GameMode, GamePacket,
    INPUT_START_GLIDING, INPUT_STOP_GLIDING, METADATA_FLAGS, MOVE_MODE_NORMAL, MOVE_MODE_RESET,
    MetadataValue, PLAYER_EYE_HEIGHT, PlayerAuthInput, SlotRef, StackAction,
};
use meow_testing::{SPAWN, TestServer};

struct Fight;

impl Module for Fight {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        level.set_combat(Combat::default());
    }

    fn joined(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        let elytra = level.item("elytra", 1);
        if let Some(mut player) = level.player(id)
            && player
                .profile()
                .is_some_and(|profile| profile.name == "Pilot")
        {
            player.set_armour(1, elytra);
        }
    }
}

fn server() -> TestServer {
    let mut server = TestServer::new(GameMode::Survival).unwrap();
    server.level_mut().install(Fight).unwrap();
    server.start();
    server
}

fn health(server: &TestServer, id: PlayerId) -> f32 {
    server.player(id).map_or(0.0, PlaySession::health)
}

fn resets(server: &mut TestServer, id: PlayerId) -> usize {
    let packets = server.packets(id);
    let is_reset = |packet: &&GamePacket| matches!(packet, GamePacket::MovePlayer(moved) if moved.mode == MOVE_MODE_RESET);
    packets.iter().filter(is_reset).count()
}

#[test]
fn only_an_elytra_glides() {
    for (name, keeps_health) in [("Walker", false), ("Pilot", true)] {
        let mut server = server();
        let id = server.join(name);
        server.ticks(100);
        let before = health(&server, id);
        server.press(id, INPUT_START_GLIDING);
        assert_eq!(
            server.player(id).map(|player| player.pose().gliding),
            Some(keeps_health)
        );
        server.fall(id, 15.0);
        server.tick();
        assert_eq!(health(&server, id) == before, keeps_health, "{name}");
    }
}

#[test]
fn a_flood_of_long_steps_is_sent_back() {
    let mut server = server();
    let id = server.join("Ana");
    server.ticks(100);
    server.packets(id);
    let [x, y, z] = SPAWN;
    let step = MAX_MOVE_DISTANCE - 1.0;
    let mut walked = 0.0;
    while resets(&mut server, id) == 0 {
        walked += step;
        assert!(walked < 2.0 * MAX_SAVED_MOVE_BLOCKS);
        server.walk_to(id, [x + walked, y, z]);
    }
    let reached = server.player(id).map_or(0.0, |player| player.position()[0]);
    assert!(reached <= x + MAX_SAVED_MOVE_BLOCKS);
}

#[test]
fn the_fastest_honest_player_is_never_sent_back() {
    const FASTEST_FALL: f32 = 3.92;
    const { assert!(MOVE_BLOCKS_PER_TICK > FASTEST_FALL) };
    let mut server = server();
    let id = server.join("Ana");
    server.ticks(100);
    server.packets(id);
    let [x, y, z] = SPAWN;
    for step in 1..=400_u16 {
        server.walk_to(id, [x + FASTEST_FALL * f32::from(step), y, z]);
        server.tick();
        assert_eq!(resets(&mut server, id), 0, "step {step}");
    }
}

#[test]
fn packets_of_one_player_travel_together_and_in_order() {
    let packets = |times: &[i32]| {
        LevelEvent::Packets(times.iter().copied().map(GamePacket::SetTime).collect())
    };
    let kick = || LevelEvent::Kick(Disconnect::new(0, "bye"));
    let shared = |time| LevelEvent::SharedPacket(std::sync::Arc::new(GamePacket::SetTime(time)));
    let events = vec![
        (1, packets(&[1])),
        (2, shared(7)),
        (1, packets(&[2, 3])),
        (1, LevelEvent::Spawned),
        (1, shared(4)),
        (2, packets(&[8])),
        (1, shared(5)),
        (1, shared(6)),
        (1, kick()),
    ];
    let joined = join_packets(events);
    let expected = [
        (1, packets(&[1, 2, 3])),
        (2, packets(&[7, 8])),
        (1, LevelEvent::Spawned),
        (1, packets(&[4, 5, 6])),
        (1, kick()),
    ];
    assert_eq!(joined, expected);
}

fn claim(server: &mut TestServer, id: PlayerId, [x, y, z]: [f32; 3]) {
    let input = PlayerAuthInput {
        input_mode: None,
        flags: 0,
        pitch: 0.0,
        yaw: 0.0,
        head_yaw: 0.0,
        position: [x, y + PLAYER_EYE_HEIGHT, z],
        tick: 0,
        use_item: None,
        stack_request: None,
        block_actions: Vec::new(),
    };
    server.send(id, GamePacket::PlayerAuthInput(Box::new(input)));
}

#[test]
fn ignoring_a_correction_does_not_save_from_the_void() {
    let mut server = server();
    let id = server.join("Ana");
    server.ticks(100);
    let [x, y, z] = SPAWN;
    for step in 0..12_u16 {
        server.walk_to(id, [x, y - 14.0 * f32::from(step), z]);
    }
    for _ in 0..40 {
        claim(&mut server, id, [x, 500.0, z]);
        server.tick();
    }
    assert!(server.player(id).is_some_and(PlaySession::is_resyncing));
    assert_eq!(health(&server, id), 0.0);
}

#[test]
fn a_correction_in_the_air_does_not_soften_the_fall() {
    let [x, y, z] = SPAWN;
    let fall = |cheats: bool| {
        let mut server = server();
        let id = server.join("Ana");
        server.ticks(100);
        for height in [10.0, 18.0, 10.0, 2.0] {
            server.walk_to(id, [x, y + height, z]);
        }
        if cheats {
            claim(&mut server, id, [x, 500.0, z]);
        }
        server.walk_to(id, [x, y, z]);
        server.tick();
        health(&server, id)
    };
    assert!(fall(false) < 20.0);
    assert_eq!(fall(true), fall(false));
}

#[test]
fn a_correction_that_never_arrives_is_sent_again() {
    let mut server = server();
    let id = server.join("Ana");
    server.ticks(100);
    let [x, y, z] = SPAWN;
    claim(&mut server, id, [x + 40.0, y, z]);
    assert_eq!(resets(&mut server, id), 1);
    let refused = usize::from(INPUTS_BEFORE_ANOTHER_CORRECTION);
    for sent in [0, 1, 1] {
        for _ in 0..refused - 1 {
            claim(&mut server, id, [x + 2.0, y, z]);
            server.tick();
        }
        assert_eq!(resets(&mut server, id), sent);
    }
    claim(&mut server, id, SPAWN);
    assert!(!server.player(id).is_some_and(PlaySession::is_resyncing));
}

struct Glider {
    damage: i32,
    unbreaking: u8,
    unbreakable: bool,
    levels: u16,
}

impl Module for Glider {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        level.set_combat(Combat::default());
    }

    fn joined(&mut self, level: &mut Control<'_, Self>, id: PlayerId) {
        let mut elytra = level.item("elytra", 1).unwrap().with_damage(self.damage);
        if self.unbreaking > 0 {
            elytra = elytra.enchanted(Enchantment::Unbreaking, self.unbreaking);
        }
        if self.unbreakable {
            elytra = elytra.unbreakable();
        }
        let membrane = level.item("phantom_membrane", 1);
        if let Some(mut player) = level.player(id)
            && player
                .profile()
                .is_some_and(|profile| profile.name == "Pilot")
        {
            player.set_armour(1, Some(elytra));
            player.set_item(0, membrane);
            player.set_experience(Experience {
                level: self.levels,
                progress: 0.0,
            });
        }
    }
}

fn glide_server(mode: GameMode, glider: Glider) -> (TestServer, PlayerId, PlayerId) {
    let modules = Modules::default()
        .with(anvils::module)
        .with(move || Glider {
            damage: glider.damage,
            unbreaking: glider.unbreaking,
            unbreakable: glider.unbreakable,
            levels: glider.levels,
        });
    let mut server = TestServer::with_modules(mode, &modules).unwrap();
    server.start();
    let pilot = server.join("Pilot");
    let viewer = server.join("Viewer");
    server.ticks(3);
    server.packets(pilot);
    server.packets(viewer);
    (server, pilot, viewer)
}

fn chest_damage(server: &TestServer, id: PlayerId) -> i32 {
    server.player(id).unwrap().inventory().armour()[1]
        .stack
        .damage()
}

fn has_gliding_flag(packets: &[GamePacket], target: PlayerId, expected: bool) -> bool {
    packets.iter().any(|packet| match packet {
        GamePacket::SetActorData(data) if data.runtime_id == target => matches!(
            data.metadata.0.get(&METADATA_FLAGS),
            Some(MetadataValue::Long(flags))
                if ((*flags & (1_i64 << ACTOR_FLAG_GLIDING)) != 0) == expected
        ),
        _ => false,
    })
}

#[test]
fn elytra_loses_one_durability_every_twenty_ticks_and_updates_everyone() {
    for mode in [GameMode::Survival, GameMode::Adventure] {
        let (mut server, pilot, viewer) = glide_server(
            mode,
            Glider {
                damage: 0,
                unbreaking: 0,
                unbreakable: false,
                levels: 0,
            },
        );
        let elytra_id = server.level().item("elytra", 1).unwrap().network_id;
        server.ticks(25);
        assert_eq!(chest_damage(&server, pilot), 0);

        server.press(pilot, INPUT_START_GLIDING);
        assert!(server.player(pilot).unwrap().pose().gliding);
        server.ticks(19);
        assert_eq!(chest_damage(&server, pilot), 0);
        server.packets(pilot);
        server.packets(viewer);

        server.tick();
        assert_eq!(chest_damage(&server, pilot), 1);
        let pilot_packets = server.packets(pilot);
        assert!(pilot_packets.iter().any(|packet| {
            matches!(
                packet,
                GamePacket::InventorySlot(slot)
                    if slot.window == WINDOW_ARMOUR
                        && slot.slot == 1
                        && slot.item.stack.network_id == elytra_id
                        && slot.item.stack.damage() == 1
            )
        }));
        let viewer_packets = server.packets(viewer);
        assert!(viewer_packets.iter().any(|packet| {
            matches!(
                packet,
                GamePacket::MobArmourEquipment(armour)
                    if armour.runtime_id == pilot
                        && armour.armour[1].stack.network_id == elytra_id
            )
        }));

        server.press(pilot, INPUT_STOP_GLIDING);
        server.ticks(25);
        assert_eq!(chest_damage(&server, pilot), 1);

        server.press(pilot, INPUT_START_GLIDING);
        server.ticks(19);
        assert_eq!(chest_damage(&server, pilot), 1);
        server.tick();
        assert_eq!(chest_damage(&server, pilot), 2);
    }
}

#[test]
fn elytra_stops_gliding_at_last_durability_without_breaking_until_repaired() {
    let (mut server, pilot, viewer) = glide_server(
        GameMode::Survival,
        Glider {
            damage: 430,
            unbreaking: 0,
            unbreakable: false,
            levels: 10,
        },
    );
    let elytra_id = server.level().item("elytra", 1).unwrap().network_id;
    server.press(pilot, INPUT_START_GLIDING);
    server.tick();
    assert!(server.player(pilot).unwrap().pose().gliding);
    server.ticks(18);
    assert_eq!(chest_damage(&server, pilot), 430);
    server.packets(pilot);
    server.packets(viewer);

    server.tick();
    let chest = server.player(pilot).unwrap().inventory().armour()[1]
        .stack
        .clone();
    assert_eq!(chest.network_id, elytra_id);
    assert_eq!(chest.count, 1);
    assert_eq!(chest.damage(), 431);
    assert!(!server.player(pilot).unwrap().pose().gliding);

    let pilot_packets = server.packets(pilot);
    assert!(has_gliding_flag(&pilot_packets, pilot, false));
    assert!(pilot_packets.iter().any(|packet| {
        matches!(
            packet,
            GamePacket::InventorySlot(slot)
                if slot.window == WINDOW_ARMOUR && slot.slot == 1 && slot.item.stack.damage() == 431
        )
    }));
    let viewer_packets = server.packets(viewer);
    assert!(has_gliding_flag(&viewer_packets, pilot, false));
    assert!(viewer_packets.iter().any(|packet| {
        matches!(
            packet,
            GamePacket::MobArmourEquipment(armour)
                if armour.runtime_id == pilot && armour.armour[1].stack.network_id == elytra_id
        )
    }));

    server.press(pilot, INPUT_START_GLIDING);
    assert!(!server.player(pilot).unwrap().pose().gliding);
    server.ticks(40);
    assert_eq!(chest_damage(&server, pilot), 431);
    server.fall(pilot, 10.0);
    assert!(health(&server, pilot) < 20.0);

    server.console("fill 2 64 0 2 64 0 anvil");
    server.click_block(pilot, [2, 64, 0]);
    let chest_id = server.player(pilot).unwrap().inventory().armour()[1].stack_id;
    let armour_slot = SlotRef {
        container: CONTAINER_ARMOUR,
        dynamic_id: None,
        slot: 1,
        stack_id: chest_id,
    };
    assert!(server.move_items(
        pilot,
        vec![StackAction::Place {
            count: 1,
            source: armour_slot,
            destination: server.grid_slot(pilot, 0),
        }],
    ));
    assert!(server.move_items(
        pilot,
        vec![StackAction::Place {
            count: 1,
            source: server.inventory_slot(pilot, 0),
            destination: server.grid_slot(pilot, 1),
        }],
    ));
    assert!(server.move_items(
        pilot,
        vec![
            StackAction::CraftRecipeOptional {
                recipe_id: 0,
                name: None,
            },
            StackAction::CraftResultsDeprecated,
            StackAction::Consume {
                count: 1,
                source: server.grid_slot(pilot, 0),
            },
            StackAction::Consume {
                count: 1,
                source: server.grid_slot(pilot, 1),
            },
            StackAction::Take {
                count: 1,
                source: TestServer::created_slot(),
                destination: SlotRef {
                    stack_id: 0,
                    ..armour_slot
                },
            },
        ],
    ));
    assert!(chest_damage(&server, pilot) < 431);
    server.press(pilot, INPUT_START_GLIDING);
    assert!(server.player(pilot).unwrap().pose().gliding);
}

#[test]
fn elytra_respects_unbreaking_and_spares_creative_spectator_and_dead_players() {
    let (mut server, pilot, _) = glide_server(
        GameMode::Survival,
        Glider {
            damage: 0,
            unbreaking: 3,
            unbreakable: false,
            levels: 0,
        },
    );
    server.press(pilot, INPUT_START_GLIDING);
    server.ticks(20 * 100);
    let damage = chest_damage(&server, pilot);
    assert!(damage > 0 && damage < 100, "{damage}");

    let (mut unbreakable, pilot, _) = glide_server(
        GameMode::Survival,
        Glider {
            damage: 0,
            unbreaking: 0,
            unbreakable: true,
            levels: 0,
        },
    );
    unbreakable.press(pilot, INPUT_START_GLIDING);
    unbreakable.ticks(100);
    assert_eq!(chest_damage(&unbreakable, pilot), 0);

    for mode in [GameMode::Creative, GameMode::Spectator] {
        let (mut server, pilot, _) = glide_server(
            mode,
            Glider {
                damage: 0,
                unbreaking: 0,
                unbreakable: false,
                levels: 0,
            },
        );
        server.press(pilot, INPUT_START_GLIDING);
        server.ticks(60);
        assert_eq!(chest_damage(&server, pilot), 0);
    }

    let (mut server, pilot, _) = glide_server(
        GameMode::Survival,
        Glider {
            damage: 0,
            unbreaking: 0,
            unbreakable: false,
            levels: 0,
        },
    );
    server.press(pilot, INPUT_START_GLIDING);
    server.console("kill Pilot");
    server.ticks(40);
    assert!(!server.player(pilot).unwrap().is_alive());
}

#[test]
fn others_see_a_glide_through_the_movement_of_a_player() {
    let glider = Glider {
        damage: 0,
        unbreaking: 0,
        unbreakable: false,
        levels: 0,
    };
    let (mut server, pilot, viewer) = glide_server(GameMode::Survival, glider);
    server.ticks(2);
    for (flag, is_gliding) in [(INPUT_START_GLIDING, true), (INPUT_STOP_GLIDING, false)] {
        server.press(pilot, flag);
        server.packets(viewer);
        let [x, y, z] = server.player(pilot).unwrap().position();
        server.walk_to(pilot, [x + 0.2, y, z]);
        server.tick();
        let moved = server.packets(viewer);
        let by_player = moved.iter().any(|packet| {
            matches!(packet, GamePacket::MovePlayer(moved)
                if moved.runtime_id == pilot && moved.mode == MOVE_MODE_NORMAL)
        });
        let by_actor = moved.iter().any(|packet| {
            matches!(packet, GamePacket::MoveActorAbsolute(moved) if moved.runtime_id == pilot)
        });
        assert_eq!((by_player, by_actor), (is_gliding, !is_gliding));
    }
}
