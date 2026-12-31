use std::sync::mpsc::{Receiver, sync_channel};

use meow_gameplay::fire;
use meow_player::{Control, Module, Projectile, Zone};
use meow_protocol::GameMode;
use meow_testing::{GROUND, TestServer};

struct StationaryTnt(Receiver<[f32; 3]>);

impl Module for StationaryTnt {
    type Player = ();

    fn ticked(&mut self, level: &mut Control<'_, Self>) {
        if let Ok(position) = self.0.try_recv() {
            assert!(
                level
                    .launch(Projectile::primed_tnt(80), None, position, [0.0; 3])
                    .is_some()
            );
        }
    }
}

#[test]
fn stationary_tnt_breaks_as_much_terrain_as_bedrock() {
    let mut server = TestServer::new(GameMode::Creative).unwrap();
    let (send, receive) = sync_channel(1);
    server.level_mut().install(StationaryTnt(receive)).unwrap();
    server.level_mut().install(fire::module()).unwrap();
    server.start();
    server.join("Ana");
    server.ticks(10);
    let y = GROUND + 16;
    for (material, z, spawn_z, expected_total) in [
        ("dirt", -12, -11.5, 645..=705),
        ("stone", 12, 12.5, 66..=78),
    ] {
        let mut total = 0;
        for (x, spawn_x) in [(-18, -17.5), (0, 0.5), (18, 18.5)] {
            let low = [x - 6, y - 6, z - 6];
            let high = [x + 6, y + 6, z + 6];
            let [lx, ly, lz] = low;
            let [hx, hy, hz] = high;
            let lines = server.console(&format!("fill {lx} {ly} {lz} {hx} {hy} {hz} {material}"));
            assert!(lines.iter().any(|line| line.contains("filled")));
            server.console(&format!("fill {x} {y} {z} {x} {y} {z} air"));
            send.send([spawn_x, f32::from(i16::try_from(y).unwrap()), spawn_z])
                .unwrap();
            server.ticks(84);
            total += Zone::between(low, high)
                .blocks()
                .filter(|&position| server.block_at(position) == Some("minecraft:air"))
                .count()
                - 1;
        }
        assert!(expected_total.contains(&total), "{material}: {total}");
    }
}
