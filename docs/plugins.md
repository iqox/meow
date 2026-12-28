# Plugins

A plugin is one `.wasm` file in the `plugins/` folder. xo loads every file of
that folder when it starts, and each world runs its own copy of the plugin.

`examples/spleef` is a whole minigame in fewer than 200 lines: a menu, a
countdown, an arena, winners, and texts that the owner can edit.
`examples/duel` is a 1v1 duel in fewer than 160 lines that keeps wins
with `Saved` and shows them in the player list. `examples/demo` shows almost
everything a plugin can do, one thing at a time.

## Your first plugin

You need Rust and its WebAssembly target:

```
rustup target add wasm32-wasip1
```

In the folder of the server:

```
xo new greeter
```

It creates the folder `greeter` with a plugin that works. Change
`greeter/src/lib.rs`, build it, and write `reload` in the server:

```
xo build greeter
```

With the source code of xo, write `cargo run -- new greeter` and `cargo run --
build greeter` instead.

A plugin is made of functions:

```rust
use xo::*;

#[event]
fn join(player: Player) {
    player.message("Welcome!");
}

#[event]
fn break_block(player: Player, block: Block) -> Answer {
    if block.is("bedrock") {
        return deny("You cannot break that");
    }
    allow()
}

#[command("Heals you")]
fn heal(player: Player, amount: Option<u8>) {
    player.heal(amount.unwrap_or(20));
    after(seconds(3), move || player.message("Feeling better?"));
}
```

## Reload

`reload` reads the `plugins/` folder again. It opens the new files, closes the
ones that are gone and restarts the ones that changed; the others keep what they
remember. A restarted plugin receives `start`, not a `join` for each player who
was already inside: use `players()` there. If a file is wrong, nothing changes
and the answer says why.

## Events

The name of the function says which event it wants. Write only the parameters
that you need.

| Event | Parameters | Can answer |
|---|---|---|
| `prepare` | | no |
| `start` | | no |
| `join` | `player: Player` | no |
| `leave` | `player: Player`, `name: String` | no |
| `chat` | `player: Player`, `message: String` | yes |
| `break_block` | `player: Player`, `block: Block` | yes |
| `place_block` | `player: Player`, `block: Block` | yes |
| `click_block` | `player: Player`, `block: Block` | yes |
| `drop_item` | `player: Player`, `item: String` | yes |
| `hurt` | `player: Player`, `attacker: Option<Player>`, `amount: f32`, `cause: String` | yes |
| `moved` | `player: Player`, `position: Position` | no |
| `death` | `player: Player`, `killer: Option<Player>`, `cause: String` | no |
| `respawn` | `player: Player` | no |
| `use_item` | `player: Player`, `item: String` | no |
| `release_item` | `player: Player`, `item: String`, `ticks: u32` | no |
| `consume` | `player: Player`, `item: String` | no |
| `click_player` | `player: Player`, `other: Player` | no |
| `projectile_hit` | `projectile: String`, `thrower: Option<Player>`, `player: Option<Player>`, `block: Option<Block>`, `position: Position`, `velocity: [f32; 3]` | no |
| `tick` | | no |
| `swing` | `player: Player` | no |
| `was_hurt` | `player: Player`, `attacker: Option<Player>`, `amount: f32`, `cause: String` | no |
| `dying` | `player: Player`, `killer: Option<Player>` | yes |
| `jump` | `player: Player` | no |
| `land` | `player: Player`, `blocks: f32` | no |
| `sneak` | `player: Player`, `is_sneaking: bool` | no |
| `hold_slot` | `player: Player`, `slot: u8` | no |
| `broke_block` | `player: Player`, `block: Block` | no |
| `placed_block` | `player: Player`, `block: Block` | no |
| `pick_up_item` | `player: Player`, `item: String` | yes |
| `picked_up` | `player: Player`, `item: String`, `count: u32` | no |
| `craft` | `player: Player`, `item: String`, `count: u32` | no |
| `move_items` | `player: Player` | yes |
| `told` | `world: String`, `message: String` | no |
| `copy_failed` | `world: String`, `reason: String` | no |
| `scene_ended` | `player: Player` | no |
| `wrote_sign` | `player: Player`, `block: Block` | no |
| `touched` | `player: Player`, `display: Shown`, `is_hit: bool` | no |

`use_item` happens when a player clicks with an item in the hand and the click
did not open or use a block, `release_item`
when they let go of a bow (`ticks` says how long it was held) and `consume` when
they finish eating or drinking. `tick` runs once in each tick of the world for
plugins that write it. `was_hurt` runs after the damage is done, while `hurt` is
asked before; `hurt`, `was_hurt` and `death` pass the damage `cause` in
snake_case (`"attack"`, `"projectile"`, `"explosion"`, `"fire"`, `"fall"`,
`"void"`, `"cactus"`, `"drowning"`, `"suffocation"`, `"poison"`, `"wither"`,
or `"other"`). `land` reports falls over half a block, `broke_block` and
`placed_block` run after the block changed, `craft` runs once for each
crafted result, `wrote_sign` runs after a player writes on a sign,
`scene_ended` runs when a player's camera returns at the end of a scene, and
`touched` runs when a player clicks or hits a display shown by that plugin.

An event that can answer returns an `Answer`: `allow()` or `deny("the reason")`.
`allow_if(is_right)` allows or refuses without a text. In `pick_up_item`, a
refusal shows no message in chat. In `break_block`, `allow().without_drops()` breaks the block without dropping
items. In `hurt`, `allow().with_damage(0.5)` sets the damage and `allow().without_critical()` removes the critical hit (both can be used together). In `dying`, `allow().keep_items()` keeps the player's items and `allow().respawn_at([x, y, z])` brings the player back at once at that place. In other events these act like `allow()`. Without an answer it is allowed.
In `chat`, `drop_item`, `hurt`, `dying`, `pick_up_item` and `move_items`,
`block_at` gives `None` and `is_loaded` gives `false`. Orders given inside these events, such as `player.message`, happen on the next
tick. In events that can answer, `player.take_item` takes nothing and returns
`false`, `player.count_item` gives 0, `player.is_cooling_down` gives `false`,
and `open_copy`, `Recording::start`, `recording.stop`, `replay.play`,
`playback.tick`, `Bot::spawn`, `Display::show`, `player.aims_at` and
`Building::copy` give `None`, while `is_copy()` still answers normally.

`click_block` runs once for each click on any block. `deny` stops everything that
the click would do: open the block, use it, or place what is in the hand.

`drop_item` gives the short name of the item, such as `"diamond"`. `moved` only
runs when the player enters a different block.

`block.positions()` returns every position that changes, starting with
`block.position()`, or only its own position in `click_block`, `block_at`, and
`projectile_hit`. If a break or placement would change more than 64 positions,
it is refused when a plugin hears that event.

## Commands

The parameters of the function are the arguments of the command. xo checks them
and completes them for the player. The function `go_home` is the command `/go-home`.

| Type | The player writes |
|---|---|
| `u8`, `u16`, `u32`, `i32` | a whole number that fits |
| `f32` | a number |
| `bool` | `true` or `false` |
| `Player` | the name of a player |
| `String` | a word |
| an enum with `#[derive(Choice)]` | one of its names |
| `Option<..>` | any of these, or nothing |

Use an enum when the command has a fixed list of words. The game shows the list
while the player types, and `TeamRed` is written `team_red`:

```rust
#[derive(Choice)]
enum Shop {
    Open,
    Close,
}

#[command("Opens or closes the shop", operator)]
fn shop(shop: Shop) -> &'static str {
    match shop {
        Shop::Open => "The shop is open",
        Shop::Close => "The shop is closed",
    }
}
```

When the first parameter is a `Player`, it is who typed the command. Return a
text (or `Option`) to answer, or a `Result` to answer with an error. `#[command("Heals you",
operator)]` keeps the command for operators.

## Showing things and playing sounds

- `player.title("Go!")` shows a title on screen. For a subtitle or custom times,
  build `Title::new("Go!").subtitle("Last one wins").times(0, 20, 5)` and call
  `player.show_title(&title)`. `player.clear_title()` clears it.
- `player.action_bar("3 left")` shows text above the hotbar,
  `player.show_toast("Title", "Text")` shows a toast, `player.show_popup("Text")`
  shows a popup, and `player.show_tip("Text")` shows a tip.
- `player.sidebar("Spleef", ["Players: 3", "Time: 20"])` shows up to 15 lines on
  the side of the screen, and `player.hide_sidebar()` removes it.
- `player.show_boss_bar(&BossBar::new("Storm").progress(0.5).colour(BarColour::Red).style(BarStyle::TenParts))`
  shows a boss bar, and `player.hide_boss_bar()` removes it.
- `player.sound("random.click")` plays a sound to the player,
  `play_sound("random.orb", position)` plays a sound for everyone near that
  position, `player.stop_sound("random.click")` stops one, and
  `player.stop_all_sounds()` stops all sounds.
- `player.hide_hud(&[HudElement::Health, HudElement::Food])` hides HUD parts,
  and `player.show_hud()` brings them back.
- `player.fade(Fade::black().times(10, 20, 10))` fades the screen, and
  `player.shake_camera(ShakeKind::Positional, 0.5, seconds(2))` shakes the
  camera.
- `player.show_menu(menu)` shows a menu with up to 64 buttons. Each button runs
  a function of yours, which takes the player and, if it wants, what the plugin
  remembers:

  ```rust
  let menu = Menu::new("Spleef")
      .text("Players waiting: 3")
      .button("Play", enter)
      .button("Not now", |_| {});
  player.show_menu(menu);
  ```

  `button_with_image("Play", "textures/items/diamond_shovel", enter)` adds a
  picture. In a closure write the type: `|player: Player| player.message("Hi")`.
  A new menu replaces the one that is open.
- `player.show_chest(menu)` shows a chest menu with `rows(3)` or `rows(6)` where
  items cannot be taken out, and `player.close_chest()` closes it:

  ```rust
  let menu = ChestMenu::new("Vault")
      .rows(3)
      .slot(13, Item::new("emerald").named("Claim Relic"), |player: Player, game: &mut Vault| {
          game.claims += 1;
          player.give("emerald");
      });
  player.show_chest(menu);
  ```

## Game mode, state and items

- `player.set_game_mode(GameMode::Adventure)` changes the mode, and
  `player.game_mode()` returns `Option<GameMode>`.
- `player.keep_state()` saves a player's items, position, health and mode before
  a match, and `player.restore_state()` puts them back.
- `Item::new("diamond_shovel").count(1).named("Snow breaker").unbreakable().enchant("efficiency", 5)`
  builds an item, and `Item::new("leather_helmet").dyed([40, 90, 220])` dyes a
  leather piece for a team game. `player.give("apple")` accepts either an `Item`
  or a plain name.
- `player.set_item(slot, item)` puts an item in a slot (or clears it with
  `None`), `player.hold(slot)` chooses the hotbar slot, `player.clear_items()`
  empties the inventory, and `player.held_item()` returns `Option<Item>` with
  `name()` and `is("diamond_shovel")`.
- `player.set_armour(Armour::Head, "iron_helmet")` equips `Armour::{Head,
  Chest, Legs, Feet}` (or clears with `None`), `player.set_offhand("shield")`
  equips or clears the offhand, and `player.damage_held(1)` wears the held item.
- `player.count_item("arrow")` counts matching items, `player.take_item("arrow",
  1)` takes them and returns `bool`, and `player.cool_down("ender_pearl",
  seconds(3))` / `player.is_cooling_down("ender_pearl")` manage cooldowns.
- `player.add_effect(Effect::Regeneration, 2, seconds(5), true)` adds an `Effect`;
  write `false` at the end to hide its particles,
  `player.remove_effect(Effect::Regeneration)` removes one effect,
  `player.clear_effects()` removes all effects, `player.set_food(19)` sets
  food up to 20, and `player.pause_hunger(true)` pauses hunger for that player.
- `player.hurt(4.0)` deals normal damage, `player.kill()` kills the player,
  `player.set_max_health(40.0)` changes maximum health,
  `player.set_experience(5, 0.5)` sets the experience level and bar, and
  `player.ignite(seconds(5))`, `player.set_burning(true)`, and
  `player.extinguish()` control fire.
- `player.push([x, y, z])` pushes the player, `player.lift([x, y, z])` pushes
  without fall damage from that height, `player.freeze()` / `player.unfreeze()`
  hold or release the player, `player.allow_flight(true)` allows flying, and
  `player.set_walk_speed(0.2)` / `player.set_fly_speed(0.1)` change movement
  speeds.
- `player.set_respawn(position)` sets the respawn point,
  `player.protect(ticks)` protects the player from damage for that many ticks,
  `player.send_to_world("lobby")` moves the player to another open world,
  `player.transfer("example.com", 19132)` sends the player to another server,
  and `player.kick("reason")` disconnects them.
- `player.set_name_tag("text")` / `player.clear_name_tag()`,
  `player.set_text_below_name("10 wins")` sets text under the name tag,
  `player.set_list_name("text")` / `player.clear_list_name()`, and
  `player.hide_from(other)` / `player.show_to(other)` change how the player is
  seen.
- `player.point_compass(position)` points the compass toward a flag or base,
  and `player.lock_input(&[InputLock::Jumping])` / `player.unlock_input()` lock
  or unlock movement keys during a cutscene or countdown.
- `player.throw(Projectile::arrow(), 1.5)` throws a `Projectile` (up to 64 per
  tick), `player.set_score(5)` sets the score, `player.look_direction()` returns
  `Option<[f32; 3]>`, `player.rotation()` returns pitch and yaw as
  `Option<[f32; 2]>`, `player.aims_at(50.0)` returns `Option<Aim>` (with
  `player: Option<Player>`, `block: Option<Block>`, and `distance: f32`) for a
  laser-tag or sniper check, and `player.is_operator()` tells whether the
  player is an operator.
- Players that a plugin froze, slowed down, hid, locked input on, or left with a
  boss bar or a hidden HUD go back to normal when that plugin stops, restarts,
  or is removed on reload.

## Blocks, positions and worlds

- `fill([x, y, z], [x, y, z], "snow")` and `set_block([x, y, z], "snow")` work
  even in places that are not loaded yet, such as in `start`, loading the chunks
  for the edit and releasing them after. Errors such as positions outside the
  world height or too many kept columns are written once in the server log with
  the name of the plugin.
- `write_sign([x, y, z], "Arena\nOpen")` writes on the front of a loaded sign,
  and `set_chest_item([x, y, z], slot, Item::new("gold_nugget").count(5))` puts
  an item into (or clears with `None`) a slot of a loaded chest, barrel or
  shulker box.
- `keep_loaded(from, to)` keeps a zone loaded (with the same bounds and volume
  limits as `fill`, up to 16 zones per plugin, released when the plugin stops
  or restarts), and `is_loaded(position)` tells whether a position is loaded:

  ```rust
  keep_loaded([200, 64, 200], [215, 70, 215]);
  if is_loaded([205, 65, 205]) {
      write_sign([205, 65, 205], "Ready");
  }
  ```
- `explode(position, power)` breaks blocks and hurts nearby players with power
  between 0 and 10 (up to 8 explosions per tick).
  `Explosion::new(power).at(position).by(player).without_blocks().without_damage().explode()`
  gives more control over an explosion using the same limits.
- `set_weather(Weather::Rain)` changes the weather (`Clear`, `Rain`, or
  `Thunder`), `set_time(ticks)` sets the world time, `time()` reads it,
  `show_lightning(position)` strikes a decorative bolt when a boss spawns,
  `show_particle("minecraft:heart_particle", position)` shows a particle, and
  `show_dust([255, 80, 40], position)` draws coloured dust for team trails (256
  total particles and dust per tick).
- `drop_item(position, Item::new("gold_ingot").count(3))` drops items at a
  prize spawner, and `clear_dropped_items(from, to)` sweeps dropped items inside
  an arena box (same bounds and volume limits as `fill`).
- `Firework::new().flying_for(30).burst(Burst::new(BurstShape::Star, &[Dye::Red]).with_trail()).launch(position)`
  launches a celebratory firework (up to 16 per tick, 7 bursts per rocket, and 8
  colours per burst).
- `set_combat(Combat::new().fall_damage(false).instant_respawn(true).keep_items(true))`
  sets combat rules, `show_health_below_names("text")` shows health below names,
  and `show_scores_in_list("Duels won")` shows scores in the player list.
  `set_combat(None)`, `hide_health_below_names()`, and `hide_scores_in_list()`
  undo them, and so does removing the plugin.
- `is_main_world()` returns `true` in the main world and `false` in other worlds.
- `Position` can be built from both `[f32; 3]` and `[i32; 3]`, so
  `player.teleport([4, 64, 4])` works directly, and
  `player.teleport_facing(position, 0.0, 90.0)` also sets where they look.
- Unknown item, block, enchantment, effect, projectile or sound names do nothing
  and are written once in the server log with the name of the plugin.

## Displays

`Display::text("Hello")`, `Display::item("diamond")`,
`Display::block("stone")` and `Display::character(player)` (using the skin of a
player in the world) show floating text, items, blocks and NPCs in the world,
with `.at(position)`, `.scale(2.0)`, `.labelled("Shop")`, `.watching(8.0)` and
`.only_for(player)`:

```rust
if let Some(shop) = Display::character(player)
    .labelled("Shop")
    .watching(8.0)
    .at([0.5, 64.0, 4.5])
    .show()
{
    shop.set_text("Open!");
    shop.move_to([0.5, 64.0, 5.5]);
}

#[event]
fn touched(player: Player, display: Shown, is_hit: bool) {
    player.message(if is_hit { "Ouch!" } else { "Welcome to the shop" });
}
```

- `show()` returns `Option<Shown>` (or `None` over the limit of 256 per plugin,
  when the skin player is missing, with invalid values, or in events that can
  answer).
- `touched` only fires for the plugin that showed that display.
- A plugin can only change and remove displays that it made, and they leave when
  the plugin stops, restarts, or is removed on reload.

## Bots

A plugin can spawn bots (players that the plugin moves). `Bot::new("Bot").spawn()`
returns `Option<Player>` (or `None` over the world limit or in events that can
answer):

```rust
let bot: Option<Player> = Bot::new("Bot")
    .name_tag("Vantorio")
    .skin(SKIN)
    .at([10.5, 64.0, 0.5])
    .facing(90.0)
    .delay(2)
    .spawn();
```

- `skin` and `slim_skin` take 64 by 64 RGBA pixels (16,384 bytes). Without a
  skin, or with another length, the bot uses the server's default skin.
- `bot.steer(Steering { forward: 1.0, sprint: true, yaw: 90.0, ..Steering::default() })`
  moves and turns the bot, `bot.swing()` makes it swing and attack,
  `bot.remove_bot()` removes it, and `player.is_bot()` tells whether a player
  is a bot.
- A plugin can only steer, swing, and remove the bots that it made, and they
  leave the world when the plugin stops, restarts, or is removed on reload.

## Timers

`after(seconds(3), || ..)` runs once and `every(seconds(1), || ..)` repeats. Both
return a `Timer` with `cancel()`.

## Remembering things

Write a struct with `Default` and ask for it with `&mut`. xo keeps it while the
plugin is open and hands it to any event, command or timer that asks:

```rust
#[derive(Default)]
struct Match {
    players: Vec<Player>,
}

#[command("Joins the next match")]
fn play(player: Player, game: &mut Match) {
    game.players.push(player);
}

#[event]
fn leave(player: Player, game: &mut Match) {
    game.players.retain(|other| *other != player);
}
```

A function can ask for one struct. Each world has its own, and it is lost when
the server stops or the plugin changes. `examples/countdown` uses one with a
timer.

## Options

To let the owner of the server change values in a file, list them with
`options!`:

```rust
options! {
    "Seconds before a match begins"
    countdown: u32 = 5,
    "What everyone reads when it starts, {player} is the name"
    go: String = "Go!",
    "If the winner gets a prize"
    prize: bool = true,
}

#[event]
fn join(player: Player) {
    player.message(options().go.replace("{player}", &player.name()));
}
```

The text before each option becomes its comment in `plugin_data/<plugin>/config.toml` when
the file is missing; an existing file is never changed. The allowed types are
`bool`, `u8`, `u16`, `u32`, `i32`, `f32`, and `String`.

An option missing from the file keeps its default. An unknown name, a wrong
type, or a number out of range stops the server from starting, or is refused on
`reload` without changing anything. A `reload` that changes a value restarts
only that plugin.

## Saved data

`saved` and `ranked` keep values on disk across restarts and across worlds. Each
plugin only reaches its own keys, named with 1 to 64 characters of `a-z`, `0-9`,
and `_`.

```rust
static COINS: Saved<i64> = ranked("coins");
static TITLE: Saved<String> = saved("title");

#[event]
fn death(killer: Option<Player>) {
    if let Some(killer) = killer {
        COINS.add(killer, 5).then(move |total| {
            killer.message(format!("{total} coins"));
        });
    }
}

#[command("Buys a bow")]
fn buy(player: Player) {
    COINS.take(player, 50).then(move |is_paid| {
        if is_paid {
            player.give("bow");
        }
    });
}
```

- The allowed types are `i64`, `bool`, and `String` (up to 4 KiB).
- Pass a `Player`, or `SERVER` for a value of the whole server.
- `get` reads a value (`0`, `false`, or `""` when missing), `set` writes one,
  `remove` deletes one, and `add` and `take` change a `Saved<i64>`.
- `ranked` makes a `Saved<i64>` whose highest values can be listed with
  `top(count)` (up to 100 `Place { name, value }` entries).
- `then` runs later, when the value was read or changed.
  `then_with(|total, game: &mut Match| ...)` also gives what the plugin
  remembers. For `take` it runs with `false` when there is not enough. Without
  `then`, nothing is kept waiting.
- The data of a player can still be changed in `leave`.
- If a request fails (such as a bad key, a player who already left, or more than 128
  requests waiting in one world), the server writes why in the log with the name
  of the plugin and forgets the work.

Each key is a file that you can read, `plugin_data/<plugin>/saved/<key>.toml`,
with players named by their Xbox id:

```toml
[players]
"2535400000000000" = { value = 55, name = "Ana" }
```

Stop the server before you edit it: a running server does not read the file
again, and writes over it. A mistake in the file stops the start and says where
it is. Changes reach the disk about a second later, and at once with `stop` or
`backup now`, so a power cut can lose the last second. Make related changes to
values that must never disagree in one key, because each key is its own file.

## Your own files

`Config` is a file of your plugin that you read and change from code, such as
kits, shops, or places. The end of its name chooses the format: `.toml`,
`.json`, `.yml`, or `.yaml`. Without one it is `.toml`.

```rust
static KITS: Config = config("kits.json");
static ARENA: Config = config_from("arena.yml", include_str!("../arena.yml"));

#[command("Sets the size of a team", operator)]
fn size(player: Player, team: String, size: u8) {
    let old = ARENA.get::<u8>(&format!("{team}.size")).unwrap_or(1);
    ARENA.set(&format!("{team}.size"), size);
    KITS.set("last.place", player.position());
    player.message(format!("{old} -> {size}"));
}
```

- The files are in `plugin_data/<plugin>/`. `config_from` writes the file the
  first time with the text you give it, comments included.
- `get` answers at once with `Some(value)`, or `None` when it is missing or is
  of another type. Dots go inside: `red.items.0` is the first of the `items` of
  `red`.
- `set` writes one value and leaves the rest, `remove` deletes one, `has` says
  if it exists, and `names("red")` lists what is inside. An empty path, `""`, is
  the whole file.
- The types are `bool`, whole numbers up to `i64`, `f32`, `f64`, `String`, lists
  such as `Vec<String>` or `[f32; 3]`, `Position`, `BTreeMap<String, T>`, and `ConfigValue`
  for anything.
- Every world sees a change at once, and it reaches the disk about a second
  later. Changing a file from code removes its comments.
- The owner can edit the files: `reload` reads them again. A mistake stops the
  start, or is refused on `reload`, and says in which file it is.
- Names have 1 to 64 characters of `a-z`, `0-9`, `-`, and `_`. `config` is taken
  by the [options](#options). A plugin has up to 64 files of 1 MiB each, and
  reads or writes up to 60 KB at once. They cannot be used in `prepare`.

Use `options!` for what only the owner changes, `Saved` for coins and anything
of each player, and `Config` for the rest. To count with `get` and then `set`
from several worlds can lose a step; `Saved` never does.

## Items, blocks and packs

A plugin can turn off parts of the game, add items and blocks in `prepare` (up
to 1,024 of each), and embed a `.mcpack` resource pack with `resource_pack!`
outside any function:

```rust
resource_pack!("../ruby.mcpack");

#[event]
fn prepare() {
    turn_off(Feature::Projectiles);
    add_item(CustomItem::new("ruby:gem").name("Ruby").icon("ruby_gem").max_stack(16));
    add_block(
        CustomBlock::new("ruby:lamp")
            .name("Ruby Lamp")
            .texture("ruby_lamp")
            .seconds_to_break(0.5)
            .property("ruby:lit", [false, true])
            .when("ruby:lit", true, |look| look.light(15).texture("ruby_lamp_lit")),
    );
}
```

In `prepare`, only `turn_off`, `add_item` and `add_block` take effect; outside
`prepare` they do nothing. Any ignored order writes one line in the server log.
Packs embedded by plugins are checked at startup and required when joining.

In play, `block.flag("ruby:lit")`, `block.number("growth")` and
`block.text("pillar_axis")` read a property of a vanilla or custom block, and `set_block(block.position(), block.with("ruby:lit", true))` changes
one.

`reload` refuses changes to `prepare` or packs, and new plugins that have any,
and says that the server must be opened again for that plugin.

## Copies and worlds

`open_copy("arena")` opens a temporary copy of a world and returns its name at
once (`Option<String>`), `close_copy(name)` closes a copy (and does nothing for
other worlds), and `is_copy()` tells whether the plugin is running inside a
copy. `tell_world(name, message)` sends a message (up to 4,096 bytes) to the
same plugin in another world, which receives `told(world, message)`. What you
tell right after `open_copy` arrives in the copy before the players do. If a
copy cannot open later, the plugin that asked gets `copy_failed(world, reason)`.
A plugin can ask for up to 8 copies and send up to 64 messages per tick.

```rust
use xo::*;

#[derive(Default)]
struct ArenaKit(String);

#[command("Plays a match in a copy")]
fn play_duel(player: Player) {
    if let Some(copy) = open_copy("arena") {
        tell_world(&copy, "kit:knight");
        player.send_to_world(&copy);
    }
}

#[event]
fn told(world: String, message: String, kit: &mut ArenaKit) {
    if is_copy() {
        kit.0 = message;
    } else {
        broadcast(format!("Result from {world}: {message}"));
    }
}

#[command("Wins the match and goes back")]
fn win(player: Player) {
    if is_copy() {
        tell_world("main", format!("{} won!", player.name()));
        close_copy(world_name());
    }
}
```

## Scenes

`Scene::new()` moves a player's camera through views and targets. Build views
with `View::at(position).looking_at(target)` or `.turned(pitch, yaw)`, then
chain `.cut(view)`, `.glide(view, ticks)`, `.travel(views, ticks)`,
`.follow(player, [x, y, z])`, `.watch(player)`, `.wait(ticks)`, `.fade(fade)`,
`.zoom(degrees, ticks)`, `.shake(kind, strength, ticks)`, `.stay()`, and
`.unlocked()`. `player.play_scene(scene)` starts it (at most 256
steps and 64 views in one `travel`), `player.release_camera()` stops it early,
and `scene_ended(player)` runs when the scene finishes or the player or target
dies or leaves. If the plugin stops or restarts, it gives back every camera it
took.

```rust
use xo::*;

#[command("Shows the arena from above")]
fn tour(player: Player) {
    let centre = [0.5, 64.0, 0.5];
    let scene = Scene::new()
        .fade(Fade::black().times(10, 10, 10))
        .cut(View::at([20.5, 80.0, 20.5]).looking_at(centre))
        .zoom(35.0, 20)
        .glide(View::at([-20.5, 76.0, 20.5]).looking_at(centre), seconds(3))
        .shake(ShakeKind::Positional, 0.3, 10)
        .wait(seconds(1));
    player.play_scene(scene);
}

#[event]
fn scene_ended(player: Player) {
    player.message("Welcome to the arena!");
}
```

## Buildings

`Building::copy(from, to)` captures loaded blocks in a box as a `Copy` handle
(`Option<Building>`, at most 8 per plugin, same zone limits as `fill`),
`.turned(quarters)` and `.mirrored()` (east-west) choose how it is placed
without making extra copies on the server, `.paste(position)` pastes it
(copying and pasting count toward the 262,144 filled blocks per tick, and a
large one appears over several ticks), and `.forget()` drops it.

```rust
if let Some(gate) = Building::copy([0, 64, 0], [4, 68, 4]) {
    gate.turned(1).mirrored().paste([20, 64, 20]);
    gate.forget();
}
```

## Replays

`Recording::start(from, to, ticks)` records movement and block changes inside a
box (`Option<Recording>`). `recording.stop()` gives a `Replay`, `replay.play()`
starts a `Playback`, and `replay.forget()` drops the replay. Control playback
with `playback.set_speed(speed)`, `playback.jump(tick)`, `playback.stop()`, and
`playback.tick() -> Option<u32>` (which returns `None` when it ends). Replays
stay in memory only (at most 4 recordings, 4 replays, and 4 playbacks per
plugin, up to 4 MiB each) and end when the plugin stops.

```rust
use xo::*;

#[command("Records ten seconds and replays them")]
fn highlight(player: Player) {
    if let Some(recording) = Recording::start([-8, 63, -8], [8, 72, 8], seconds(10)) {
        after(seconds(10), move || {
            if let Some(replay) = recording.stop() {
                if let Some(playback) = replay.play() {
                    playback.set_speed(2.0);
                    player.message("Replaying at 2x speed!");
                }
            }
        });
    }
}
```

## Maps

`Picture::new(width, height)` builds a map picture of 1 to 128 pixels on each
side with `.fill([r, g, b])`, `.set(x, y, [r, g, b])`, and
`.rectangle(x, y, width, height, [r, g, b])`. `draw_map("name", picture)` draws
up to 32 maps for the plugin (using up to 256 colours and picking the nearest one
past that), `erase_map("name")` removes one, and `Item::map("name")` creates the
item (giving nothing if the map does not exist). Maps are isolated per plugin
and erased when the plugin stops.

```rust
use xo::*;

#[event]
fn start() {
    let picture = Picture::new(128, 128)
        .fill([20, 40, 120])
        .rectangle(16, 16, 96, 96, [255, 220, 0])
        .set(64, 64, [200, 30, 30]);
    draw_map("banner", picture);
}

#[event]
fn join(player: Player) {
    player.give(Item::map("banner"));
}
```

## Limits

A plugin cannot open files or the network. In each tick it may use 50 million
units of work, about 25 ms, and speak 10,000 times to the server and fill 262,144 blocks; it may use 64 MiB of
memory. When it goes over a limit or panics, xo writes why in the log and starts
it again, without what it remembered. After three failures it stays off until
the server restarts, and the world goes on without it.

`println!` writes to the log of the server.
