use meow_player::{Decision, Module, Modules, PlayerView, Terrain};
use meow_protocol::{BLOCK_ACTION_START_BREAK, BlockAction, GameMode, GamePacket};
use meow_testing::{GROUND, TestServer};

const BELL: [i32; 3] = [2, GROUND + 1, 2];

struct Quiet;

impl Module for Quiet {
    type Player = ();

    fn may_use(
        &mut self,
        player: &mut PlayerView<'_, ()>,
        _: &Terrain<'_>,
        position: [i32; 3],
    ) -> Decision {
        Decision::allow_if(player.profile.name != "Leo" || position != BELL, "quiet")
    }
}

fn rings(packets: Vec<GamePacket>, direction: i32) -> (usize, usize) {
    let mut sound = 0;
    let mut swing = 0;
    for packet in packets {
        match packet {
            GamePacket::WorldSound(event) if event.sound == "block.bell.hit" => sound += 1,
            GamePacket::BlockActorData(actor)
                if actor.position == BELL
                    && actor.data.get("Ringing").and_then(meow_nbt::NbtTag::as_i8) == Some(1) =>
            {
                assert_eq!(
                    actor
                        .data
                        .get("Direction")
                        .and_then(meow_nbt::NbtTag::as_i32),
                    Some(direction)
                );
                swing += 1;
            }
            _ => {}
        }
    }
    (sound, swing)
}

#[test]
fn using_or_hitting_a_bell_sends_one_ring_and_respects_permission() {
    let modules = Modules::default().with(|| Quiet);
    let mut server = TestServer::with_modules(GameMode::Survival, &modules).unwrap();
    server.start();
    let ana = server.join("Ana");
    let leo = server.join("Leo");
    server.ticks(5);
    let [x, y, z] = BELL;
    server.console(&format!("fill {x} {y} {z} {x} {y} {z} bell"));
    server.click_face(leo, BELL, 2);
    server.ticks(3);
    assert_eq!(rings(server.packets(ana), 2), (0, 0));
    server.click_face(ana, BELL, 2);
    server.click_face(ana, BELL, 2);
    server.ticks(3);
    assert_eq!(rings(server.packets(leo), 2), (1, 1));
    server.input(ana, |input| {
        input.block_actions.push(BlockAction {
            action: BLOCK_ACTION_START_BREAK,
            position: BELL,
            face: 3,
        });
    });
    server.tick();
    assert_eq!(rings(server.packets(leo), 0), (1, 1));
    assert_eq!(server.block_at(BELL), Some("minecraft:bell"));
    assert!(
        server
            .level()
            .world()
            .block_data(BELL)
            .is_none_or(|data| data.get("Ringing").is_none())
    );
}
