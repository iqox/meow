use meow_player::{Combat, Control, Module, PlayerId};
use meow_protocol::{GameMode, GamePacket};
use meow_testing::TestServer;

const NEAR: [f32; 3] = [2.5, 64.0, 0.5];

struct Duel;

impl Module for Duel {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        level.set_combat(Combat::default());
    }
}

fn worn_packets(server: &mut TestServer, id: PlayerId) -> [usize; 2] {
    let seen = server.packets(id);
    let held = |packet: &&GamePacket| matches!(packet, GamePacket::HeldItemUpdate(_));
    let armour = |packet: &&GamePacket| matches!(packet, GamePacket::MobArmourEquipment(_));
    [
        seen.iter().filter(held).count(),
        seen.iter().filter(armour).count(),
    ]
}

#[test]
fn others_hear_about_new_equipment_but_not_about_its_wear() {
    let Ok(mut server) = TestServer::new(GameMode::Survival) else {
        unreachable!("the game data is valid");
    };
    assert_eq!(server.level_mut().install(Duel), Ok(()));
    server.start();
    let ana = server.join("Ana");
    let bea = server.join("Bea");
    server.walk_to(bea, NEAR);
    server.ticks(20);
    worn_packets(&mut server, bea);
    assert!(server.hold(ana, "iron_chestplate", 1));
    server.click_air(ana);
    server.ticks(20);
    assert!(worn_packets(&mut server, bea)[1] > 0);
    assert!(server.hold(ana, "iron_sword", 1));
    server.ticks(20);
    assert!(worn_packets(&mut server, bea)[0] > 0);

    for _ in 0..2 {
        server.attack(ana, bea);
        server.attack(bea, ana);
        server.ticks(20);
    }
    let inventory = server.player(ana).unwrap().inventory();
    assert!(inventory.held().unwrap().damage() > 0);
    let armour = inventory.armour();
    assert!(armour.iter().any(|piece| piece.stack.damage() > 0));
    assert_eq!(worn_packets(&mut server, bea), [0, 0]);
}
