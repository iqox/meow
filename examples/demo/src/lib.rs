use meow::*;

static COINS: Saved<i64> = ranked("coins");

#[event]
fn join(player: Player) {
    player.message("Use /demo");
}

#[derive(Choice, Clone, Copy)]
enum Thing {
    Rain,
    Storm,
    Sun,
    Armour,
    Firework,
    Dust,
    Map,
    Copy,
    Replay,
    Coins,
    Sand,
    Float,
    Npc,
    Chest,
    Sign,
    Camera,
    Zoom,
    Shake,
    Nojump,
    Fire,
    Xp,
    Hearts,
    Text,
    Tag,
    Freeze,
    Lightning,
    Compass,
    Hud,
    List,
    Haste,
    Sweep,
    Hunger,
    Face,
    Aim,
}

#[command("Shows one of the new things")]
fn demo(player: Player, thing: Thing) {
    show(player, thing);
}

#[event]
fn scene_ended(player: Player) {
    player.message("The camera is yours again");
}

#[event]
fn touched(player: Player, is_hit: bool) {
    player.message(if is_hit {
        "You hit it"
    } else {
        "You clicked it"
    });
}

#[event]
fn click_player(player: Player, other: Player) {
    player.message(format!("You clicked player {}", other.name()));
}

fn show(player: Player, thing: Thing) {
    match thing {
        Thing::Rain => return set_weather(Weather::Rain),
        Thing::Storm => return set_weather(Weather::Thunder),
        Thing::Sun => return set_weather(Weather::Clear),
        Thing::Armour => {
            for (piece, name) in [
                (Armour::Head, "leather_helmet"),
                (Armour::Chest, "leather_chestplate"),
                (Armour::Legs, "leather_leggings"),
                (Armour::Feet, "leather_boots"),
            ] {
                player.set_armour(piece, Item::new(name).dyed([40, 90, 220]));
            }
            return;
        }
        _ => {}
    }
    let Some(place) = player.position() else {
        return;
    };
    let [x, y, z] = [place.x, place.y, place.z];
    let [bx, by, bz] = [x, y, z].map(|axis| axis.floor() as i32);
    match thing {
        Thing::Rain | Thing::Storm | Thing::Sun | Thing::Armour => {}
        Thing::Firework => {
            for (side, shape, dye) in [
                (-4.0, BurstShape::Star, Dye::Red),
                (0.0, BurstShape::LargeBall, Dye::Lime),
                (4.0, BurstShape::Creeper, Dye::Yellow),
            ] {
                let burst = Burst::new(shape, &[dye]).with_trail();
                Firework::new()
                    .flying_for(30)
                    .burst(burst)
                    .launch([x + side, y + 1.0, z + 8.0]);
            }
        }
        Thing::Dust => {
            for (side, colour) in [(-1.5, [255, 0, 0]), (0.0, [0, 255, 0]), (1.5, [0, 0, 255])] {
                for up in 0..10 {
                    show_dust(colour, [x + side, y + 0.5 + up as f32 * 0.2, z + 3.0]);
                }
            }
            player.message("Red, green and blue dust");
        }
        Thing::Map => {
            draw_map("red", Picture::new(128, 128).fill([255, 0, 0]));
            player.give(Item::map("red"));
            player.message("Hold the map: it must be RED");
        }
        Thing::Copy => {
            let from = [bx - 4, by - 1, bz - 4];
            let to = [bx + 4, by + 5, bz + 4];
            if let Some(copy) = Building::copy(from, to) {
                copy.turned(1).mirrored().paste([bx + 12, by - 1, bz - 4]);
                copy.forget();
                player.message("Copied 12 blocks to the east");
            } else {
                player.message("It could not be copied");
            }
        }
        Thing::Replay => {
            let from = [bx - 40, (by - 10).max(-64), bz - 40];
            let to = [bx + 40, by + 40, bz + 40];
            if let Some(recording) = Recording::start(from, to, seconds(60)) {
                player.message("Recording for 10 seconds: move and place blocks near here");
                after(seconds(10), move || {
                    if let Some(replay) = recording.stop() {
                        let is_playing = replay.play().is_some();
                        player.message(if is_playing {
                            "Now it plays again"
                        } else {
                            "It cannot be played"
                        });
                    }
                });
            } else {
                player.message("Recording could not start");
            }
        }
        Thing::Coins => {
            COINS
                .add(player, 5)
                .then(move |total| player.message(format!("{total} coins, saved")));
        }
        Thing::Sand => drop_sand(player, bx, by, bz),
        Thing::Float => {
            Display::item("golden_apple")
                .labelled("§6First prize")
                .at([x - 2.0, y + 1.5, z + 3.0])
                .show();
            Display::block("gold_block")
                .scale(0.5)
                .at([x + 2.0, y + 1.5, z + 3.0])
                .show();
        }
        Thing::Npc => {
            Display::character(player)
                .labelled("Shop")
                .watching(8.0)
                .at([x, y, z + 4.0])
                .show();
        }
        Thing::Chest => {
            let position = [bx, by, bz + 2];
            set_block(position, "chest");
            for (slot, name) in [
                (0, "diamond_sword"),
                (13, "golden_apple"),
                (26, "ender_pearl"),
            ] {
                set_chest_item(position, slot, name);
            }
        }
        Thing::Sign => {
            let position = [bx, by, bz + 2];
            set_block(position, "standing_sign");
            write_sign(position, "Red team\n0 / 4");
        }
        Thing::Camera => {
            let centre = [x, y, z];
            let views = [
                [14.0, 8.0, 14.0],
                [14.0, 6.0, -14.0],
                [-14.0, 5.0, -14.0],
                [-14.0, 4.0, 14.0],
            ]
            .map(|[right, up, front]| View::at([x + right, y + up, z + front]).looking_at(centre));
            let scene = Scene::new()
                .fade(Fade::black().times(10, 10, 20))
                .wait(10)
                .travel(views, seconds(8))
                .glide(View::at([x, y + 2.0, z + 6.0]).looking_at(centre), 40)
                .wait(20);
            player.play_scene(scene);
        }
        Thing::Zoom => {
            player.play_scene(Scene::new().unlocked().zoom(30.0, 20).wait(seconds(4)));
        }
        Thing::Shake => {
            player.play_scene(
                Scene::new()
                    .unlocked()
                    .shake(ShakeKind::Rotational, 0.6, 60)
                    .wait(60),
            );
        }
        Thing::Nojump => {
            player.lock_input(&[InputLock::Jumping]);
            after(seconds(8), move || player.unlock_input());
        }
        Thing::Fire => {
            player.set_burning(true);
            after(seconds(5), move || player.set_burning(false));
        }
        Thing::Xp => player.set_experience(7, 0.5),
        Thing::Hearts => player.add_effect(Effect::Absorption, 2, seconds(60), true),
        Thing::Text => {
            Display::text("Hello!\nFloating text")
                .at([x, y + 2.5, z + 2.0])
                .show();
        }
        Thing::Tag => {
            player.set_name_tag("VIP Tester");
            player.set_text_below_name("10 wins");
        }
        Thing::Freeze => {
            player.freeze();
            after(seconds(3), move || player.unfreeze());
        }
        Thing::Lightning => {
            show_lightning([x, y, z + 6.0]);
            play_sound("ambient.weather.thunder", place);
        }
        Thing::Compass => player.point_compass([x + 100.0, y, z]),
        Thing::Hud => {
            player.hide_hud(&[HudElement::Health, HudElement::Food, HudElement::HotBar]);
            after(seconds(5), move || player.show_hud());
        }
        Thing::List => player.set_list_name("§c[Red] Tester"),
        Thing::Haste => player.add_effect(Effect::Haste, 3, seconds(30), true),
        Thing::Sweep => {
            clear_dropped_items([bx - 16, by - 16, bz - 16], [bx + 16, by + 16, bz + 16])
        }
        Thing::Hunger => player.set_food(6),
        Thing::Face => player.teleport_facing(place, 0.0, 90.0),
        Thing::Aim => {
            let answer = match player.aims_at(50.0) {
                Some(aim) => {
                    if let Some(other) = aim.player {
                        format!("Player {}, {:.1} blocks away", other.name(), aim.distance)
                    } else if let Some(block) = aim.block {
                        format!(
                            "Block {:?}, {:.1} blocks away",
                            block.position(),
                            aim.distance
                        )
                    } else {
                        "Nothing".to_owned()
                    }
                }
                None => "Nothing".to_owned(),
            };
            player.message(answer);
        }
    }
}

fn drop_sand(player: Player, bx: i32, by: i32, bz: i32) {
    let base = bx.div_euclid(16) * 16;
    for round in 0..12_u32 {
        after(1 + round * 80, move || {
            for side in [1, 5, 9, 13] {
                for up in 0..5 {
                    let position = [base + side, by + up, bz + 7];
                    if block_at(position).is_some_and(|block| !block.is("air")) {
                        set_block(position, "air");
                    }
                }
            }
            after(15, move || {
                player.message(format!("Round {}", round + 1));
                for side in [1, 5, 9, 13] {
                    for up in 6..10 {
                        set_block([base + side, by + up, bz + 7], "sand");
                    }
                }
            });
        });
    }
}
