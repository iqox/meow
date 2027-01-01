use meow_gameplay::fishing::{self, Fishing};
use meow_gameplay::with_features;
use meow_player::{
    Control, Damage, Decision, FIRST_PROJECTILE_ID, Feature, InventoryItems, Module, Modules,
    PlaySession, PlayerId, PlayerView,
};
use meow_protocol::{
    ACTOR_EVENT_FISH_HOOK_BITE, Enchantment, GameMode, GamePacket, ItemStack, METADATA_OWNER,
    MetadataValue, SOUND_TOOL_BREAK,
};
use meow_testing::{SPAWN, TestServer};

struct Dress(PlayerId, Option<Box<InventoryItems>>);

impl Module for Dress {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        if let Some(items) = self.1.take()
            && let Some(mut player) = level.player(self.0)
        {
            for (slot, item) in items.slots.iter().enumerate() {
                player.set_item(slot, item.clone());
            }
            player.set_offhand(items.offhand);
            for (piece, item) in items.armour.iter().enumerate() {
                player.set_armour(piece, item.clone());
            }
        }
    }
}

struct Shield;

impl Module for Shield {
    type Player = ();

    fn may_hurt(
        &mut self,
        _: &mut PlayerView<'_, ()>,
        _: Option<&mut PlayerView<'_, ()>>,
        _: &mut Damage,
    ) -> Decision {
        Decision::refuse("")
    }
}

fn server_with(mode: GameMode) -> (TestServer, PlayerId, PlayerId) {
    let mut server = TestServer::new(mode).unwrap();
    assert_eq!(server.level_mut().install(fishing::module()), Ok(()));
    server.start();
    let (ana, leo) = (server.join("Ana"), server.join("Leo"));
    server.ticks(10);
    let [x, y, z] = SPAWN;
    server.walk_to(leo, [x, y, z + 6.0]);
    server.ticks(3);
    server.packets(ana);
    server.packets(leo);
    (server, ana, leo)
}

fn item(server: &TestServer, name: &str, count: u16) -> ItemStack {
    server.level().item(name, count).unwrap()
}

fn dress(server: &mut TestServer, id: PlayerId, items: InventoryItems) {
    assert_eq!(
        server.level_mut().install(Dress(id, Some(Box::new(items)))),
        Ok(())
    );
    server.start();
}

fn build_pond(server: &mut TestServer) {
    server.console("fill -3 62 2 3 62 8 stone");
    server.console("fill -3 63 2 3 63 8 water");
    server.ticks(2);
}

fn added_hooks(packets: &[GamePacket]) -> Vec<(u64, [f32; 3], Option<&MetadataValue>)> {
    packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::AddActor(actor)
                if actor.runtime_id >= FIRST_PROJECTILE_ID
                    && actor.kind == "minecraft:fishing_hook" =>
            {
                Some((
                    actor.runtime_id,
                    actor.velocity,
                    actor.metadata.0.get(&METADATA_OWNER),
                ))
            }
            _ => None,
        })
        .collect()
}

fn removed_hooks(packets: &[GamePacket]) -> Vec<u64> {
    packets
        .iter()
        .filter_map(|packet| match packet {
            GamePacket::RemoveActor(gone)
                if gone.unique_id.unsigned_abs() >= FIRST_PROJECTILE_ID =>
            {
                Some(gone.unique_id.unsigned_abs())
            }
            _ => None,
        })
        .collect()
}

fn has_bite(packets: &[GamePacket], hook_id: u64) -> bool {
    let event = packets.iter().any(|packet| {
        matches!(
            packet,
            GamePacket::ActorEvent(ev)
                if ev.runtime_id == hook_id && ev.event == ACTOR_EVENT_FISH_HOOK_BITE
        )
    });
    let splash = packets.iter().any(
        |packet| matches!(packet, GamePacket::PlaySound(sound) if sound.name == "random.splash"),
    );
    event && splash
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn xp_points(session: &PlaySession) -> u32 {
    let exp = session.experience();
    let (base, next) = if exp.level == 0 { (0, 7.0) } else { (7, 9.0) };
    base + (exp.progress * next).round() as u32
}

fn wait_for_bite(server: &mut TestServer, viewer: PlayerId, hook_id: u64, limit: u32) -> u32 {
    for tick in 1..=limit {
        server.tick();
        if has_bite(&server.packets(viewer), hook_id) {
            return tick;
        }
    }
    unreachable!("no bite within {limit} ticks")
}

#[test]
fn a_hook_can_catch_fish_in_a_thin_layer_over_a_solid_floor() {
    let catalog = meow_testing::catalog().unwrap();
    let stone = catalog.blocks.default_state("minecraft:stone").unwrap();
    let air = catalog.blocks.default_state("minecraft:air").unwrap();
    let base = catalog
        .blocks
        .default_state("minecraft:flowing_water")
        .unwrap();
    let mut states = (*catalog.blocks.state(base).unwrap().states).clone();
    states.insert("liquid_depth".to_owned(), meow_nbt::NbtTag::Int(7));
    let thin = catalog
        .blocks
        .hash("minecraft:flowing_water", &states)
        .unwrap();
    let mut layers = vec![air; 127];
    layers.push(stone);
    let mut world = meow_world::World::flat(air, &layers);
    world.load([0, 0], world.generate([0, 0]));
    world.set([0, 64, 0], thin).unwrap();
    let mut server = TestServer::with_world(GameMode::Survival, world).unwrap();
    assert_eq!(server.level_mut().install(fishing::module()), Ok(()));
    server.start();
    let ana = server.join("Ana");
    server.ticks(10);
    server.console("tp Ana 0 65 0");
    assert!(server.hold(ana, "fishing_rod", 1));
    server.input(ana, |input| input.pitch = 90.0);
    server.ticks(6);
    server.click_air(ana);
    server.tick();
    let packets = server.packets(ana);
    let hook = added_hooks(&packets)[0].0;
    wait_for_bite(&mut server, ana, hook, 650);
}

#[test]
fn throwing_and_pulling_keeps_rod_and_sets_owner() {
    let (mut server, ana, leo) = server_with(GameMode::Survival);
    server.console("fill 2 64 0 2 64 0 chest");
    assert!(server.hold(ana, "fishing_rod", 1));
    server.tick();
    server.packets(leo);

    server.click_block(ana, [2, 64, 0]);
    server.ticks(2);
    assert!(added_hooks(&server.packets(leo)).is_empty());
    server.close_window(ana);
    server.ticks(2);

    server.input(ana, |input| {
        input.pitch = 0.0;
        input.yaw = 0.0;
    });
    server.ticks(6);
    server.click_air(ana);
    server.tick();

    let packets = server.packets(leo);
    let hooks = added_hooks(&packets);
    assert_eq!(hooks.len(), 1);
    let (hook_id, velocity, owner) = hooks[0];
    assert_eq!(owner, Some(&MetadataValue::Long(ana as i64)));
    assert!(velocity[2] > 0.8, "{velocity:?}");
    assert_eq!(
        server
            .player(ana)
            .and_then(|s| s.inventory().held())
            .map(|h| h.count),
        Some(1)
    );

    server.ticks(6);
    server.click_air(ana);
    server.tick();
    assert_eq!(removed_hooks(&server.packets(leo)), vec![hook_id]);
}

#[test]
fn one_hook_per_player_and_disappear_conditions() {
    let (mut server, ana, leo) = server_with(GameMode::Survival);
    let added = server.add_world_with("arena", GameMode::Survival, |level| {
        level.install(fishing::module())
    });
    assert!(added.is_ok());

    let mut items = InventoryItems::default();
    items.slots[0] = Some(item(&server, "fishing_rod", 1));
    items.slots[1] = Some(item(&server, "stone", 1));
    dress(&mut server, ana, items);

    server.select(ana, 0);
    server.input(ana, |input| input.pitch = -30.0);
    server.tick();
    server.packets(leo);

    server.ticks(6);
    server.click_air(ana);
    server.tick();
    let hook1 = added_hooks(&server.packets(leo))[0].0;
    server.ticks(6);
    server.click_air(ana);
    server.tick();
    let packets = server.packets(leo);
    assert!(added_hooks(&packets).is_empty());
    assert_eq!(removed_hooks(&packets), vec![hook1]);

    server.ticks(6);
    server.click_air(ana);
    server.tick();
    let hook2 = added_hooks(&server.packets(leo))[0].0;
    server.select(ana, 1);
    server.tick();
    assert_eq!(removed_hooks(&server.packets(leo)), vec![hook2]);

    server.select(ana, 0);
    server.tick();
    server.packets(leo);
    server.ticks(6);
    server.click_air(ana);
    server.tick();
    let hook3 = added_hooks(&server.packets(leo))[0].0;
    server.console("tp Ana 40 64 0");
    server.tick();
    assert_eq!(removed_hooks(&server.packets(leo)), vec![hook3]);

    server.console(&format!("tp Ana {} {} {}", SPAWN[0], SPAWN[1], SPAWN[2]));
    server.tick();
    server.packets(leo);
    server.ticks(6);
    server.click_air(ana);
    server.tick();
    let hook4 = added_hooks(&server.packets(leo))[0].0;
    server.console("kill Ana");
    server.tick();
    assert_eq!(removed_hooks(&server.packets(leo)), vec![hook4]);
    server.respawn(ana);
    server.ticks(2);
    assert!(server.hold(ana, "fishing_rod", 1));

    server.packets(leo);
    server.ticks(6);
    server.click_air(ana);
    server.tick();
    let hook5 = added_hooks(&server.packets(leo))[0].0;
    server.console("world tp arena Ana");
    server.tick();
    assert_eq!(removed_hooks(&server.packets(leo)), vec![hook5]);
    assert_eq!(server.whereabouts(ana), Some("arena"));
}

#[test]
fn bite_drops_prize_that_reaches_player_and_gives_experience() {
    let (mut server, ana, _) = server_with(GameMode::Survival);
    build_pond(&mut server);
    assert!(server.hold(ana, "fishing_rod", 1));
    server.input(ana, |input| {
        input.pitch = 20.0;
        input.yaw = 0.0;
    });
    server.tick();
    server.packets(ana);

    server.click_air(ana);
    server.tick();
    let hook_id = added_hooks(&server.packets(ana))[0].0;

    wait_for_bite(&mut server, ana, hook_id, 620);
    server.ticks(45);
    assert_eq!(server.level().dropped_items().iter().count(), 0);

    wait_for_bite(&mut server, ana, hook_id, 620);
    server.click_air(ana);
    server.tick();

    assert_eq!(server.level().dropped_items().iter().count(), 1);
    assert_eq!(
        server
            .player(ana)
            .and_then(|s| s.inventory().held())
            .map(ItemStack::damage),
        Some(1)
    );
    let xp = server.player(ana).map_or(0, xp_points);
    assert!((1..=6).contains(&xp), "{xp}");

    server.ticks(25);
    assert_eq!(server.level().dropped_items().iter().count(), 0);
    let total_items: u16 = server
        .player(ana)
        .unwrap()
        .inventory()
        .items()
        .slots
        .into_iter()
        .flatten()
        .map(|stack| stack.count)
        .sum();
    assert_eq!(total_items, 2);

    let mut setup = Modules::default().prepare().unwrap();
    let modules = with_features(Modules::default(), &mut setup, |feature| {
        feature != Feature::Experience
    })
    .unwrap();
    assert!(modules.contains::<Fishing>());
    let mut no_xp = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    no_xp.start();
    let bob = no_xp.join("Bob");
    no_xp.ticks(10);
    build_pond(&mut no_xp);
    assert!(no_xp.hold(bob, "fishing_rod", 1));
    no_xp.input(bob, |input| {
        input.pitch = 20.0;
        input.yaw = 0.0;
    });
    no_xp.tick();
    no_xp.packets(bob);
    no_xp.click_air(bob);
    no_xp.tick();
    let hook_id = added_hooks(&no_xp.packets(bob))[0].0;
    wait_for_bite(&mut no_xp, bob, hook_id, 620);
    no_xp.click_air(bob);
    no_xp.tick();
    assert_eq!(no_xp.level().dropped_items().iter().count(), 1);
    assert_eq!(no_xp.player(bob).map_or(0, xp_points), 0);
}

#[test]
fn nothing_outside_the_bite() {
    let (mut server, ana, _) = server_with(GameMode::Survival);
    build_pond(&mut server);
    assert!(server.hold(ana, "fishing_rod", 1));
    server.input(ana, |input| {
        input.pitch = 20.0;
        input.yaw = 0.0;
    });
    server.tick();

    server.click_air(ana);
    server.ticks(10);
    server.click_air(ana);
    server.ticks(5);
    assert_eq!(server.level().dropped_items().iter().count(), 0);
    assert_eq!(server.player(ana).map_or(0, xp_points), 0);
    assert_eq!(
        server
            .player(ana)
            .and_then(|s| s.inventory().held())
            .map(ItemStack::damage),
        Some(0)
    );
}

#[test]
fn lure_is_quicker() {
    let (mut server, ana, _) = server_with(GameMode::Survival);
    build_pond(&mut server);
    let mut items = InventoryItems::default();
    items.slots[0] = Some(item(&server, "fishing_rod", 1));
    items.slots[1] = Some(item(&server, "fishing_rod", 1).enchanted(Enchantment::Lure, 3));
    dress(&mut server, ana, items);
    server.input(ana, |input| {
        input.pitch = 20.0;
        input.yaw = 0.0;
    });

    let mut plain_total = 0_u32;
    let mut lure_total = 0_u32;
    for trial in 0..8 {
        server.select(ana, 0);
        server.tick();
        server.packets(ana);
        server.click_air(ana);
        server.tick();
        let hook_id = added_hooks(&server.packets(ana))[0].0;
        plain_total += wait_for_bite(&mut server, ana, hook_id, 620);
        server.click_air(ana);
        server.tick();

        server.select(ana, 1);
        server.tick();
        server.packets(ana);
        server.click_air(ana);
        server.tick();
        let hook_id = added_hooks(&server.packets(ana))[0].0;
        let ticks = wait_for_bite(&mut server, ana, hook_id, 320);
        assert!(ticks >= 20, "trial {trial}: {ticks}");
        lure_total += ticks;
        server.click_air(ana);
        server.tick();
    }
    assert!(lure_total < plain_total, "{lure_total} >= {plain_total}");
}

#[test]
fn hooked_player_follows_and_is_pushed_on_pull() {
    let (mut server, ana, leo) = server_with(GameMode::Survival);
    assert!(server.hold(ana, "fishing_rod", 1));
    server.input(ana, |input| {
        input.pitch = 0.0;
        input.yaw = 0.0;
    });
    server.tick();
    server.packets(leo);

    server.click_air(ana);
    server.ticks(8);
    let packets = server.packets(leo);
    let hooks = added_hooks(&packets);
    assert_eq!(hooks.len(), 1);
    let hook_id = hooks[0].0;
    assert_eq!(server.player(leo).map(PlaySession::health), Some(20.0));

    let [x, y, z] = SPAWN;
    server.walk_to(leo, [x + 1.0, y, z + 6.0]);
    server.tick();
    let followed = server.packets(leo).iter().any(|packet| {
        matches!(
            packet,
            GamePacket::MoveActorAbsolute(moved)
                if moved.runtime_id == hook_id && (moved.position[0] - (x + 1.0)).abs() < 0.1
        )
    });
    assert!(followed);

    server.click_air(ana);
    server.tick();
    let packets = server.packets(leo);
    let push = packets.iter().find_map(|packet| match packet {
        GamePacket::SetActorMotion(motion) if motion.runtime_id == leo => Some(motion.velocity),
        _ => None,
    });
    assert!(
        push.is_some_and(|v| v[0] < -0.05 && v[1] > 0.15 && v[2] < -0.5),
        "{push:?}"
    );
    assert_eq!(
        server
            .player(ana)
            .and_then(|s| s.inventory().held())
            .map(ItemStack::damage),
        Some(5)
    );

    let (mut shielded, s_ana, s_leo) = server_with(GameMode::Survival);
    assert_eq!(shielded.level_mut().install(Shield), Ok(()));
    shielded.start();
    assert!(shielded.hold(s_ana, "fishing_rod", 1));
    shielded.input(s_ana, |input| {
        input.pitch = 0.0;
        input.yaw = 0.0;
    });
    shielded.tick();
    shielded.packets(s_leo);
    shielded.click_air(s_ana);
    shielded.ticks(8);
    shielded.click_air(s_ana);
    shielded.tick();
    let pushed = shielded
        .packets(s_leo)
        .iter()
        .any(|packet| matches!(packet, GamePacket::SetActorMotion(m) if m.runtime_id == s_leo));
    assert!(!pushed);
    assert_ne!(
        shielded
            .player(s_ana)
            .and_then(|s| s.inventory().held())
            .map(ItemStack::damage),
        Some(5)
    );
}

#[test]
fn creative_and_spectator_not_hooked() {
    for mode in [GameMode::Creative, GameMode::Spectator] {
        let mut server = TestServer::new(GameMode::Survival).unwrap();
        assert_eq!(server.level_mut().install(fishing::module()), Ok(()));
        server.start();
        let ana = server.join("Ana");
        let leo = server.join("Leo");
        server.ticks(10);
        let [x, y, z] = SPAWN;
        server.walk_to(leo, [x, y, z + 4.0]);
        server.console(&format!("gamemode {} Leo", mode.name().to_lowercase()));
        server.ticks(3);

        assert!(server.hold(ana, "fishing_rod", 1));
        server.input(ana, |input| {
            input.pitch = 0.0;
            input.yaw = 0.0;
        });
        server.tick();
        server.packets(leo);

        server.click_air(ana);
        server.ticks(4);
        server.click_air(ana);
        server.tick();

        let pushed = server
            .packets(leo)
            .iter()
            .any(|packet| matches!(packet, GamePacket::SetActorMotion(m) if m.runtime_id == leo));
        assert!(!pushed, "{mode:?}");
        assert_eq!(
            server
                .player(ana)
                .and_then(|s| s.inventory().held())
                .map(ItemStack::damage),
            Some(0),
            "{mode:?}"
        );
    }
}

#[test]
fn leaving_clears_hook() {
    let (mut server, ana, leo) = server_with(GameMode::Survival);
    assert!(server.hold(ana, "fishing_rod", 1));
    server.input(ana, |input| input.pitch = -20.0);
    server.tick();
    server.packets(leo);

    server.click_air(ana);
    server.tick();
    let hook_id = added_hooks(&server.packets(leo))[0].0;

    server.leave(ana);
    server.tick();
    assert_eq!(removed_hooks(&server.packets(leo)), vec![hook_id]);

    let (mut server, ana, leo) = server_with(GameMode::Survival);
    assert!(server.hold(ana, "fishing_rod", 1));
    server.input(ana, |input| {
        input.pitch = 0.0;
        input.yaw = 0.0;
    });
    server.tick();
    server.packets(ana);
    server.click_air(ana);
    server.ticks(8);
    let hook_id = added_hooks(&server.packets(ana))[0].0;

    server.leave(leo);
    server.tick();
    assert_eq!(removed_hooks(&server.packets(ana)), vec![hook_id]);
}

#[test]
fn wear_of_each_case_and_breaking_sound() {
    let (mut server, ana, leo) = server_with(GameMode::Survival);
    let mut items = InventoryItems::default();
    items.slots[0] = Some(item(&server, "fishing_rod", 1));
    items.slots[1] = Some(item(&server, "fishing_rod", 1).enchanted(Enchantment::Unbreaking, 3));
    items.slots[2] = Some(item(&server, "fishing_rod", 1).with_damage(383));
    dress(&mut server, ana, items);

    server.select(ana, 0);
    server.input(ana, |input| input.pitch = 90.0);
    server.tick();
    server.click_air(ana);
    server.ticks(4);
    server.click_air(ana);
    server.tick();
    assert_eq!(
        server
            .player(ana)
            .and_then(|s| s.inventory().slot(0))
            .map(ItemStack::damage),
        Some(2)
    );

    server.input(ana, |input| {
        input.pitch = 0.0;
        input.yaw = 0.0;
    });
    server.select(ana, 1);
    server.tick();
    for _ in 0..8 {
        server.click_air(ana);
        server.ticks(8);
        server.click_air(ana);
        server.tick();
        server.walk_to(leo, [SPAWN[0], SPAWN[1], SPAWN[2] + 6.0]);
        server.tick();
    }
    let unbreaking_damage = server
        .player(ana)
        .and_then(|s| s.inventory().slot(1))
        .map_or(0, ItemStack::damage);
    assert!(unbreaking_damage < 40, "{unbreaking_damage}");

    server.select(ana, 2);
    server.input(ana, |input| input.pitch = 90.0);
    server.tick();
    server.packets(ana);
    server.click_air(ana);
    server.ticks(4);
    server.click_air(ana);
    server.tick();
    assert!(
        server
            .player(ana)
            .and_then(|s| s.inventory().slot(2))
            .is_none()
    );
    let broke_sound = server.packets(ana).iter().any(
        |packet| matches!(packet, GamePacket::WorldSound(sound) if sound.sound == SOUND_TOOL_BREAK),
    );
    assert!(broke_sound);

    let (mut creative, c_ana, _) = server_with(GameMode::Creative);
    let mut items = InventoryItems::default();
    items.slots[0] = Some(item(&creative, "fishing_rod", 1).with_damage(383));
    dress(&mut creative, c_ana, items);
    creative.select(c_ana, 0);
    creative.input(c_ana, |input| input.pitch = 90.0);
    creative.tick();
    creative.click_air(c_ana);
    creative.ticks(4);
    creative.click_air(c_ana);
    creative.tick();
    assert_eq!(
        creative
            .player(c_ana)
            .and_then(|s| s.inventory().slot(0))
            .map(ItemStack::damage),
        Some(383)
    );
}

#[test]
fn each_prize_exists_and_loot_is_valid() {
    let (mut server, ana, _) = server_with(GameMode::Survival);
    for name in [
        "cod",
        "salmon",
        "tropical_fish",
        "pufferfish",
        "bowl",
        "leather",
        "leather_boots",
        "rotten_flesh",
        "stick",
        "string",
        "potion",
        "bone",
        "ink_sac",
        "tripwire_hook",
        "waterlily",
        "bow",
        "fishing_rod",
        "name_tag",
        "nautilus_shell",
        "saddle",
        "enchanted_book",
    ] {
        assert!(server.level().item(name, 1).is_some(), "missing {name}");
    }

    build_pond(&mut server);
    let mut items = InventoryItems::default();
    items.slots[0] = Some(
        item(&server, "fishing_rod", 1)
            .enchanted(Enchantment::Lure, 3)
            .enchanted(Enchantment::LuckOfTheSea, 3),
    );
    dress(&mut server, ana, items);
    server.select(ana, 0);
    server.input(ana, |input| {
        input.pitch = 20.0;
        input.yaw = 0.0;
    });
    server.tick();

    let bow_id = item(&server, "bow", 1).network_id;
    let rod_id = item(&server, "fishing_rod", 1).network_id;
    let boots_id = item(&server, "leather_boots", 1).network_id;
    let book_id = item(&server, "enchanted_book", 1).network_id;
    let potion_id = item(&server, "potion", 1).network_id;

    let mut found_tools = 0;
    for _ in 0..200 {
        if found_tools == 3 {
            break;
        }
        server.packets(ana);
        server.click_air(ana);
        server.tick();
        let hook_id = added_hooks(&server.packets(ana))[0].0;
        wait_for_bite(&mut server, ana, hook_id, 320);
        server.click_air(ana);
        server.tick();
        for (_, dropped) in server.level().dropped_items().iter() {
            let stack = dropped.stack();
            if stack.network_id == bow_id || stack.network_id == rod_id {
                assert!(stack.damage() > 0);
                assert!(!stack.enchantments().is_empty());
                found_tools += 1;
            } else if stack.network_id == boots_id {
                assert!(stack.damage() > 0);
            } else if stack.network_id == book_id {
                assert_eq!(stack.enchantments().len(), 1);
            } else if stack.network_id == potion_id {
                assert_eq!(stack.metadata, 0);
            }
        }
        server.ticks(25);
    }
    assert!(found_tools > 0, "no bow or rod was ever fished");
}
