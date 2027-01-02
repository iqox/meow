use std::sync::Arc;

use bytes::BytesMut;
use meow_player::{Control, Module, PlayerId, PlayerProfile};
use meow_protocol::{
    GameMode, GamePacket, MAX_SKIN_SIDE, PersonaPiece, PieceTint, Skin, SkinAnimation, SkinImage,
};
use meow_testing::TestServer;

struct Disguise(PlayerId);

impl Module for Disguise {
    type Player = ();

    fn started(&mut self, level: &mut Control<'_, Self>) {
        if let Some(mut player) = level.player(self.0) {
            player.set_skin(skin(200));
        }
    }
}

const PAUSE: u32 = 200;

fn skin(shade: u8) -> Arc<Skin> {
    Arc::new(Skin::from_pixels(64, 64, vec![shade; 64 * 64 * 4], false).unwrap())
}

fn arena() -> (TestServer, [PlayerId; 2]) {
    let Ok(mut server) = TestServer::new(GameMode::Survival) else {
        unreachable!("the game data is valid");
    };
    server.start();
    let players = [("Ana", 1), ("Bea", 2)].map(|(name, number)| {
        server.join_as(PlayerProfile {
            name: name.to_owned(),
            uuid: [number; 16],
            xuid: number.to_string(),
            play_fab_id: String::new(),
            skin: skin(number),
        })
    });
    server.ticks(20);
    for id in players {
        server.packets(id);
    }
    (server, players)
}

fn choose(server: &mut TestServer, id: PlayerId, skin: &Arc<Skin>) {
    server.send(id, GamePacket::PlayerSkin([9; 16], Arc::clone(skin)));
    server.ticks(2);
}

fn seen(server: &mut TestServer, id: PlayerId) -> Vec<([u8; 16], Arc<Skin>)> {
    let packets = server.packets(id).into_iter();
    let skins = packets.filter_map(|packet| match packet {
        GamePacket::PlayerSkin(uuid, skin) => Some((uuid, skin)),
        _ => None,
    });
    skins.collect()
}

#[test]
fn others_see_a_new_skin_under_the_real_player() {
    let (mut server, [ana, bea]) = arena();
    choose(&mut server, ana, &skin(50));
    assert_eq!(seen(&mut server, bea), [([1; 16], skin(50))]);
    assert_eq!(seen(&mut server, ana), []);
    assert_eq!(server.level().profile(ana).unwrap().skin, skin(50));
    choose(&mut server, ana, &skin(50));
    server.ticks(PAUSE);
    assert_eq!(seen(&mut server, bea), []);
}

#[test]
fn many_changes_become_one_after_a_pause() {
    let (mut server, [ana, bea]) = arena();
    for shade in 50..90 {
        choose(&mut server, ana, &skin(shade));
    }
    assert_eq!(seen(&mut server, bea), [([1; 16], skin(50))]);
    server.ticks(PAUSE);
    assert_eq!(seen(&mut server, bea), [([1; 16], skin(89))]);
}

#[test]
fn a_skin_given_by_the_server_stays() {
    let (mut server, [ana, bea]) = arena();
    assert_eq!(server.level_mut().install(Disguise(ana)), Ok(()));
    server.start();
    assert_eq!(seen(&mut server, bea), [([1; 16], skin(200))]);
    for answer in [skin(1), skin(200), skin(77)] {
        choose(&mut server, ana, &answer);
        server.ticks(PAUSE);
    }
    assert_eq!(seen(&mut server, bea), []);
    assert_eq!(server.level().profile(ana).unwrap().skin, skin(200));
}

fn full() -> Skin {
    let image = |side: u32| SkinImage {
        width: side,
        height: side,
        data: vec![7; (side * side * 4) as usize],
    };
    Skin {
        cape: image(8),
        cape_id: "cape".to_owned(),
        full_id: "full".to_owned(),
        animation_data: b"{}".to_vec(),
        colour: [1, 2, 3, 4],
        persona: true,
        animations: vec![SkinAnimation {
            image: image(16),
            animation_type: 1,
            frame_count: 2.0,
            expression_type: 1,
        }],
        persona_pieces: vec![PersonaPiece {
            piece_id: "piece".to_owned(),
            piece_type: 3,
            pack_id: [5; 16],
            default: true,
            product_id: "product".to_owned(),
        }],
        piece_tints: vec![PieceTint {
            piece_type: "hands".to_owned(),
            colours: [[1, 2, 3, 4], [5, 6, 7, 8], [0; 4], [9; 4]],
        }],
        ..Skin::from_pixels(64, 64, vec![3; 64 * 64 * 4], true).unwrap()
    }
}

fn decoded(skin: Skin) -> Option<GamePacket> {
    let mut bytes = BytesMut::new();
    let packet = GamePacket::PlayerSkin([3; 16], Arc::new(skin));
    assert_eq!(packet.encode(&mut bytes), Ok(()));
    for cut in [1, 20, bytes.len() / 2, bytes.len() - 1] {
        assert!(GamePacket::decode(&bytes[..cut]).is_err());
    }
    GamePacket::decode(&bytes).ok()
}

#[test]
fn a_skin_survives_the_wire_and_a_bad_one_is_refused() {
    let whole = GamePacket::PlayerSkin([3; 16], Arc::new(full()));
    assert_eq!(decoded(full()), Some(whole));
    let wide = MAX_SKIN_SIDE + 1;
    let huge = SkinImage {
        width: wide,
        height: 1,
        data: vec![0; wide as usize * 4],
    };
    let short = SkinImage {
        width: 64,
        height: 64,
        data: vec![0; 64],
    };
    for image in [huge, short, SkinImage::default()] {
        assert_eq!(decoded(Skin { image, ..full() }), None);
    }
    for broken in [
        Skin {
            skin_id: String::new(),
            ..full()
        },
        Skin {
            resource_patch: b"{}".to_vec(),
            ..full()
        },
        Skin {
            geometry: b"{".to_vec(),
            ..full()
        },
    ] {
        assert_eq!(decoded(broken), None);
    }
    let animation = SkinAnimation {
        frame_count: f32::NAN,
        ..full().animations[0].clone()
    };
    let animations = vec![animation];
    assert_eq!(
        decoded(Skin {
            animations,
            ..full()
        }),
        None
    );
}
